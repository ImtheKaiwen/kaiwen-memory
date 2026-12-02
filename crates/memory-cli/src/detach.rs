//! The only `unsafe` in the production workspace (the default is `unsafe_code = "deny"`), isolated
//! in this one module behind a safe API: three Win32 calls on this process's own standard handles.
//!
//! Why: on Windows `CreateProcess` hands every INHERITABLE handle of the parent to the child. If
//! `kaiwen-memory start` runs with its output captured (a script, an IDE, CI, a test harness), the
//! capturing pipe's write end is inheritable, so the detached daemon would keep that pipe open for
//! its whole lifetime and the caller would wait for end-of-file forever. Clearing the inherit flag
//! on this process's standard handles before spawning the daemon fixes that; the daemon still
//! receives exactly the explicit null/file stdio handles `std::process::Command` duplicates for it.
//!
//! Review notes (the whole surface):
//! * `GetStdHandle(n)` returns this process's handle or NULL/INVALID_HANDLE_VALUE (-1); both are
//!   filtered out before use. The STD_* constants are the documented DWORD values 0xFFFFFFF6..F4
//!   (that is -10, -11, -12 as `u32`).
//! * `SetHandleInformation(h, INHERIT, 0)` / `GetHandleInformation(h, &mut flags)` take a handle
//!   value; a bad handle makes them return 0 (we report it), never undefined behaviour. The only
//!   pointer passed is `&mut u32` to a local.
//! * No Rust-owned memory is shared with the OS and no handle is closed or created here.

#![allow(unsafe_code)]

#[cfg(windows)]
mod sys {
    use std::ffi::c_void;

    pub type Handle = *mut c_void;

    unsafe extern "system" {
        fn GetStdHandle(n_std_handle: u32) -> Handle;
        fn SetHandleInformation(h: Handle, mask: u32, flags: u32) -> i32;
        #[cfg(test)]
        fn GetHandleInformation(h: Handle, flags: *mut u32) -> i32;
    }

    const HANDLE_FLAG_INHERIT: u32 = 1;
    /// STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE
    const STD_IDS: [u32; 3] = [0xFFFF_FFF6, 0xFFFF_FFF5, 0xFFFF_FFF4];

    fn std_handle(id: u32) -> Option<Handle> {
        // SAFETY: plain query of a process-wide value; no pointers involved.
        let h = unsafe { GetStdHandle(id) };
        (!h.is_null() && h as isize != -1).then_some(h)
    }

    /// Clear the inherit flag of every valid standard handle. Returns how many were changed.
    pub fn clear_inherit() -> Result<usize, String> {
        let mut changed = 0;
        for id in STD_IDS {
            if let Some(h) = std_handle(id) {
                // SAFETY: `h` is a handle value owned by this process; the call only edits flags.
                if unsafe { SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0) } == 0 {
                    return Err(format!(
                        "SetHandleInformation failed for standard handle {id:#x}"
                    ));
                }
                changed += 1;
            }
        }
        Ok(changed)
    }

    /// Inheritable state of each valid standard handle (tests).
    #[cfg(test)]
    pub fn inheritable() -> Vec<bool> {
        STD_IDS
            .iter()
            .filter_map(|id| std_handle(*id))
            .map(|h| {
                let mut flags = 0u32;
                // SAFETY: `flags` is a live local; the function writes one u32 through the pointer.
                let ok = unsafe { GetHandleInformation(h, &mut flags) };
                ok != 0 && flags & HANDLE_FLAG_INHERIT != 0
            })
            .collect()
    }
}

/// Mark stdin, stdout and stderr of THIS process as non-inheritable (no-op elsewhere).
pub fn make_std_handles_non_inheritable() -> Result<(), String> {
    #[cfg(windows)]
    {
        sys::clear_inherit().map(|_| ())
    }
    #[cfg(not(windows))]
    {
        Ok(())
    }
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn standard_handles_are_not_inheritable_afterwards() {
        super::make_std_handles_non_inheritable().unwrap();
        assert!(super::sys::inheritable().iter().all(|i| !i));
        // idempotent
        super::make_std_handles_non_inheritable().unwrap();
    }
}
