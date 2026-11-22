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
    api::{Issue, Scope},
    progress,
};
use camino::{Utf8Path, Utf8PathBuf};
use dnf5_agama::{Dnf5, Dnf5Error};
use gettextrs::gettext;
use tokio::sync::{
    mpsc::{self, UnboundedSender},
    oneshot,
};

/// Priority of the repositories that do not set it (the libdnf5 default).
const DEFAULT_PRIORITY: i32 = 99;

#[derive(thiserror::Error, Debug)]
pub enum Dnf5ServerError {
    #[error("Response channel closed")]
    ResponseChannelClosed,
    #[error("Error from libdnf5: {0}")]
    Dnf5(#[from] Dnf5Error),
    #[error("Target creation failed: {0}")]
    TargetCreationFailed(#[source] std::io::Error),
}

pub type Dnf5ServerResult<R> = Result<R, Dnf5ServerError>;

pub enum Dnf5Action {
    Write {
        state: SoftwareState,
        progress: Handler<progress::Service>,
        tx: oneshot::Sender<Dnf5ServerResult<WriteIssues>>,
    },
}

/// Software service server.
pub struct Dnf5Server {
    receiver: mpsc::UnboundedReceiver<Dnf5Action>,
    root_dir: Utf8PathBuf,
}

impl Dnf5Server {
    /// Starts the software service loop and returns a client.
    ///
    /// The service runs on a separate thread and gets the client requests using a channel.
    ///
    /// * `root_dir`: directory used as the root while calculating the software
    ///   proposal. Its content is removed.
    pub fn start<P: AsRef<Utf8Path>>(root_dir: P) -> UnboundedSender<Dnf5Action> {
        let (sender, receiver) = mpsc::unbounded_channel();
        let server = Self {
            receiver,
            root_dir: root_dir.as_ref().to_path_buf(),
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
                let result = self.write(state, &progress);
                // just ignore issues with reporting progress
                _ = progress.cast(progress::message::Finish::new(Scope::Software));
                tx.send(result)
                    .map_err(|_| Dnf5ServerError::ResponseChannelClosed)?;
            }
        }
        Ok(())
    }

    /// Applies the software state: adds the repositories, selects the
    /// resolvables and runs the solver.
    fn write(
        &self,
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
        _ = progress.cast(progress::message::Next::new(Scope::Software));

        if let Err(error) = dnf5.load_repos() {
            let message = gettext("Could not read the repositories");
            issues
                .software
                .push(Issue::new("loadSource", &message).with_details(&error.to_string()));
            return Ok(issues);
        }
        _ = progress.cast(progress::message::Next::new(Scope::Software));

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
            let message = gettext("There are conflicts in the software selection");
            issues
                .software
                .push(Issue::new("conflict", &message).with_details(&error.to_string()));
        }

        Ok(issues)
    }

    /// Creates a libdnf5 context on an empty root directory.
    fn init_root(&self) -> Dnf5ServerResult<Dnf5> {
        if self.root_dir.exists() {
            _ = std::fs::remove_dir_all(&self.root_dir);
        }
        std::fs::create_dir_all(&self.root_dir).map_err(Dnf5ServerError::TargetCreationFailed)?;
        Ok(Dnf5::new(self.root_dir.as_str())?)
    }
}

fn priority(repo: &Repository) -> i32 {
    repo.priority
        .and_then(|p| i32::try_from(p).ok())
        .unwrap_or(DEFAULT_PRIORITY)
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
/// The openSUSE patterns are available as packages. Products have no
/// counterpart (the release package is selected as any other package).
fn package_spec(name: &str, r#type: ResolvableType) -> Option<String> {
    match r#type {
        ResolvableType::Package => Some(name.to_string()),
        ResolvableType::Pattern => Some(format!("patterns-{}", name.replace('_', "-"))),
        ResolvableType::Product => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{gpg_key, package_spec, priority, Repository, ResolvableType};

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
            Some("patterns-microos-base".to_string())
        );
        assert_eq!(package_spec("Kalpa", ResolvableType::Product), None);
    }
}
