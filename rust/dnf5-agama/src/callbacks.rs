use std::os::raw::{c_char, c_void};

use crate::helpers::string_from_ptr;

/// Callbacks to follow the progress of the installation.
///
/// All the methods are optional.
pub trait CommitCallbacks {
    /// Progress of a download.
    ///
    /// * `description`: what is being downloaded (e.g., a package name).
    /// * `total`: bytes to download.
    /// * `downloaded`: bytes already downloaded.
    fn download_progress(&mut self, _description: &str, _total: f64, _downloaded: f64) {}

    /// A package is going to be installed.
    fn package_start(&mut self, _name: &str) {}

    /// A package was installed.
    fn package_stop(&mut self, _name: &str) {}
}

/// Builds the C callbacks. They use the given object, which must outlive them.
pub(crate) fn to_c<C: CommitCallbacks>(callbacks: &mut C) -> dnf5_agama_sys::Dnf5CommitCallbacks {
    dnf5_agama_sys::Dnf5CommitCallbacks {
        download_progress: Some(download_progress::<C>),
        package_start: Some(package_start::<C>),
        package_stop: Some(package_stop::<C>),
        user_data: callbacks as *mut C as *mut c_void,
    }
}

unsafe extern "C" fn download_progress<C: CommitCallbacks>(
    description: *const c_char,
    total: f64,
    downloaded: f64,
    user_data: *mut c_void,
) {
    let callbacks = &mut *(user_data as *mut C);
    callbacks.download_progress(&string_from_ptr(description), total, downloaded);
}

unsafe extern "C" fn package_start<C: CommitCallbacks>(
    name: *const c_char,
    user_data: *mut c_void,
) {
    let callbacks = &mut *(user_data as *mut C);
    callbacks.package_start(&string_from_ptr(name));
}

unsafe extern "C" fn package_stop<C: CommitCallbacks>(name: *const c_char, user_data: *mut c_void) {
    let callbacks = &mut *(user_data as *mut C);
    callbacks.package_stop(&string_from_ptr(name));
}
