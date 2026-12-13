//! Which malloc the process uses; see the build script.

/// The version of the system jemalloc linked in, or `None` under glibc's malloc.
#[must_use]
pub fn jemalloc_version() -> Option<String> {
    imp::version()
}

#[cfg(system_jemalloc)]
mod imp {
    use std::ffi::{CStr, c_char, c_int, c_void};

    unsafe extern "C" {
        fn mallctl(
            name: *const c_char,
            oldp: *mut c_void,
            oldlenp: *mut usize,
            newp: *mut c_void,
            newlen: usize,
        ) -> c_int;
    }

    pub(super) fn version() -> Option<String> {
        let mut version: *const c_char = std::ptr::null();
        let mut len = size_of::<*const c_char>();
        // SAFETY: "version" is a read-only `const char *`, written to `version`.
        let status = unsafe {
            mallctl(
                c"version".as_ptr(),
                (&raw mut version).cast(),
                &raw mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        if status != 0 || version.is_null() {
            return None;
        }
        // SAFETY: jemalloc returns a static NUL-terminated string.
        Some(
            unsafe { CStr::from_ptr(version) }
                .to_string_lossy()
                .into_owned(),
        )
    }
}

#[cfg(not(system_jemalloc))]
mod imp {
    pub(super) fn version() -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reports_jemalloc_only_when_linked() {
        assert_eq!(super::jemalloc_version().is_some(), cfg!(system_jemalloc));
    }
}
