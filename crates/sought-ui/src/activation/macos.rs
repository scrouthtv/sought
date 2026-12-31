use objc2::runtime::Bool;
use objc2::{msg_send, sel};
use objc2_app_kit::{NSApplication, NSApplicationActivationOptions, NSRunningApplication};
use objc2_foundation::MainThreadMarker;
use sought_apps::LaunchOutcome;

/// Perform cooperative activation on the main UI thread (macOS 14+ Sonoma/Sequoia)
/// so an already-running target application is allowed to come to the foreground.
pub fn activate_after_launch(outcome: &LaunchOutcome) {
    let Some(pid) = outcome.target_pid else {
        return;
    };
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(target) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    let can_yield: bool = unsafe {
        msg_send![&*app, respondsToSelector: sel!(yieldActivationToApplication:)]
    };
    if can_yield {
        let _: () = unsafe { msg_send![&*app, yieldActivationToApplication: &*target] };
        let _: Bool = unsafe { msg_send![&*target, activateWithOptions: 0usize] };
    } else {
        #[allow(deprecated)]
        let _ = target.activateWithOptions(
            NSApplicationActivationOptions::ActivateIgnoringOtherApps,
        );
    }
}
