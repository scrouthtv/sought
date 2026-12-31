use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};

/// Grant foreground-activation permission to launched or already-running target
/// applications while `sought` is still the foreground process.
pub fn prepare_foreground_handoff() {
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
}
