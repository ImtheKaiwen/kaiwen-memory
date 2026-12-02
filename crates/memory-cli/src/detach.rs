//! The one place in the production workspace that needs `unsafe` (the workspace default is
//! `unsafe_code = "deny"`): two Win32 calls.
//!
//! Why: on Windows `CreateProcess` hands every INHERITABLE handle of the parent to the child. If
//! `kaiwen-memory start` runs with its output captured (a script, an IDE, CI, a test harness), the
//! capturing pipe's write end is inheritable, so the detached daemon would keep that pipe open for
//! its whole lifetime and the caller would wait for end-of-file forever. Clearing the inherit flag
//! on this process's standard handles before spawning the daemon fixes that; the daemon still
//! receives exactly the explicit null/file stdio handles `std::process::Command` duplicates for it.

#![allow(unsafe_code)]

/// Mark stdin, stdout and stderr of THIS process as non-inheritable (no-op elsewhere).
pub fn make_std_handles_non_inheritable() {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        type Handle = *mut c_void;
        unsafe extern "system" {
            fn GetStdHandle(n_std_handle: u32) -> Handle;
            fn SetHandleInformation(h: Handle, mask: u32, flags: u32) -> i32;
        }
        const HANDLE_FLAG_INHERIT: u32 = 1;
        // STD_INPUT_HANDLE (-10), STD_OUTPUT_HANDLE (-11), STD_ERROR_HANDLE (-12) as u32
        for id in [-10i32, -11, -12] {
            // SAFETY: both functions are plain Win32 calls that take a handle value and flags; an
            // invalid or null handle makes them fail harmlessly (we ignore the result). No pointer
            // is dereferenced and no Rust-owned memory is touched.
            unsafe {
                let h = GetStdHandle(id as u32);
                if !h.is_null() && h as isize != -1 {
                    SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0);
                }
            }
        }
    }
}
