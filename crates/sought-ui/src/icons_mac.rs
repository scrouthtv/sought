use iced::widget::image;
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{
    NSBitmapImageRep, NSCalibratedRGBColorSpace, NSCompositingOperation, NSGraphicsContext,
    NSWorkspace,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

unsafe extern "C" {
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(
        queue: *const c_void,
        context: *mut c_void,
        work: extern "C" fn(*mut c_void),
    );
}

/// Run `f` synchronously on the macOS main thread.
///
/// If already on the main thread, executes inline; otherwise dispatches onto Grand Central
/// Dispatch's main queue (`_dispatch_main_q`) and awaits the result on a one-shot channel.
fn run_on_main_thread<T, F>(f: F) -> Option<T>
where
    T: Send + 'static,
    F: FnOnce(MainThreadMarker) -> T + Send + 'static,
{
    if let Some(mtm) = MainThreadMarker::new() {
        return Some(f(mtm));
    }

    let (tx, rx) = mpsc::sync_channel::<T>(1);
    let task: Box<dyn FnOnce() + Send> = Box::new(move || {
        // SAFETY: executing on `_dispatch_main_q`, which is always the AppKit main thread.
        let mtm = unsafe { MainThreadMarker::new_unchecked() };
        let _ = tx.send(f(mtm));
    });
    let raw = Box::into_raw(Box::new(task)) as *mut c_void;

    extern "C" fn trampoline(ctx: *mut c_void) {
        let boxed = unsafe { Box::from_raw(ctx as *mut Box<dyn FnOnce() + Send>) };
        boxed();
    }

    unsafe {
        dispatch_async_f(&_dispatch_main_q as *const c_void, raw, trampoline);
    }
    rx.recv().ok()
}

/// Extract premultiplied `size×size` RGBA icon bytes for `path` using AppKit on the main thread.
fn extract_premultiplied_rgba_on_main(
    _mtm: MainThreadMarker,
    path: &Path,
    size: usize,
) -> Option<Vec<u8>> {
    let path_str = path.to_str()?;

    unsafe {
        let workspace = NSWorkspace::sharedWorkspace();
        let ns_path = NSString::from_str(path_str);
        let ns_image = workspace.iconForFile(&ns_path);

        let bitmap_rep = NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            size as isize,
            size as isize,
            8,
            4,
            true,
            false,
            NSCalibratedRGBColorSpace,
            (size * 4) as isize,
            32,
        )?;

        let ctx = NSGraphicsContext::graphicsContextWithBitmapImageRep(&bitmap_rep)?;
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&ctx));

        let dst_rect = NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(size as f64, size as f64),
        );
        ns_image.drawInRect_fromRect_operation_fraction(
            dst_rect,
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0)),
            NSCompositingOperation::Copy,
            1.0,
        );

        NSGraphicsContext::restoreGraphicsState_class();

        let data_ptr = bitmap_rep.bitmapData();
        if data_ptr.is_null() {
            return None;
        }
        Some(std::slice::from_raw_parts(data_ptr, size * size * 4).to_vec())
    }
}

fn unpremultiply_to_handle(mut rgba: Vec<u8>, size: usize) -> image::Handle {
    // Unpremultiply alpha from Cocoa's premultiplied RGBA buffer off the main thread.
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3] as u16;
        if a > 0 && a < 255 {
            px[0] = ((px[0] as u16 * 255) / a).min(255) as u8;
            px[1] = ((px[1] as u16 * 255) / a).min(255) as u8;
            px[2] = ((px[2] as u16 * 255) / a).min(255) as u8;
        }
    }
    image::Handle::from_rgba(size as u32, size as u32, rgba)
}

/// Extract native macOS icons (including file associations, `.app` bundles, and special folders)
/// for a batch of paths at `desired_px × desired_px`, dispatching AppKit drawing onto the main
/// thread in a single hop and performing RGBA unpremultiplication on the caller's background
/// worker thread.
pub fn extract_nsworkspace_icons_batch(
    paths: Vec<PathBuf>,
    desired_px: u16,
) -> Vec<Option<image::Handle>> {
    if paths.is_empty() {
        return Vec::new();
    }
    let size = (desired_px as usize).clamp(16, 512);
    let Some(raw_buffers) = run_on_main_thread(move |mtm| {
        paths
            .iter()
            .map(|p| extract_premultiplied_rgba_on_main(mtm, p, size))
            .collect::<Vec<_>>()
    }) else {
        return Vec::new();
    };
    raw_buffers
        .into_iter()
        .map(|opt| opt.map(|buf| unpremultiply_to_handle(buf, size)))
        .collect()
}
