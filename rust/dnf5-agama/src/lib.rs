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
        let c_root = CString::new(root).map_err(|e| Dnf5Error::new(&e.to_string()))?;
        let mut status = Dnf5Status::default();
        unsafe {
            let ptr = dnf5_agama_sys::dnf5_new(c_root.as_ptr(), &mut status as *mut _);
            status_to_result(status, Self { ptr })
        }
    }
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
    fn test_new_with_invalid_root() {
        assert!(Dnf5::new("bad\0root").is_err());
    }
}
