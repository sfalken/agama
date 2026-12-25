// Copyright (c) [2026] SUSE LLC
//
// All Rights Reserved.
//
// This program is free software; you can redistribute it and/or modify it
// under the terms of the GNU General Public License as published by the Free
// Software Foundation; either version 2 of the License, or (at your option)
// any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT
// ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
// FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License for
// more details.
//
// You should have received a copy of the GNU General Public License along
// with this program; if not, contact SUSE LLC.
//
// To contact SUSE LLC about this file by physical or electronic mail, you may
// find current contact information at www.suse.com.

//! Software service server based on libdnf5.

use crate::{
    model::{
        state::{Repository, ResolvableSelection, SoftwareState},
        WriteIssues,
    },
    ResolvableType,
};
use agama_utils::{
    actor::Handler,
    api::{Issue, Progress, Scope},
    progress,
};
use camino::{Utf8Path, Utf8PathBuf};
use dnf5_agama_dbus::{CommitCallbacks, Dnf5, Dnf5Error};
use gettextrs::gettext;
use std::collections::HashSet;
use tokio::sync::{
    mpsc::{self, UnboundedSender},
    oneshot,
};

/// Priority of the repositories that do not set it (the libdnf5 default).
const DEFAULT_PRIORITY: i32 = 99;

/// Name of the file with the libdnf5 log messages.
const LOG_FILE: &str = "agama-dnf5.log";

/// libdnf5 configuration written to the target system.
const CONFIG_FILE: &str = "etc/dnf/libdnf5.conf.d/50-installer.conf";

/// Cache of the dnf5daemon-server in the target system (relative to its root).
const DAEMON_CACHE_DIR: &str = "var/cache/dnf5daemon-server";

#[derive(thiserror::Error, Debug)]
pub enum Dnf5ServerError {
    #[error("Response channel closed")]
    ResponseChannelClosed,
    #[error("Error from libdnf5: {0}")]
    Dnf5(#[from] Dnf5Error),
    #[error("Target creation failed: {0}")]
    TargetCreationFailed(#[source] std::io::Error),
    #[error("Could not write the libdnf5 configuration: {0}")]
    ConfigWriteFailed(#[source] std::io::Error),
    #[error("There is no software state to install")]
    MissingState,
    #[error("Failed to send the action to the libdnf5 thread")]
    ActionSendFailed,
}

pub type Dnf5ServerResult<R> = Result<R, Dnf5ServerError>;

pub enum Dnf5Action {
    Write {
        state: Box<SoftwareState>,
        progress: Handler<progress::Service>,
        tx: oneshot::Sender<Dnf5ServerResult<WriteIssues>>,
    },
    Install {
        progress: Handler<progress::Service>,
        tx: oneshot::Sender<Dnf5ServerResult<bool>>,
    },
    Finish(oneshot::Sender<Dnf5ServerResult<()>>),
}

/// Software service server.
pub struct Dnf5Server {
    receiver: mpsc::UnboundedReceiver<Dnf5Action>,
    root_dir: Utf8PathBuf,
    install_dir: Utf8PathBuf,
    log_dir: Utf8PathBuf,
    /// State of the last write, to be replayed on the installation directory.
    state: Option<SoftwareState>,
}

impl Dnf5Server {
    /// Starts the software service loop and returns a client.
    ///
    /// The service runs on a separate thread and gets the client requests using a channel.
    ///
    /// * `root_dir`: directory used as the root while calculating the software
    ///   proposal. Its content is removed.
    /// * `install_dir`: directory of the target system.
    /// * `log_dir`: directory of the libdnf5 log file.
    pub fn start<P: AsRef<Utf8Path>>(
        root_dir: P,
        install_dir: P,
        log_dir: P,
    ) -> UnboundedSender<Dnf5Action> {
        let (sender, receiver) = mpsc::unbounded_channel();
        let server = Self {
            receiver,
            root_dir: root_dir.as_ref().to_path_buf(),
            install_dir: install_dir.as_ref().to_path_buf(),
            log_dir: log_dir.as_ref().to_path_buf(),
            state: None,
        };

        // drop the returned JoinHandle: the thread will be detached
        // but that's OK for it to run until the process dies
        std::thread::spawn(move || server.run());
        sender
    }

    /// Runs the server dispatching the actions received through the input channel.
    fn run(mut self) {
        while let Some(action) = self.receiver.blocking_recv() {
            if let Err(error) = self.dispatch(action) {
                tracing::error!("Software dispatch error: {:?}", error);
            }
        }
        tracing::info!("Software action channel closed.");
    }

    /// Forwards the action to the appropriate handler.
    fn dispatch(&mut self, action: Dnf5Action) -> Dnf5ServerResult<()> {
        match action {
            Dnf5Action::Write {
                state,
                progress,
                tx,
            } => {
                let result = self.write(*state, &progress);
                // just ignore issues with reporting progress
                _ = progress.cast(progress::message::Finish::new(Scope::Software));
                tx.send(result)
                    .map_err(|_| Dnf5ServerError::ResponseChannelClosed)?;
            }
            Dnf5Action::Install { progress, tx } => {
                let result = self.install(&progress);
                _ = progress.cast(progress::message::Finish::new(Scope::Software));
                tx.send(result)
                    .map_err(|_| Dnf5ServerError::ResponseChannelClosed)?;
            }
            Dnf5Action::Finish(tx) => {
                let result = self.finish();
                // Stop the server, the loop ends once the channel is closed.
                self.receiver.close();
                tx.send(result)
                    .map_err(|_| Dnf5ServerError::ResponseChannelClosed)?;
            }
        }
        Ok(())
    }

    /// Applies the software state on the scratch root and runs the solver.
    fn write(
        &mut self,
        state: SoftwareState,
        progress: &Handler<progress::Service>,
    ) -> Dnf5ServerResult<WriteIssues> {
        let mut issues = WriteIssues::default();
        let steps = vec![
            gettext("Updating the list of repositories"),
            gettext("Refreshing metadata from the repositories"),
            gettext("Calculating the software proposal"),
        ];
        _ = progress.cast(progress::message::StartWithSteps::new(
            Scope::Software,
            steps,
        ));

        let dnf5 = self.init_root()?;
        Self::add_repositories(&dnf5, &state, &mut issues);
        _ = progress.cast(progress::message::Next::new(Scope::Software));

        if Self::load_repositories(&dnf5, &mut issues) {
            _ = progress.cast(progress::message::Next::new(Scope::Software));
            Self::select_and_resolve(&dnf5, &state, &mut issues);
        }

        self.state = Some(state);
        Ok(issues)
    }

    /// Replays the last software state on the installation directory and
    /// installs the packages.
    ///
    /// It returns whether the installation succeeded.
    fn install(&self, progress: &Handler<progress::Service>) -> Dnf5ServerResult<bool> {
        let state = self.state.as_ref().ok_or(Dnf5ServerError::MissingState)?;
        let dnf5 = self.new_context(&self.install_dir)?;

        // The proposal was already reported, so the issues are just logged.
        let mut issues = WriteIssues::default();
        Self::add_repositories(&dnf5, state, &mut issues);
        if Self::load_repositories(&dnf5, &mut issues) {
            Self::select_and_resolve(&dnf5, state, &mut issues);
        }
        if !issues.software.is_empty() {
            tracing::error!(
                "Software issues found on installation: {:?}",
                issues.software
            );
            return Ok(false);
        }

        // the packages need to be downloaded and installed
        let steps = (dnf5.packages_to_install() * 2) as usize;
        _ = progress.cast(progress::message::SetProgress::new(Progress::new(
            Scope::Software,
            steps,
            gettext("Starting packages installation"),
        )));

        let mut callbacks = InstallProgress::new(progress.clone());
        let result = dnf5.commit(&mut callbacks);
        if let Err(error) = &result {
            tracing::error!("libdnf5 commit failed: {error}");
        }
        Ok(result.is_ok())
    }

    /// Configures the installed system.
    fn finish(&self) -> Dnf5ServerResult<()> {
        let state = self.state.as_ref().ok_or(Dnf5ServerError::MissingState)?;
        if state.options.only_required {
            disable_weak_deps(&self.install_dir).map_err(Dnf5ServerError::ConfigWriteFailed)?;
        }
        // The cache is only a leftover of the installation, so a failure to
        // remove it must not fail the installation.
        if let Err(error) = remove_daemon_cache(&self.install_dir) {
            tracing::warn!("Could not remove the dnf5daemon-server cache: {error}");
        }
        Ok(())
    }

    fn add_repositories(dnf5: &Dnf5, state: &SoftwareState, issues: &mut WriteIssues) {
        for repo in state.repositories.iter().filter(|r| r.enabled) {
            let gpgkey = gpg_key(repo, &state.unsigned_repos);
            let result = dnf5.add_repo(&repo.alias, &repo.url, gpgkey.as_deref(), priority(repo));
            if let Err(error) = result {
                let message = format!("Could not add the repository {}", repo.alias);
                issues
                    .software
                    .push(Issue::new("addRepo", &message).with_details(&error.to_string()));
            }
        }
    }

    /// Loads the repositories. It returns false if it was not possible.
    fn load_repositories(dnf5: &Dnf5, issues: &mut WriteIssues) -> bool {
        if let Err(error) = dnf5.load_repos() {
            let message = gettext("Could not read the repositories");
            issues
                .software
                .push(Issue::new("loadSource", &message).with_details(&error.to_string()));
            return false;
        }
        true
    }

    fn select_and_resolve(dnf5: &Dnf5, state: &SoftwareState, issues: &mut WriteIssues) {
        for (name, r#type, selection) in &state.resolvables.to_vec() {
            let Some(spec) = package_spec(name, *r#type) else {
                continue;
            };

            let result = match selection {
                ResolvableSelection::AutoSelected { skip_if_missing } => {
                    dnf5.select(&spec, *skip_if_missing)
                }
                ResolvableSelection::Selected => dnf5.select(&spec, false),
                ResolvableSelection::Removed => {
                    tracing::warn!("Removing {name} from the selection is not supported yet");
                    continue;
                }
            };

            if let Err(error) = result {
                // TRANSLATORS: the first %s is the kind of resolvable (e.g., "package")
                // and the second %s is the name of the resolvable.
                let message = gettext("Could not select %s '%s' for installation")
                    .as_str()
                    .replacen("%s", &r#type.to_string(), 1)
                    .replace("%s", name);
                issues.software.push(
                    Issue::new("selectResolvable", &message).with_details(&error.to_string()),
                );
            }
        }

        if let Err(error) = dnf5.resolve(state.options.only_required) {
            issues.software.extend(resolve_issues(&error));
        }
    }

    /// Creates a libdnf5 context on an empty root directory.
    fn init_root(&self) -> Dnf5ServerResult<Dnf5> {
        if self.root_dir.exists() {
            _ = std::fs::remove_dir_all(&self.root_dir);
        }
        std::fs::create_dir_all(&self.root_dir).map_err(Dnf5ServerError::TargetCreationFailed)?;
        self.new_context(&self.root_dir)
    }

    /// Creates a libdnf5 context for the given root directory.
    fn new_context(&self, root: &Utf8Path) -> Dnf5ServerResult<Dnf5> {
        let dnf5 = Dnf5::new(root.as_str())?;
        // a missing log must not stop the installation
        if let Err(error) = dnf5.log_to_file(self.log_dir.as_str(), LOG_FILE) {
            tracing::warn!("Could not set up the libdnf5 log: {error}");
        }
        Ok(dnf5)
    }
}

/// Reports the progress of the installation.
struct InstallProgress {
    progress: Handler<progress::Service>,
    downloaded: HashSet<String>,
}

impl InstallProgress {
    fn new(progress: Handler<progress::Service>) -> Self {
        Self {
            progress,
            downloaded: HashSet::new(),
        }
    }

    fn next_step(&self, message: &str) {
        // just ignore issues with reporting progress
        _ = self.progress.cast(progress::message::NextWithStep::new(
            Scope::Software,
            message.to_string(),
        ));
    }
}

impl CommitCallbacks for InstallProgress {
    fn download_progress(&mut self, description: &str, total: f64, downloaded: f64) {
        // each download is reported as a step only once it finishes
        if total > 0.0 && downloaded >= total && self.downloaded.insert(description.to_string()) {
            self.next_step(&format!("Downloaded {description}"));
        }
    }

    fn package_start(&mut self, name: &str) {
        tracing::info!("Installing package {}", name);
        self.next_step(&format!("Installing {name}"));
    }
}

/// Configures libdnf5 in the given root to not install weak dependencies.
fn disable_weak_deps(root: &Utf8Path) -> std::io::Result<()> {
    let path = root.join(CONFIG_FILE);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(
        path,
        "# Use only hard dependencies as configured in installer\n\
         [main]\ninstall_weak_deps=False\n",
    )
}

/// Removes the cache that dnf5daemon-server leaves in the given root.
///
/// It holds only repository metadata, which the installed system downloads
/// again when it needs it.
fn remove_daemon_cache(root: &Utf8Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(root.join(DAEMON_CACHE_DIR)) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn priority(repo: &Repository) -> i32 {
    repo.priority
        .and_then(|p| i32::try_from(p).ok())
        .unwrap_or(DEFAULT_PRIORITY)
}

/// Builds the issues for a failed resolution, one per problem found.
///
/// An error without structured problems (e.g., the daemon could not list
/// them) becomes a single issue with the whole message as details.
fn resolve_issues(error: &Dnf5Error) -> Vec<Issue> {
    let generic = gettext("There are conflicts in the software selection");
    if error.problems().is_empty() {
        return vec![Issue::new("conflict", &generic).with_details(&error.to_string())];
    }

    error
        .problems()
        .iter()
        .map(|problem| {
            let description = problem.message.as_deref().unwrap_or(&generic);
            let mut details = problem.details.clone();
            if let Some(spec) = &problem.spec {
                details.insert(0, spec.clone());
            }
            let issue = Issue::new("conflict", description);
            if details.is_empty() && problem.message.is_none() {
                issue.with_details(&error.to_string())
            } else if details.is_empty() {
                issue
            } else {
                issue.with_details(&details.join("\n"))
            }
        })
        .collect()
}

/// Returns the key to check the repository signatures, if any.
///
/// Remote repositories are expected to publish their key at the usual place,
/// unless they are explicitly allowed to be unsigned.
fn gpg_key(repo: &Repository, unsigned_repos: &[String]) -> Option<String> {
    let is_remote = repo.url.starts_with("http://") || repo.url.starts_with("https://");
    if !is_remote || unsigned_repos.contains(&repo.alias) {
        return None;
    }
    Some(format!(
        "{}/repodata/repomd.xml.key",
        repo.url.trim_end_matches('/')
    ))
}

/// Returns the package spec for a resolvable.
///
/// The openSUSE patterns are packages that provide `pattern() = <name>`, so the
/// pattern is selected through that capability. Products have no counterpart
/// (the release package is selected as any other package).
fn package_spec(name: &str, r#type: ResolvableType) -> Option<String> {
    match r#type {
        ResolvableType::Package => Some(name.to_string()),
        ResolvableType::Pattern => Some(format!("pattern() = {name}")),
        ResolvableType::Product => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        disable_weak_deps, gpg_key, package_spec, priority, remove_daemon_cache, resolve_issues,
        Repository, ResolvableType, CONFIG_FILE, DAEMON_CACHE_DIR,
    };
    use camino::Utf8Path;
    use dnf5_agama_dbus::{Dnf5Error, Problem, ProblemKind};

    fn problem(kind: ProblemKind, spec: &str, message: Option<&str>) -> Problem {
        Problem {
            kind,
            action: 0,
            spec: Some(spec.to_string()),
            details: vec![],
            message: message.map(str::to_string),
        }
    }

    #[test]
    fn test_resolve_issues_without_problems() {
        let issues = resolve_issues(&Dnf5Error::new("something failed"));
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].class, "conflict");
        assert_eq!(issues[0].details.as_deref(), Some("something failed"));
    }

    #[test]
    fn test_resolve_issues_one_per_problem() {
        let error = Dnf5Error::with_problems(
            "No match for argument: foo\nNo match for argument: bar",
            vec![
                problem(
                    ProblemKind::NotFound,
                    "foo",
                    Some("No match for argument: foo"),
                ),
                problem(
                    ProblemKind::NotFound,
                    "bar",
                    Some("No match for argument: bar"),
                ),
            ],
        );
        let issues = resolve_issues(&error);
        assert_eq!(issues.len(), 2);
        assert_eq!(issues[0].class, "conflict");
        assert_eq!(issues[0].description, "No match for argument: foo");
        assert_eq!(issues[0].details.as_deref(), Some("foo"));
        assert_eq!(issues[1].description, "No match for argument: bar");
    }

    #[test]
    fn test_resolve_issues_problem_without_message() {
        let mut solver = problem(ProblemKind::Solver, "foo", None);
        solver.details = vec!["needs bar".to_string()];
        let error = Dnf5Error::with_problems("blob", vec![solver]);
        let issues = resolve_issues(&error);
        assert_eq!(issues.len(), 1);
        assert_eq!(
            issues[0].description,
            "There are conflicts in the software selection"
        );
        assert_eq!(issues[0].details.as_deref(), Some("foo\nneeds bar"));
    }

    #[test]
    fn test_resolve_issues_bare_problem_keeps_the_text() {
        let bare = Problem {
            kind: ProblemKind::Other(0),
            action: 0,
            spec: None,
            details: vec![],
            message: None,
        };
        let error = Dnf5Error::with_problems("blob", vec![bare]);
        let issues = resolve_issues(&error);
        assert_eq!(issues[0].details.as_deref(), Some("blob"));
    }

    fn repo(url: &str, priority: Option<u32>) -> Repository {
        Repository {
            alias: "test".to_string(),
            name: "test".to_string(),
            url: url.to_string(),
            enabled: true,
            priority,
            autorefresh: true,
        }
    }

    #[test]
    fn test_disable_weak_deps() {
        let dir = tempfile::tempdir().unwrap();
        let root = Utf8Path::from_path(dir.path()).unwrap();
        disable_weak_deps(root).unwrap();
        let config = std::fs::read_to_string(root.join(CONFIG_FILE)).unwrap();
        assert!(config.ends_with("\n[main]\ninstall_weak_deps=False\n"));
    }

    #[test]
    fn test_remove_daemon_cache() {
        let dir = tempfile::tempdir().unwrap();
        let root = Utf8Path::from_path(dir.path()).unwrap();
        // nothing to remove
        remove_daemon_cache(root).unwrap();

        let cache = root.join(DAEMON_CACHE_DIR);
        std::fs::create_dir_all(cache.join("repo-solv")).unwrap();
        std::fs::write(cache.join("repo-solv/repo.solv"), "data").unwrap();
        remove_daemon_cache(root).unwrap();
        assert!(!cache.exists());
        // the rest of /var/cache stays
        assert!(root.join("var/cache").exists());
    }

    #[test]
    fn test_priority() {
        assert_eq!(priority(&repo("https://example.net", None)), 99);
        assert_eq!(priority(&repo("https://example.net", Some(10))), 10);
        assert_eq!(priority(&repo("https://example.net", Some(u32::MAX))), 99);
    }

    #[test]
    fn test_gpg_key() {
        let remote = repo("https://example.net/repo/", None);
        assert_eq!(
            gpg_key(&remote, &[]),
            Some("https://example.net/repo/repodata/repomd.xml.key".to_string())
        );
        // explicitly allowed to be unsigned
        assert_eq!(gpg_key(&remote, &["test".to_string()]), None);
        // local repositories have no key
        assert_eq!(gpg_key(&repo("file:///repo", None), &[]), None);
    }

    #[test]
    fn test_package_spec() {
        assert_eq!(
            package_spec("sudo", ResolvableType::Package),
            Some("sudo".to_string())
        );
        assert_eq!(
            package_spec("microos_base", ResolvableType::Pattern),
            Some("pattern() = microos_base".to_string())
        );
        assert_eq!(package_spec("Kalpa", ResolvableType::Product), None);
    }
}
