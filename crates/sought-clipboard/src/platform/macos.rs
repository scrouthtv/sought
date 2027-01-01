use crate::image_conv;
use crate::{ClipboardContent, ClipboardData, ClipboardDataKind, ClipboardFiles, FileTransferKind};
use image::ImageFormat;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{
    NSPasteboard, NSPasteboardItem, NSPasteboardTypeHTML, NSPasteboardTypePNG,
    NSPasteboardTypeString, NSPasteboardTypeTIFF, NSPasteboardWriting,
};
use objc2_foundation::{NSArray, NSData, NSString, NSURL};
use std::path::PathBuf;

const CUT_MARKER_TYPE: &str = "dev.sought.cut-files";

pub fn set_files(paths: &[PathBuf], kind: FileTransferKind) -> Result<(), String> {
    let pb = NSPasteboard::generalPasteboard();
    pb.clearContents();

    let mut items: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> =
        Vec::with_capacity(paths.len());
    for path in paths {
        let s = NSString::from_str(&path.to_string_lossy());
        let url = NSURL::fileURLWithPath(&s);
        let item = NSPasteboardItem::new();
        if let Some(url_str) = url.absoluteString() {
            item.setString_forType(&url_str, &NSString::from_str("public.file-url"));
        }
        if kind == FileTransferKind::Cut {
            item.setString_forType(&NSString::from_str("1"), &NSString::from_str(CUT_MARKER_TYPE));
        }
        items.push(ProtocolObject::from_retained(item));
    }
    let arr = NSArray::from_retained_slice(&items);
    if !pb.writeObjects(&arr) {
        return Err("Failed to write files to NSPasteboard".to_string());
    }
    Ok(())
}

pub fn set_text(text: &str) -> Result<(), String> {
    let pb = NSPasteboard::generalPasteboard();
    pb.clearContents();
    let ns_text = NSString::from_str(text);
    unsafe {
        if !pb.setString_forType(&ns_text, NSPasteboardTypeString) {
            return Err("Failed to write text to NSPasteboard".to_string());
        }
    }
    Ok(())
}

pub fn set_image_png(png_bytes: &[u8]) -> Result<(), String> {
    let pb = NSPasteboard::generalPasteboard();
    pb.clearContents();
    let data = NSData::with_bytes(png_bytes);
    unsafe {
        if !pb.setData_forType(Some(&data), NSPasteboardTypePNG) {
            return Err("Failed to write PNG image to NSPasteboard".to_string());
        }
    }
    Ok(())
}

pub fn clear() -> Result<(), String> {
    let pb = NSPasteboard::generalPasteboard();
    pb.clearContents();
    Ok(())
}

pub fn read() -> Result<ClipboardContent, String> {
    let pb = NSPasteboard::generalPasteboard();

    // 1. Files
    if let Some(items) = pb.pasteboardItems() {
        let mut paths = Vec::new();
        let mut is_cut = false;
        let cut_type = NSString::from_str(CUT_MARKER_TYPE);
        let file_url_type = NSString::from_str("public.file-url");

        for item in items.iter() {
            if let Some(url_str) = item.stringForType(&file_url_type)
                && let Some(url) = NSURL::URLWithString(&url_str)
                && let Some(path) = url.path()
            {
                paths.push(PathBuf::from(path.to_string()));
            }
            if item.stringForType(&cut_type).is_some() {
                is_cut = true;
            }
        }
        if !paths.is_empty() {
            let kind = if is_cut {
                FileTransferKind::Cut
            } else {
                FileTransferKind::Copy
            };
            return Ok(ClipboardContent::Files(ClipboardFiles { kind, paths }));
        }
    }

    // 2. Images (PNG > TIFF -> PNG)
    unsafe {
        if let Some(data) = pb.dataForType(NSPasteboardTypePNG) {
            let bytes = data.to_vec();
            if !bytes.is_empty() {
                return Ok(ClipboardContent::Data(ClipboardData::new(
                    ClipboardDataKind::Png,
                    bytes,
                )));
            }
        }
        if let Some(data) = pb.dataForType(NSPasteboardTypeTIFF) {
            let bytes = data.to_vec();
            if !bytes.is_empty()
                && let Ok((png, dims)) = image_conv::bmp_or_tiff_to_png(&bytes, ImageFormat::Tiff)
            {
                return Ok(ClipboardContent::Data(ClipboardData::with_dimensions(
                    ClipboardDataKind::Png,
                    png,
                    Some(dims),
                )));
            }
        }

        // 3. Text / HTML
        if let Some(s) = pb.stringForType(NSPasteboardTypeString) {
            let text = s.to_string();
            if !text.is_empty() {
                return Ok(ClipboardContent::Data(ClipboardData::new(
                    ClipboardDataKind::Text,
                    text.into_bytes(),
                )));
            }
        }
        if let Some(s) = pb.stringForType(NSPasteboardTypeHTML) {
            let html = s.to_string();
            if !html.is_empty() {
                return Ok(ClipboardContent::Data(ClipboardData::new(
                    ClipboardDataKind::Html,
                    html.into_bytes(),
                )));
            }
        }
    }

    Ok(ClipboardContent::Empty)
}
