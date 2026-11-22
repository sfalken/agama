use std::ffi::CString;

use dnf5_agama_sys::Dnf5Status;
use errors::Dnf5Result;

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
    use super::Dnf5;

    #[test]
    fn test_new() {
        let root = tempfile::tempdir().unwrap();
        let dnf5 = Dnf5::new(root.path().to_str().unwrap());
        assert!(dnf5.is_ok(), "{:?}", dnf5.err());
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
