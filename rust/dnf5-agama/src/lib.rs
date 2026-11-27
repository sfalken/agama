use std::ffi::CString;

use dnf5_agama_sys::Dnf5Status;
use errors::Dnf5Result;

pub mod callbacks;
pub use callbacks::CommitCallbacks;
pub mod errors;
pub use errors::Dnf5Error;

mod helpers;
use helpers::status_to_result;

/// Context to install software with libdnf5.
///
/// It is intentionally !Send and !Sync as it holds a raw pointer to the libdnf5
/// objects, which should be used from a single thread.
#[derive(Debug)]
pub struct Dnf5 {
    ptr: *mut dnf5_agama_sys::Dnf5,
}

impl Dnf5 {
    /// Creates a context to install software into the given root.
    ///
    /// * `root`: directory of the target system.
    pub fn new(root: &str) -> Dnf5Result<Self> {
        let c_root = to_cstring(root)?;
        let mut status = Dnf5Status::default();
        unsafe {
            let ptr = dnf5_agama_sys::dnf5_new(c_root.as_ptr(), &mut status as *mut _);
            status_to_result(status, Self { ptr })
        }
    }

    /// Appends the libdnf5 log messages to a file.
    ///
    /// * `dir`: absolute path of the directory of the log file.
    /// * `filename`: name of the log file.
    pub fn log_to_file(&self, dir: &str, filename: &str) -> Dnf5Result<()> {
        let c_dir = to_cstring(dir)?;
        let c_filename = to_cstring(filename)?;
        let mut status = Dnf5Status::default();
        unsafe {
            dnf5_agama_sys::dnf5_log_to_file(
                self.ptr,
                c_dir.as_ptr(),
                c_filename.as_ptr(),
                &mut status as *mut _,
            );
            status_to_result(status, ())
        }
    }

    /// Adds a repository. It must be called before loading the repositories.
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
        let c_id = to_cstring(id)?;
        let c_url = to_cstring(url)?;
        let c_gpgkey = gpgkey.map(to_cstring).transpose()?;
        let mut status = Dnf5Status::default();
        unsafe {
            dnf5_agama_sys::dnf5_add_repo(
                self.ptr,
                c_id.as_ptr(),
                c_url.as_ptr(),
                c_gpgkey.as_ref().map_or(std::ptr::null(), |k| k.as_ptr()),
                priority,
                &mut status as *mut _,
            );
            status_to_result(status, ())
        }
    }

    /// Loads the metadata of the added repositories and the installed packages.
    ///
    /// It can be called only once.
    pub fn load_repos(&self) -> Dnf5Result<()> {
        let mut status = Dnf5Status::default();
        unsafe {
            dnf5_agama_sys::dnf5_load_repos(self.ptr, &mut status as *mut _);
            status_to_result(status, ())
        }
    }

    /// Marks a package for installation, which is evaluated by [Self::resolve].
    ///
    /// * `spec`: package name or any other package spec.
    /// * `skip_if_missing`: ignore the request if nothing matches the spec.
    pub fn select(&self, spec: &str, skip_if_missing: bool) -> Dnf5Result<()> {
        let c_spec = to_cstring(spec)?;
        let mut status = Dnf5Status::default();
        unsafe {
            dnf5_agama_sys::dnf5_select(
                self.ptr,
                c_spec.as_ptr(),
                skip_if_missing,
                &mut status as *mut _,
            );
            status_to_result(status, ())
        }
    }

    /// Runs the dependency solver. It fails if the solver finds any problem.
    ///
    /// * `only_required`: do not install the recommended packages.
    pub fn resolve(&self, only_required: bool) -> Dnf5Result<()> {
        let mut status = Dnf5Status::default();
        unsafe {
            dnf5_agama_sys::dnf5_resolve(self.ptr, only_required, &mut status as *mut _);
            status_to_result(status, ())
        }
    }

    /// Number of packages to install, as found by the last [Self::resolve].
    pub fn packages_to_install(&self) -> u32 {
        unsafe { dnf5_agama_sys::dnf5_packages_to_install(self.ptr) }
    }

    /// Downloads the packages found by [Self::resolve] and installs them.
    ///
    /// * `callbacks`: object to follow the progress.
    pub fn commit<C: CommitCallbacks>(&self, callbacks: &mut C) -> Dnf5Result<()> {
        let c_callbacks = callbacks::to_c(callbacks);
        let mut status = Dnf5Status::default();
        unsafe {
            dnf5_agama_sys::dnf5_commit(self.ptr, &c_callbacks as *const _, &mut status as *mut _);
            status_to_result(status, ())
        }
    }
}

fn to_cstring(value: &str) -> Dnf5Result<CString> {
    CString::new(value).map_err(|e| Dnf5Error::new(&e.to_string()))
}

impl Drop for Dnf5 {
    fn drop(&mut self) {
        unsafe {
            dnf5_agama_sys::dnf5_free(self.ptr);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CommitCallbacks, Dnf5};

    #[test]
    fn test_new() {
        let root = tempfile::tempdir().unwrap();
        let dnf5 = Dnf5::new(root.path().to_str().unwrap());
        assert!(dnf5.is_ok(), "{:?}", dnf5.err());
    }

    #[test]
    fn test_log_to_file() {
        let root = tempfile::tempdir().unwrap();
        let logs = tempfile::tempdir().unwrap();
        let dnf5 = Dnf5::new(root.path().to_str().unwrap()).unwrap();
        dnf5.log_to_file(logs.path().to_str().unwrap(), "test.log")
            .unwrap();
        let url = format!("file://{}/fixtures/repo", env!("CARGO_MANIFEST_DIR"));
        dnf5.add_repo("fixture", &url, None, 99).unwrap();
        dnf5.load_repos().unwrap();
        dnf5.select("agama-dnf5-test", false).unwrap();
        dnf5.resolve(false).unwrap();

        let log = std::fs::read_to_string(logs.path().join("test.log")).unwrap();
        assert!(!log.is_empty());
    }

    #[test]
    fn test_load_repos_without_repositories() {
        let root = tempfile::tempdir().unwrap();
        let dnf5 = Dnf5::new(root.path().to_str().unwrap()).unwrap();
        let result = dnf5.load_repos();
        assert!(result.is_ok(), "{:?}", result.err());
    }

    #[test]
    fn test_load_repos_from_local_repository() {
        let root = tempfile::tempdir().unwrap();
        let dnf5 = Dnf5::new(root.path().to_str().unwrap()).unwrap();
        let url = format!("file://{}/fixtures/repo", env!("CARGO_MANIFEST_DIR"));
        dnf5.add_repo("fixture", &url, None, 99).unwrap();
        let result = dnf5.load_repos();
        assert!(result.is_ok(), "{:?}", result.err());
    }

    fn fixture_repo() -> (tempfile::TempDir, Dnf5) {
        let root = tempfile::tempdir().unwrap();
        let dnf5 = Dnf5::new(root.path().to_str().unwrap()).unwrap();
        let url = format!("file://{}/fixtures/repo", env!("CARGO_MANIFEST_DIR"));
        dnf5.add_repo("fixture", &url, None, 99).unwrap();
        dnf5.load_repos().unwrap();
        (root, dnf5)
    }

    #[test]
    fn test_resolve_with_dependencies() {
        let (_root, dnf5) = fixture_repo();
        dnf5.select("agama-dnf5-test", false).unwrap();
        let result = dnf5.resolve(false);
        assert!(result.is_ok(), "{:?}", result.err());
        // the package, its dependency and the recommended one
        assert_eq!(dnf5.packages_to_install(), 3);
    }

    #[test]
    fn test_resolve_only_required() {
        let (_root, dnf5) = fixture_repo();
        dnf5.select("agama-dnf5-test", false).unwrap();
        let result = dnf5.resolve(true);
        assert!(result.is_ok(), "{:?}", result.err());
        assert_eq!(dnf5.packages_to_install(), 2);
    }

    #[test]
    fn test_resolve_missing_package() {
        let (_root, dnf5) = fixture_repo();
        dnf5.select("does-not-exist", false).unwrap();
        let error = dnf5.resolve(false).unwrap_err();
        assert!(error.to_string().contains("does-not-exist"), "{error}");
    }

    #[test]
    fn test_resolve_skipping_missing_package() {
        let (_root, dnf5) = fixture_repo();
        dnf5.select("does-not-exist", true).unwrap();
        let result = dnf5.resolve(false);
        assert!(result.is_ok(), "{:?}", result.err());
        assert_eq!(dnf5.packages_to_install(), 0);
    }

    #[derive(Default)]
    struct Recorder {
        started: Vec<String>,
        stopped: Vec<String>,
    }

    impl CommitCallbacks for Recorder {
        fn package_start(&mut self, name: &str) {
            self.started.push(name.to_string());
        }

        fn package_stop(&mut self, name: &str) {
            self.stopped.push(name.to_string());
        }
    }

    // rpm changes the root directory, which needs root privileges. Run it with:
    // unshare -r cargo test -p dnf5-agama -- --ignored
    #[test]
    #[ignore = "needs root"]
    fn test_commit() {
        let (root, dnf5) = fixture_repo();
        dnf5.select("agama-dnf5-test", false).unwrap();
        dnf5.resolve(true).unwrap();

        let mut recorder = Recorder::default();
        let result = dnf5.commit(&mut recorder);
        assert!(result.is_ok(), "{:?}", result.err());

        let mut started = recorder.started.clone();
        started.sort();
        assert_eq!(started, vec!["agama-dnf5-test", "agama-dnf5-test-dep"]);
        assert_eq!(recorder.stopped.len(), 2);
        assert!(root.path().join("usr/lib/sysimage/rpm").exists());
    }

    #[test]
    fn test_commit_without_resolving() {
        let (_root, dnf5) = fixture_repo();
        assert!(dnf5.commit(&mut Recorder::default()).is_err());
    }

    #[test]
    fn test_load_repos_with_unreachable_repository() {
        let root = tempfile::tempdir().unwrap();
        let dnf5 = Dnf5::new(root.path().to_str().unwrap()).unwrap();
        dnf5.add_repo("missing", "file:///does/not/exist", None, 99)
            .unwrap();
        assert!(dnf5.load_repos().is_err());
    }

    #[test]
    fn test_new_with_invalid_root() {
        assert!(Dnf5::new("bad\0root").is_err());
    }
}
