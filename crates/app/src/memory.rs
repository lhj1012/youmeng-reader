//! Process memory housekeeping.
//!
//! Whole-book shaping in egui produces many temporary galleys in one frame. Once the
//! compact line index has been built, those temporaries are dead; asking Windows to trim
//! the working set returns the now-unused resident pages to the OS without touching the
//! live document index. Private commit may stay reserved by the allocator, so this is a
//! resident-footprint optimisation, not a promise about commit charge.

/// Trim this process's working set (no-op on non-Windows).
pub fn trim_working_set() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> isize;
            fn SetProcessWorkingSetSize(
                process: isize,
                minimum_working_set_size: usize,
                maximum_working_set_size: usize,
            ) -> i32;
        }
        unsafe {
            // (usize::MAX, usize::MAX) is the documented (-1, -1) "trim as much as possible" request.
            let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        }
    }
}
