//! Process memory counters (Windows only; `None` elsewhere). Tiny FFI shim to avoid a
//! dependency. This is the only `unsafe` in the spike.

#[derive(Clone, Copy, Debug)]
pub struct MemInfo {
    pub working_set_bytes: u64,
    pub peak_working_set_bytes: u64,
}

#[cfg(windows)]
pub fn current() -> Option<MemInfo> {
    use std::ffi::c_void;

    #[repr(C)]
    struct Counters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn K32GetProcessMemoryInfo(h: *mut c_void, c: *mut Counters, cb: u32) -> i32;
    }

    let mut c = Counters {
        cb: std::mem::size_of::<Counters>() as u32,
        page_fault_count: 0,
        peak_working_set_size: 0,
        working_set_size: 0,
        quota_peak_paged_pool_usage: 0,
        quota_paged_pool_usage: 0,
        quota_peak_non_paged_pool_usage: 0,
        quota_non_paged_pool_usage: 0,
        pagefile_usage: 0,
        peak_pagefile_usage: 0,
    };
    // SAFETY: `c` is a valid, correctly sized PROCESS_MEMORY_COUNTERS; the pseudo-handle
    // returned by GetCurrentProcess is always valid for the calling process.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    (ok != 0).then_some(MemInfo {
        working_set_bytes: c.working_set_size as u64,
        peak_working_set_bytes: c.peak_working_set_size as u64,
    })
}

#[cfg(not(windows))]
pub fn current() -> Option<MemInfo> {
    None
}
