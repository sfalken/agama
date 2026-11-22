use std::os::raw::c_char;

pub(crate) unsafe fn string_from_ptr(c_ptr: *const c_char) -> String {
    String::from_utf8_lossy(std::ffi::CStr::from_ptr(c_ptr).to_bytes()).into_owned()
}

pub(crate) unsafe fn status_to_result<R>(
    mut status: dnf5_agama_sys::Dnf5Status,
    result: R,
) -> Result<R, crate::Dnf5Error> {
    let res = if status.state == dnf5_agama_sys::Dnf5State_DNF5_SUCCEED {
        Ok(result)
    } else {
        Err(crate::Dnf5Error::new(
            string_from_ptr(status.error).as_str(),
        ))
    };
    dnf5_agama_sys::dnf5_free_status(&mut status as *mut _);

    res
}
