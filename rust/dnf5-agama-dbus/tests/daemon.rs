//! Tests against a running dnf5daemon-server.
//!
//! They need the daemon on the system bus and root privileges (the installroot
//! setting needs the base.Config.override polkit action). Run them with:
//!
//!   cargo test -p dnf5-agama-dbus --test daemon -- --ignored --test-threads=1
//!
//! The fixture repository is the one of the dnf5-agama crate. Set
//! `DNF5_AGAMA_FIXTURE_REPO` to its path when running the binary elsewhere.

use dnf5_agama_dbus::{CommitCallbacks, Dnf5, ProblemKind};

fn fixture_url() -> String {
    let path = std::env::var("DNF5_AGAMA_FIXTURE_REPO")
        .unwrap_or_else(|_| format!("{}/../dnf5-agama/fixtures/repo", env!("CARGO_MANIFEST_DIR")));
    format!("file://{path}")
}

fn fixture_repo() -> (tempfile::TempDir, Dnf5) {
    let root = tempfile::tempdir().unwrap();
    let dnf5 = Dnf5::new(root.path().to_str().unwrap()).unwrap();
    dnf5.add_repo("fixture", &fixture_url(), None, 99).unwrap();
    dnf5.load_repos().unwrap();
    (root, dnf5)
}

#[test]
#[ignore = "needs dnf5daemon-server and root"]
fn test_load_repos_without_repositories() {
    let root = tempfile::tempdir().unwrap();
    let dnf5 = Dnf5::new(root.path().to_str().unwrap()).unwrap();
    let result = dnf5.load_repos();
    assert!(result.is_ok(), "{:?}", result.err());
}

#[test]
#[ignore = "needs dnf5daemon-server and root"]
fn test_load_repos_twice() {
    let (_root, dnf5) = fixture_repo();
    assert!(dnf5.load_repos().is_err());
    assert!(dnf5.add_repo("late", &fixture_url(), None, 99).is_err());
}

#[test]
#[ignore = "needs dnf5daemon-server and root"]
fn test_load_repos_with_unreachable_repository() {
    let root = tempfile::tempdir().unwrap();
    let dnf5 = Dnf5::new(root.path().to_str().unwrap()).unwrap();
    dnf5.add_repo("missing", "file:///does/not/exist", None, 99)
        .unwrap();
    assert!(dnf5.load_repos().is_err());
}

#[test]
#[ignore = "needs dnf5daemon-server and root"]
fn test_load_repos_reports_missing_repository() {
    let root = tempfile::tempdir().unwrap();
    let dnf5 = Dnf5::new(root.path().to_str().unwrap()).unwrap();
    dnf5.add_repo("missing", "file:///does/not/exist", None, 99)
        .unwrap();
    let error = dnf5.load_repos().unwrap_err().to_string();
    assert!(error.contains("missing"), "{error}");
}

#[test]
#[ignore = "needs dnf5daemon-server and root"]
fn test_load_repos_reports_broken_metadata() {
    // the metadata exists, so only the daemon can tell it is broken
    let repo = tempfile::tempdir().unwrap();
    std::fs::create_dir(repo.path().join("repodata")).unwrap();
    std::fs::write(repo.path().join("repodata/repomd.xml"), "junk").unwrap();
    let root = tempfile::tempdir().unwrap();
    let dnf5 = Dnf5::new(root.path().to_str().unwrap()).unwrap();
    let url = format!("file://{}", repo.path().display());
    dnf5.add_repo("broken", &url, None, 99).unwrap();
    let error = dnf5.load_repos().unwrap_err().to_string();
    println!("{error}");
    assert!(error.contains("Could not read the repositories"), "{error}");
}

#[test]
#[ignore = "needs dnf5daemon-server and root"]
fn test_resolve_with_dependencies() {
    let (_root, dnf5) = fixture_repo();
    dnf5.select("agama-dnf5-test", false).unwrap();
    let result = dnf5.resolve(false);
    assert!(result.is_ok(), "{:?}", result.err());
    // the package, its dependency and the recommended one
    assert_eq!(dnf5.packages_to_install(), 3);
}

#[test]
#[ignore = "needs dnf5daemon-server and root"]
fn test_resolve_only_required() {
    let (_root, dnf5) = fixture_repo();
    dnf5.select("agama-dnf5-test", false).unwrap();
    let result = dnf5.resolve(true);
    assert!(result.is_ok(), "{:?}", result.err());
    assert_eq!(dnf5.packages_to_install(), 2);
    // and back, which reopens the session again
    dnf5.resolve(false).unwrap();
    assert_eq!(dnf5.packages_to_install(), 3);
}

#[test]
#[ignore = "needs dnf5daemon-server and root"]
fn test_resolve_single_package() {
    let (_root, dnf5) = fixture_repo();
    dnf5.select("agama-dnf5-test-dep", false).unwrap();
    dnf5.resolve(true).unwrap();
    assert_eq!(dnf5.packages_to_install(), 1);
}

#[test]
#[ignore = "needs dnf5daemon-server and root"]
fn test_resolve_missing_package() {
    let (_root, dnf5) = fixture_repo();
    dnf5.select("does-not-exist", false).unwrap();
    let error = dnf5.resolve(false).unwrap_err();
    assert!(error.to_string().contains("does-not-exist"), "{error}");
    eprintln!("problems: {:#?}", error.problems());
    let problems = error.problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].kind, ProblemKind::NotFound);
    assert_eq!(problems[0].spec.as_deref(), Some("does-not-exist"));
    assert!(problems[0]
        .message
        .as_ref()
        .unwrap()
        .contains("does-not-exist"));
    assert_eq!(dnf5.packages_to_install(), 0);
}

#[test]
#[ignore = "needs dnf5daemon-server and root"]
fn test_resolve_skipping_missing_package() {
    let (_root, dnf5) = fixture_repo();
    dnf5.select("does-not-exist", true).unwrap();
    let result = dnf5.resolve(false);
    assert!(result.is_ok(), "{:?}", result.err());
    assert_eq!(dnf5.packages_to_install(), 0);
}

#[derive(Default)]
struct Recorder {
    downloaded: Vec<String>,
    started: Vec<String>,
    stopped: Vec<String>,
}

impl CommitCallbacks for Recorder {
    fn download_progress(&mut self, description: &str, total: f64, downloaded: f64) {
        if total > 0.0 && downloaded >= total {
            self.downloaded.push(description.to_string());
        }
    }

    fn package_start(&mut self, name: &str) {
        self.started.push(name.to_string());
    }

    fn package_stop(&mut self, name: &str) {
        self.stopped.push(name.to_string());
    }
}

#[test]
#[ignore = "needs dnf5daemon-server and root"]
fn test_commit() {
    let (root, dnf5) = fixture_repo();
    dnf5.select("agama-dnf5-test", false).unwrap();
    dnf5.resolve(true).unwrap();

    let mut recorder = Recorder::default();
    let result = dnf5.commit(&mut recorder);
    assert!(result.is_ok(), "{:?}", result.err());

    let mut started = recorder.started.clone();
    started.sort();
    started.dedup();
    assert_eq!(started, vec!["agama-dnf5-test", "agama-dnf5-test-dep"]);
    assert!(!recorder.stopped.is_empty());
    assert!(root.path().join("usr/lib/sysimage/rpm").exists());
    // the repository definitions live on the host, not in the target
    assert!(!root.path().join("etc/yum.repos.d").exists());
    eprintln!(
        "downloads: {:?}, started: {:?}, stopped: {:?}",
        recorder.downloaded, recorder.started, recorder.stopped
    );
}
/// Signed remote repository, checked like Agama does (metadata and packages).
///
/// It needs network access. Set `DNF5_AGAMA_SIGNED_REPO` to use another
/// repository than Tumbleweed OSS, and `DNF5_AGAMA_SIGNED_REPO_KEY` to use
/// another key (a wrong key must make it fail).
#[test]
#[ignore = "needs dnf5daemon-server, root and network"]
fn test_signed_remote_repository() {
    let url = std::env::var("DNF5_AGAMA_SIGNED_REPO")
        .unwrap_or_else(|_| "https://download.opensuse.org/tumbleweed/repo/oss".to_string());
    let key = std::env::var("DNF5_AGAMA_SIGNED_REPO_KEY")
        .unwrap_or_else(|_| format!("{}/repodata/repomd.xml.key", url.trim_end_matches('/')));
    let root = tempfile::tempdir().unwrap();
    let dnf5 = Dnf5::new(root.path().to_str().unwrap()).unwrap();
    dnf5.add_repo("signed", &url, Some(&key), 99).unwrap();
    let result = dnf5.load_repos();
    assert!(result.is_ok(), "{:?}", result.err());
    dnf5.select("pattern() = minimal_base", false).unwrap();
    let result = dnf5.resolve(true);
    assert!(result.is_ok(), "{:?}", result.err());
    eprintln!("packages to install: {}", dnf5.packages_to_install());
    assert!(dnf5.packages_to_install() > 0);
}
