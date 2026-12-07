//! Process DPI awareness.
//!
//! Windows virtualizes coordinates for DPI-unaware processes: on a 1920x1080
//! monitor at 125% they report 1536x864. The wallpaper windows are sized from
//! monitor rectangles, so awareness must be declared before anything queries
//! the display or creates a window - including the Slint backend, which would
//! otherwise set it later, after the wallpaper windows already exist.

use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

/// Make this process per-monitor DPI aware (V2).
///
/// Must run before the first window is created or monitor queried: Windows
/// locks the process's awareness once it has a window. A failure is harmless
/// and ignored - it means awareness was already declared (by a manifest, by
/// another component such as the Slint backend, or by an earlier call), which
/// is exactly the state this function wants.
pub fn set_process_dpi_awareness() {
    // SAFETY: no pointers cross the FFI boundary; the context is a static
    // pseudo-handle defined by the Windows SDK.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_PER_MONITOR_AWARE, GetAwarenessFromDpiAwarenessContext,
        GetThreadDpiAwarenessContext,
    };

    use super::*;

    #[test]
    fn declaring_awareness_makes_the_process_per_monitor_aware() {
        set_process_dpi_awareness();

        // SAFETY: both calls only read this thread's DPI context.
        let awareness =
            unsafe { GetAwarenessFromDpiAwarenessContext(GetThreadDpiAwarenessContext()) };

        assert_eq!(awareness, DPI_AWARENESS_PER_MONITOR_AWARE);
    }
}
