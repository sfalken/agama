use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    time::Duration,
};

use futures_util::StreamExt;
use tokio::runtime::Runtime;
use zbus::{
    zvariant::{OwnedObjectPath, Value},
    Connection,
};

use crate::{
    callbacks::CommitCallbacks,
    errors::{Dnf5Error, Dnf5Result, Problem, ProblemKind},
    proxies::{BaseProxy, Dict, GoalProxy, RpmProxy, SessionManagerProxy, TransactionItem},
};

/// Goal.resolve result meaning the transaction cannot be done.
const RESOLVE_ERROR: u32 = 2;

/// libdnf5 TransferStatus values reported by the `download_end` signal.
const TRANSFER_SUCCESSFUL: u32 = 0;
const TRANSFER_ALREADY_EXISTS: u32 = 1;

/// Time to keep handling signals once the transaction call returned, as the
/// signals may be processed after the reply.
const SIGNALS_GRACE: Duration = Duration::from_millis(500);

/// Context to install software with dnf5daemon-server.
///
/// It offers the same API as the dnf5-agama crate. Each method blocks the
/// calling thread, so it must not be used from an async context. Like the
/// dnf5-agama context, it is meant to be used from a single thread.
pub struct Dnf5 {
    root: String,
    runtime: Runtime,
    state: RefCell<State>,
}

#[derive(Default)]
struct State {
    connection: Option<Connection>,
    session: Option<OwnedObjectPath>,
    /// Whether the session installs the weak dependencies.
    weak_deps: bool,
    /// Selected specs and whether they can be skipped when missing.
    specs: Vec<(String, bool)>,
    /// Number of packages to install, set by the last successful resolve.
    to_install: Option<u32>,
    /// Repositories added so far: id, URL and key URL.
    repos: Vec<(String, String, Option<String>)>,
    /// Host directory with the repository files, removed when dropped.
    repos_dir: Option<tempfile::TempDir>,
}

impl State {
    /// The directory of the repository files, created on first use.
    fn repos_dir(&mut self) -> Dnf5Result<PathBuf> {
        if self.repos_dir.is_none() {
            let dir = tempfile::Builder::new()
                .prefix("dnf5-agama-repos-")
                .tempdir()?;
            self.repos_dir = Some(dir);
        }
        Ok(self.repos_dir.as_ref().unwrap().path().to_path_buf())
    }
}

impl Dnf5 {
    /// Creates a context to install software into the given root.
    ///
    /// * `root`: directory of the target system.
    pub fn new(root: &str) -> Dnf5Result<Self> {
        if root.contains('\0') {
            return Err(Dnf5Error::new(
                "The root directory contains a NUL character",
            ));
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        Ok(Self {
            root: root.to_string(),
            runtime,
            state: RefCell::new(State {
                weak_deps: true,
                ..Default::default()
            }),
        })
    }

    /// Kept for API compatibility: dnf5daemon-server writes its own log (see
    /// `journalctl -u dnf5daemon-server`).
    pub fn log_to_file(&self, _dir: &str, _filename: &str) -> Dnf5Result<()> {
        Ok(())
    }

    /// Adds a repository. It must be called before loading the repositories.
    ///
    /// The daemon cannot add repositories, so it writes a repository file in
    /// the root directory.
    ///
    /// * `id`: repository identifier.
    /// * `url`: URL of the repository.
    /// * `gpgkey`: URL of the key to check the metadata and the packages. If
    ///   `None`, the signatures are not checked.
    /// * `priority`: repository priority (lower value means higher priority).
    pub fn add_repo(
        &self,
        id: &str,
        url: &str,
        gpgkey: Option<&str>,
        priority: i32,
    ) -> Dnf5Result<()> {
        if self.state.borrow().session.is_some() {
            return Err(Dnf5Error::new(
                "Repositories must be added before loading them",
            ));
        }
        if id.is_empty() || id.contains(['/', '\0', '\n', '[', ']']) {
            return Err(Dnf5Error::new(&format!("Invalid repository id: {id:?}")));
        }
        if url.contains('\n') || gpgkey.is_some_and(|k| k.contains('\n')) {
            return Err(Dnf5Error::new("Invalid repository URL"));
        }
        let mut state = self.state.borrow_mut();
        let dir = state.repos_dir()?;
        std::fs::write(
            repo_file_path(&dir, id),
            repo_file(id, url, gpgkey, priority),
        )?;
        state
            .repos
            .push((id.to_string(), url.to_string(), gpgkey.map(str::to_string)));
        Ok(())
    }

    /// Loads the metadata of the repositories and the installed packages.
    ///
    /// It can be called only once.
    pub fn load_repos(&self) -> Dnf5Result<()> {
        let mut state = self.state.borrow_mut();
        if state.session.is_some() {
            return Err(Dnf5Error::new("The repositories are already loaded"));
        }
        // the daemon only says that reading failed, so look for the obvious
        // causes first and report them by name
        let problems: Vec<String> = state
            .repos
            .iter()
            .filter_map(|(id, url, key)| check_repo(id, url, key.as_deref()))
            .collect();
        if !problems.is_empty() {
            return Err(Dnf5Error::new(&problems.join("\n")));
        }
        let connection = match &state.connection {
            Some(connection) => connection.clone(),
            None => {
                let connection = self.runtime.block_on(Connection::system())?;
                state.connection = Some(connection.clone());
                connection
            }
        };
        let repos_dir = state.repos_dir()?;
        let session = self.runtime.block_on(open_session(
            &connection,
            &self.root,
            &repos_dir,
            state.weak_deps,
        ))?;
        state.session = Some(session);
        Ok(())
    }

    /// Marks a package for installation, which is evaluated by [Self::resolve].
    ///
    /// * `spec`: package name or any other package spec.
    /// * `skip_if_missing`: ignore the request if nothing matches the spec.
    pub fn select(&self, spec: &str, skip_if_missing: bool) -> Dnf5Result<()> {
        let (connection, session) = self.session()?;
        self.runtime
            .block_on(install(&connection, &session, spec, skip_if_missing))?;
        let mut state = self.state.borrow_mut();
        state.specs.push((spec.to_string(), skip_if_missing));
        state.to_install = None;
        Ok(())
    }

    /// Runs the dependency solver. It fails if the solver finds any problem.
    ///
    /// * `only_required`: do not install the recommended packages.
    pub fn resolve(&self, only_required: bool) -> Dnf5Result<()> {
        let (connection, mut session) = self.session()?;
        let mut state = self.state.borrow_mut();
        state.to_install = None;

        // install_weak_deps is a session setting: reopen the session with the
        // requested value and replay the selection
        if state.weak_deps == only_required {
            let specs = state.specs.clone();
            let repos_dir = state.repos_dir()?;
            let reopened = self.runtime.block_on(async {
                close_session(&connection, &session).await;
                let session =
                    open_session(&connection, &self.root, &repos_dir, !only_required).await?;
                for (spec, skip_if_missing) in &specs {
                    install(&connection, &session, spec, *skip_if_missing).await?;
                }
                Dnf5Result::Ok(session)
            });
            // a failed reopen leaves no usable session
            state.session = None;
            session = reopened?;
            state.session = Some(session.clone());
            state.weak_deps = !only_required;
        }

        let items = self.runtime.block_on(resolve(&connection, &session))?;
        state.to_install = Some(packages_to_install(&items));
        Ok(())
    }

    /// Number of packages to install, as found by the last [Self::resolve].
    pub fn packages_to_install(&self) -> u32 {
        self.state.borrow().to_install.unwrap_or(0)
    }

    /// Downloads the packages found by [Self::resolve] and installs them.
    ///
    /// It fails if any package could not be installed (e.g., a failed `%pre`
    /// scriptlet makes rpm skip the package).
    ///
    /// * `callbacks`: object to follow the progress.
    pub fn commit<C: CommitCallbacks>(&self, callbacks: &mut C) -> Dnf5Result<()> {
        if self.state.borrow().to_install.is_none() {
            return Err(Dnf5Error::new("There is no resolved transaction to commit"));
        }
        let (connection, session) = self.session()?;
        self.runtime
            .block_on(run_transaction(&connection, &session, callbacks))
    }

    fn session(&self) -> Dnf5Result<(Connection, OwnedObjectPath)> {
        let state = self.state.borrow();
        match (&state.connection, &state.session) {
            (Some(connection), Some(session)) => Ok((connection.clone(), session.clone())),
            _ => Err(Dnf5Error::new("The repositories are not loaded")),
        }
    }
}

impl Drop for Dnf5 {
    fn drop(&mut self) {
        let state = self.state.get_mut();
        if let (Some(connection), Some(session)) = (&state.connection, &state.session) {
            self.runtime.block_on(close_session(connection, session));
        }
    }
}

/// Opens a session on the root directory and reads the repositories.
async fn open_session(
    connection: &Connection,
    root: &str,
    repos_dir: &Path,
    weak_deps: bool,
) -> Dnf5Result<OwnedObjectPath> {
    let manager = SessionManagerProxy::new(connection).await?;
    // reposdir is taken as a host path, so the repository files stay out of
    // the target system
    let repos_dir = repos_dir.to_string_lossy();
    let config: HashMap<&str, &str> = HashMap::from([
        ("installroot", root),
        ("reposdir", repos_dir.as_ref()),
        (
            "install_weak_deps",
            if weak_deps { "true" } else { "false" },
        ),
    ]);
    let config = Value::from(config);
    let options = HashMap::from([("config", &config)]);
    let session = manager.open_session(options).await?;

    let base = BaseProxy::builder(connection)
        .path(session.clone())?
        .build()
        .await?;
    // subscribe before reading, the failure reason only travels in the signals
    let mut download_end = base.receive_download_end().await?;
    let result = base.read_all_repos().await;
    let mut failed = vec![];
    while let Ok(Some(signal)) = tokio::time::timeout(SIGNALS_GRACE, download_end.next()).await {
        if let Ok(args) = signal.args() {
            let status = args.transfer_status;
            if status != TRANSFER_SUCCESSFUL && status != TRANSFER_ALREADY_EXISTS {
                failed.push(download_failure(args.download_id, args.message));
            }
        }
    }
    match result {
        Ok(true) => Ok(session),
        Ok(false) => {
            close_session(connection, &session).await;
            Err(Dnf5Error::new(&read_failure(&failed)))
        }
        Err(error) => {
            close_session(connection, &session).await;
            Err(error.into())
        }
    }
}

/// Describes a failed repository download.
fn download_failure(id: &str, message: &str) -> String {
    let name = id.strip_prefix("repo:").unwrap_or(id);
    if message.is_empty() {
        format!("Download of the repository {name} failed")
    } else {
        format!("Download of the repository {name} failed: {message}")
    }
}

/// Error message for a failed read of the repositories.
fn read_failure(failed: &[String]) -> String {
    if failed.is_empty() {
        "Could not read the repositories".to_string()
    } else {
        format!("Could not read the repositories.\n{}", failed.join("\n"))
    }
}

/// Checks what can be checked without the network: a local repository must
/// have its metadata and a local key must look like a PGP key.
fn check_repo(id: &str, url: &str, gpgkey: Option<&str>) -> Option<String> {
    if let Some(path) = url.strip_prefix("file://") {
        if !Path::new(path).join("repodata/repomd.xml").is_file() {
            return Some(format!(
                "The repository {id} has no metadata at {url} (repodata/repomd.xml)"
            ));
        }
    }
    if let Some(path) = gpgkey.and_then(|k| k.strip_prefix("file://")) {
        match std::fs::read_to_string(path) {
            Ok(key) if key.contains("BEGIN PGP PUBLIC KEY BLOCK") => {}
            Ok(_) => {
                return Some(format!(
                    "The key of the repository {id} at {path} is not a PGP public key"
                ))
            }
            Err(error) => {
                return Some(format!(
                    "Cannot read the key of the repository {id} at {path}: {error}"
                ))
            }
        }
    }
    None
}

/// Closes a session. Errors are ignored, as there is nothing to do about them.
async fn close_session(connection: &Connection, session: &OwnedObjectPath) {
    if let Ok(manager) = SessionManagerProxy::new(connection).await {
        _ = manager.close_session(session).await;
    }
}

/// Adds a spec to the goal of the session.
async fn install(
    connection: &Connection,
    session: &OwnedObjectPath,
    spec: &str,
    skip_if_missing: bool,
) -> Dnf5Result<()> {
    let rpm = RpmProxy::builder(connection)
        .path(session.clone())?
        .build()
        .await?;
    let interactive = Value::from(false);
    let skip_unavailable = Value::from(skip_if_missing);
    let options = HashMap::from([
        ("interactive", &interactive),
        ("skip_unavailable", &skip_unavailable),
    ]);
    rpm.install(&[spec], options).await?;
    Ok(())
}

/// Resolves the goal of the session. It fails with the problems found.
async fn resolve(
    connection: &Connection,
    session: &OwnedObjectPath,
) -> Dnf5Result<Vec<TransactionItem>> {
    let goal = GoalProxy::builder(connection)
        .path(session.clone())?
        .build()
        .await?;
    let interactive = Value::from(false);
    let options = HashMap::from([("interactive", &interactive)]);
    let (items, result) = goal.resolve(options).await?;
    if result >= RESOLVE_ERROR {
        let messages = goal.get_transaction_problems_string().await?;
        // the text is what matters, so the structured data is best effort
        let problems = match goal.get_transaction_problems().await {
            Ok(dicts) => parse_problems(&dicts, &messages),
            Err(_) => vec![],
        };
        return Err(Dnf5Error::with_problems(&messages.join("\n"), problems));
    }
    Ok(items)
}

/// Builds the problems from the `get_transaction_problems` dictionaries.
///
/// The messages (`get_transaction_problems_string`) come from the same logs,
/// so they are matched by position when both have the same length.
fn parse_problems(dicts: &[Dict], messages: &[String]) -> Vec<Problem> {
    let same_length = dicts.len() == messages.len();
    dicts
        .iter()
        .enumerate()
        .map(|(i, dict)| Problem {
            kind: ProblemKind::from_bits(dict_u32(dict, "problem").unwrap_or(0)),
            action: dict_u32(dict, "action").unwrap_or(0),
            spec: dict
                .get("spec")
                .and_then(|v| String::try_from(v.try_clone().ok()?).ok()),
            details: dict
                .get("additional_data")
                .and_then(|v| Vec::<String>::try_from(v.try_clone().ok()?).ok())
                .unwrap_or_default(),
            message: same_length.then(|| messages[i].clone()),
        })
        .collect()
}

fn dict_u32(dict: &Dict, key: &str) -> Option<u32> {
    u32::try_from(dict.get(key)?.try_clone().ok()?).ok()
}

/// State of a running transaction, built from the daemon signals.
#[derive(Default)]
struct TransactionMonitor {
    /// Download id to (description, total bytes).
    downloads: HashMap<String, (String, i64)>,
    /// Errors that make the transaction fail.
    failures: Vec<String>,
    /// Scriptlet errors (rpm does not fail on all of them).
    script_errors: Vec<String>,
    /// Value of the `transaction_after_complete` signal.
    success: Option<bool>,
}

impl TransactionMonitor {
    fn download_ended<C: CommitCallbacks>(
        &mut self,
        callbacks: &mut C,
        id: &str,
        status: u32,
        message: &str,
    ) {
        let (description, total) = self
            .downloads
            .remove(id)
            .unwrap_or_else(|| (id.to_string(), 0));
        match status {
            TRANSFER_SUCCESSFUL | TRANSFER_ALREADY_EXISTS => {
                // the progress signals are throttled, so report the end explicitly
                let total = if total > 0 { total as f64 } else { 1.0 };
                callbacks.download_progress(&description, total, total);
            }
            _ => self
                .failures
                .push(format!("Download of {description} failed: {message}")),
        }
    }

    /// Final result, given the result of the `do_transaction` call.
    fn result(self, call: zbus::Result<()>) -> Dnf5Result<()> {
        let mut errors = self.failures;
        if let Err(error) = call {
            errors.insert(0, error.to_string());
        } else if self.success == Some(false) && errors.is_empty() {
            errors.push("The transaction did not complete successfully".to_string());
        }
        if errors.is_empty() {
            return Ok(());
        }
        errors.extend(self.script_errors);
        Err(Dnf5Error::new(&errors.join("\n")))
    }
}

/// Runs the resolved transaction, reporting the progress through the callbacks.
async fn run_transaction<C: CommitCallbacks>(
    connection: &Connection,
    session: &OwnedObjectPath,
    callbacks: &mut C,
) -> Dnf5Result<()> {
    let base = BaseProxy::builder(connection)
        .path(session.clone())?
        .build()
        .await?;
    let rpm = RpmProxy::builder(connection)
        .path(session.clone())?
        .build()
        .await?;
    let goal = GoalProxy::builder(connection)
        .path(session.clone())?
        .build()
        .await?;

    // subscribe before starting, so no signal is missed
    let mut download_add_new = base.receive_download_add_new().await?;
    let mut download_progress = base.receive_download_progress().await?;
    let mut download_end = base.receive_download_end().await?;
    let mut action_start = rpm.receive_transaction_action_start().await?;
    let mut action_stop = rpm.receive_transaction_action_stop().await?;
    let mut script_error = rpm.receive_transaction_script_error().await?;
    let mut unpack_error = rpm.receive_transaction_unpack_error().await?;
    let mut after_complete = rpm.receive_transaction_after_complete().await?;

    let interactive = Value::from(false);
    let options = HashMap::from([("interactive", &interactive)]);
    let transaction = goal.do_transaction(options);
    tokio::pin!(transaction);
    let grace = tokio::time::sleep(Duration::from_secs(u32::MAX as u64));
    tokio::pin!(grace);

    let mut monitor = TransactionMonitor::default();
    let mut call = None;
    loop {
        tokio::select! {
            biased;
            Some(signal) = download_add_new.next() => {
                if let Ok(args) = signal.args() {
                    monitor.downloads.insert(
                        args.download_id().to_string(),
                        (args.description().to_string(), *args.total_to_download()),
                    );
                }
            }
            Some(signal) = download_progress.next() => {
                if let Ok(args) = signal.args() {
                    let description = monitor
                        .downloads
                        .get(*args.download_id())
                        .map(|(d, _)| d.clone())
                        .unwrap_or_else(|| args.download_id().to_string());
                    callbacks.download_progress(
                        &description,
                        *args.total_to_download() as f64,
                        *args.downloaded() as f64,
                    );
                }
            }
            Some(signal) = download_end.next() => {
                if let Ok(args) = signal.args() {
                    monitor.download_ended(
                        callbacks,
                        args.download_id(),
                        *args.transfer_status(),
                        args.message(),
                    );
                }
            }
            Some(signal) = action_start.next() => {
                if let Ok(args) = signal.args() {
                    callbacks.package_start(nevra_name(args.nevra()));
                }
            }
            Some(signal) = action_stop.next() => {
                if let Ok(args) = signal.args() {
                    callbacks.package_stop(nevra_name(args.nevra()));
                }
            }
            Some(signal) = script_error.next() => {
                if let Ok(args) = signal.args() {
                    monitor.script_errors.push(format!(
                        "Scriptlet (type {}) of {} failed with code {}",
                        args.scriptlet_type(),
                        args.nevra(),
                        args.return_code()
                    ));
                }
            }
            Some(signal) = unpack_error.next() => {
                if let Ok(args) = signal.args() {
                    monitor
                        .failures
                        .push(format!("Could not unpack {}", args.nevra()));
                }
            }
            Some(signal) = after_complete.next() => {
                if let Ok(args) = signal.args() {
                    monitor.success = Some(*args.success());
                }
            }
            result = &mut transaction, if call.is_none() => {
                call = Some(result);
                grace
                    .as_mut()
                    .reset(tokio::time::Instant::now() + SIGNALS_GRACE);
            }
            _ = &mut grace, if call.is_some() => break,
        }
    }

    monitor.result(call.unwrap_or(Ok(())))
}

/// Path of the file for the given repository.
fn repo_file_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.repo"))
}

/// Content of a repository file.
///
/// Like the dnf5-agama shim: a repository that cannot be loaded is reported
/// instead of skipped, and a key means checking both the metadata and the
/// packages (as gpgcheck=1 in a zypp repository).
fn repo_file(id: &str, url: &str, gpgkey: Option<&str>, priority: i32) -> String {
    let mut content = format!(
        "[{id}]\nname={id}\nbaseurl={url}\nenabled=1\npriority={priority}\nskip_if_unavailable=0\n"
    );
    match gpgkey {
        Some(key) => {
            content.push_str(&format!("gpgkey={key}\nrepo_gpgcheck=1\npkg_gpgcheck=1\n"));
        }
        None => content.push_str("repo_gpgcheck=0\npkg_gpgcheck=0\n"),
    }
    content
}

/// Package name of a NEVRA (`name-[epoch:]version-release.arch`).
fn nevra_name(nevra: &str) -> &str {
    let mut parts = nevra.rsplitn(3, '-');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(_), Some(_), Some(name)) => name,
        _ => nevra,
    }
}

/// Number of packages that a resolved transaction brings into the system.
fn packages_to_install(items: &[TransactionItem]) -> u32 {
    let inbound = ["Install", "Upgrade", "Downgrade", "Reinstall"];
    items
        .iter()
        .filter(|(object_type, action, ..)| {
            object_type == "Package" && inbound.contains(&action.as_str())
        })
        .count() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Recorder {
        downloads: Vec<(String, f64, f64)>,
    }

    impl CommitCallbacks for Recorder {
        fn download_progress(&mut self, description: &str, total: f64, downloaded: f64) {
            self.downloads
                .push((description.to_string(), total, downloaded));
        }
    }

    fn item(object_type: &str, action: &str) -> TransactionItem {
        (
            object_type.to_string(),
            action.to_string(),
            "User".to_string(),
            HashMap::new(),
            HashMap::new(),
        )
    }

    #[test]
    fn test_new_with_invalid_root() {
        assert!(Dnf5::new("bad\0root").is_err());
    }

    #[test]
    fn test_add_repo_writes_the_repo_file() {
        let root = tempfile::tempdir().unwrap();
        let dnf5 = Dnf5::new(root.path().to_str().unwrap()).unwrap();
        dnf5.add_repo(
            "oss",
            "https://example.net/oss",
            Some("https://example.net/key"),
            10,
        )
        .unwrap();
        let dir = dnf5.state.borrow_mut().repos_dir().unwrap();
        assert!(!root.path().join("etc/yum.repos.d").exists());
        let content = std::fs::read_to_string(dir.join("oss.repo")).unwrap();
        assert!(content.starts_with("[oss]\n"), "{content}");
        assert!(content.contains("\nbaseurl=https://example.net/oss\n"));
        assert!(content.contains("\npriority=10\n"));
        assert!(content.contains("\ngpgkey=https://example.net/key\n"));
        assert!(content.contains("\nrepo_gpgcheck=1\npkg_gpgcheck=1\n"));
    }

    #[test]
    fn test_add_repo_rejects_invalid_ids() {
        let root = tempfile::tempdir().unwrap();
        let dnf5 = Dnf5::new(root.path().to_str().unwrap()).unwrap();
        assert!(dnf5.add_repo("", "file:///repo", None, 99).is_err());
        assert!(dnf5
            .add_repo("../escape", "file:///repo", None, 99)
            .is_err());
        assert!(dnf5.add_repo("a]\n[b", "file:///repo", None, 99).is_err());
        assert!(dnf5.add_repo("ok", "file:///repo\nx=1", None, 99).is_err());
    }

    #[test]
    fn test_repo_file_without_key() {
        let content = repo_file("local", "file:///repo", None, 99);
        assert!(content.contains("\nskip_if_unavailable=0\n"));
        assert!(content.ends_with("repo_gpgcheck=0\npkg_gpgcheck=0\n"));
        assert!(!content.contains("gpgkey="));
    }

    #[test]
    fn test_select_without_loading() {
        let root = tempfile::tempdir().unwrap();
        let dnf5 = Dnf5::new(root.path().to_str().unwrap()).unwrap();
        assert!(dnf5.select("sudo", false).is_err());
        assert!(dnf5.resolve(false).is_err());
        assert_eq!(dnf5.packages_to_install(), 0);
    }

    #[test]
    fn test_commit_without_resolving() {
        let root = tempfile::tempdir().unwrap();
        let dnf5 = Dnf5::new(root.path().to_str().unwrap()).unwrap();
        assert!(dnf5.commit(&mut Recorder::default()).is_err());
    }

    #[test]
    fn test_nevra_name() {
        assert_eq!(
            nevra_name("agama-dnf5-test-1.0-1.noarch"),
            "agama-dnf5-test"
        );
        assert_eq!(nevra_name("bash-1:5.2.37-1.1.x86_64"), "bash");
        assert_eq!(nevra_name("odd"), "odd");
    }

    #[test]
    fn test_packages_to_install() {
        let items = vec![
            item("Package", "Install"),
            item("Package", "Upgrade"),
            item("Package", "Remove"),
            item("Group", "Install"),
        ];
        assert_eq!(packages_to_install(&items), 2);
    }

    #[test]
    fn test_check_repo() {
        let dir = std::env::temp_dir().join(format!("d5-check-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("repodata")).unwrap();
        let url = format!("file://{}", dir.display());
        assert!(check_repo("r", &url, None).unwrap().contains("no metadata"));
        std::fs::write(dir.join("repodata/repomd.xml"), "").unwrap();
        assert!(check_repo("r", &url, None).is_none());
        assert!(check_repo("r", "https://example.org/repo", None).is_none());

        let key = dir.join("key");
        let key_url = format!("file://{}", key.display());
        assert!(check_repo("r", &url, Some(&key_url))
            .unwrap()
            .contains("Cannot read"));
        std::fs::write(&key, "junk").unwrap();
        assert!(check_repo("r", &url, Some(&key_url))
            .unwrap()
            .contains("not a PGP"));
        std::fs::write(&key, "-----BEGIN PGP PUBLIC KEY BLOCK-----").unwrap();
        assert!(check_repo("r", &url, Some(&key_url)).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn test_parse_problems() {
        let owned = |v: Value| zbus::zvariant::OwnedValue::try_from(v).unwrap();
        let dict = Dict::from([
            ("action".to_string(), owned(Value::from(0u32))),
            ("problem".to_string(), owned(Value::from(1u32 << 1))),
            ("spec".to_string(), owned(Value::from("nothing"))),
            (
                "additional_data".to_string(),
                owned(Value::from(vec!["hint".to_string()])),
            ),
        ]);
        let bare = Dict::from([("problem".to_string(), owned(Value::from(1u32 << 20)))]);
        let messages = vec![
            "No match for argument: nothing".to_string(),
            "x".to_string(),
        ];
        let problems = parse_problems(&[dict.clone(), bare.clone()], &messages);
        assert_eq!(
            problems[0],
            Problem {
                kind: ProblemKind::NotFound,
                action: 0,
                spec: Some("nothing".to_string()),
                details: vec!["hint".to_string()],
                message: Some("No match for argument: nothing".to_string()),
            }
        );
        assert_eq!(problems[1].kind, ProblemKind::Other(1 << 20));
        assert_eq!(problems[1].spec, None);
        // different lengths: no way to tell which message goes where
        let problems = parse_problems(&[dict], &messages);
        assert_eq!(problems[0].message, None);
        assert_eq!(ProblemKind::from_bits(1), ProblemKind::Solver);
        assert_eq!(ProblemKind::from_bits(1 << 2), ProblemKind::Excluded);
    }

    #[test]
    fn test_read_failure() {
        assert_eq!(read_failure(&[]), "Could not read the repositories");
        let failed = vec![download_failure("repo:oss", "Bad signature")];
        assert_eq!(
            read_failure(&failed),
            "Could not read the repositories.\nDownload of the repository oss failed: Bad signature"
        );
        assert_eq!(
            download_failure("repo:oss", ""),
            "Download of the repository oss failed"
        );
    }

    #[test]
    fn test_download_ended() {
        let mut monitor = TransactionMonitor::default();
        let mut recorder = Recorder::default();
        monitor
            .downloads
            .insert("1".to_string(), ("bash".to_string(), 100));
        monitor
            .downloads
            .insert("2".to_string(), ("sudo".to_string(), 0));
        monitor
            .downloads
            .insert("3".to_string(), ("vim".to_string(), 10));
        monitor.download_ended(&mut recorder, "1", TRANSFER_SUCCESSFUL, "");
        monitor.download_ended(&mut recorder, "2", TRANSFER_ALREADY_EXISTS, "");
        monitor.download_ended(&mut recorder, "3", 2, "timeout");
        assert_eq!(
            recorder.downloads,
            vec![
                ("bash".to_string(), 100.0, 100.0),
                ("sudo".to_string(), 1.0, 1.0)
            ]
        );
        assert_eq!(monitor.failures, vec!["Download of vim failed: timeout"]);
    }

    #[test]
    fn test_transaction_result() {
        assert!(TransactionMonitor::default().result(Ok(())).is_ok());

        let incomplete = TransactionMonitor {
            success: Some(false),
            script_errors: vec!["Scriptlet (type 1) of a-1-1.noarch failed".to_string()],
            ..Default::default()
        };
        let error = incomplete.result(Ok(())).unwrap_err().to_string();
        assert!(error.contains("did not complete"), "{error}");
        assert!(error.contains("Scriptlet"), "{error}");

        // scriptlet errors alone do not fail the transaction
        let warnings = TransactionMonitor {
            success: Some(true),
            script_errors: vec!["Scriptlet (type 3) of a-1-1.noarch failed".to_string()],
            ..Default::default()
        };
        assert!(warnings.result(Ok(())).is_ok());

        let failed_call = TransactionMonitor::default()
            .result(Err(zbus::Error::Failure("rpm failed".to_string())))
            .unwrap_err()
            .to_string();
        assert!(failed_call.contains("rpm failed"), "{failed_call}");
    }
}
