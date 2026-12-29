use iced::widget::image;
use objc2::AnyThread;
use objc2_app_kit::{
    NSBitmapImageRep, NSCalibratedRGBColorSpace, NSCompositingOperation, NSGraphicsContext,
    NSWorkspace,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use std::path::Path;

/// Extract the native macOS icon (including file associations, `.app` bundles,
/// and special folders like Documents, Downloads, Desktop, iCloud Drive) as RGBA.
pub fn extract_nsworkspace_icon(path: &Path) -> Option<image::Handle> {
    let path_str = path.to_str()?;
    let size: usize = 32;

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
        let mut rgba = std::slice::from_raw_parts(data_ptr, size * size * 4).to_vec();

        // Unpremultiply alpha from Cocoa's premultiplied RGBA buffer.
        for px in rgba.as_chunks_mut::<4>().0 {
            let a = px[3] as u16;
            if a > 0 && a < 255 {
                px[0] = ((px[0] as u16 * 255) / a).min(255) as u8;
                px[1] = ((px[1] as u16 * 255) / a).min(255) as u8;
                px[2] = ((px[2] as u16 * 255) / a).min(255) as u8;
            }
        }

        Some(image::Handle::from_rgba(size as u32, size as u32, rgba))
    }
}
