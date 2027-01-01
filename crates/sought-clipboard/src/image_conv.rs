use crate::ClipboardDataKind;
use image::ImageFormat;
use std::io::Cursor;

/// Convert PNG image bytes into a Windows `CF_DIB` buffer (BMP with the 14-byte
/// `BITMAPFILEHEADER` stripped) so legacy Win32 applications can paste copied images.
pub fn png_to_dib(png_bytes: &[u8]) -> Result<Vec<u8>, String> {
    let img = image::load_from_memory_with_format(png_bytes, ImageFormat::Png)
        .map_err(|err| format!("Failed to decode clipboard PNG: {err}"))?;
    let mut bmp_buf = Cursor::new(Vec::new());
    img.write_to(&mut bmp_buf, ImageFormat::Bmp)
        .map_err(|err| format!("Failed to encode clipboard DIB: {err}"))?;
    let bmp = bmp_buf.into_inner();
    if bmp.len() <= 14 {
        return Err("Encoded BMP buffer too short for CF_DIB".to_string());
    }
    Ok(bmp[14..].to_vec())
}

/// Convert a Windows `CF_DIB` or `CF_DIBV5` buffer (missing the 14-byte `BITMAPFILEHEADER`) to PNG.
pub fn dib_to_png(dib_bytes: &[u8]) -> Result<(Vec<u8>, (u32, u32)), String> {
    if dib_bytes.len() < 40 {
        return Err("Invalid DIB clipboard data (too short)".to_string());
    }
    let header_size = u32::from_le_bytes(dib_bytes[0..4].try_into().unwrap()) as usize;
    let bit_count = u16::from_le_bytes(dib_bytes[14..16].try_into().unwrap());
    let compression = u32::from_le_bytes(dib_bytes[16..20].try_into().unwrap());
    let clr_used = u32::from_le_bytes(dib_bytes[32..36].try_into().unwrap()) as usize;

    let palette_entries = if clr_used > 0 {
        clr_used
    } else if bit_count <= 8 {
        1usize << bit_count
    } else {
        0
    };
    let mask_bytes = if header_size == 40 && compression == 3 {
        12
    } else {
        0
    };
    let pixel_offset = 14 + header_size + mask_bytes + palette_entries * 4;
    let file_size = 14 + dib_bytes.len();

    let mut bmp = Vec::with_capacity(file_size);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&(file_size as u32).to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes()); // reserved
    bmp.extend_from_slice(&(pixel_offset as u32).to_le_bytes());
    bmp.extend_from_slice(dib_bytes);

    bmp_or_tiff_to_png(&bmp, ImageFormat::Bmp)
}

/// Decode a BMP or TIFF byte slice and re-encode it as PNG, returning `(png_bytes, (w, h))`.
pub fn bmp_or_tiff_to_png(bytes: &[u8], format: ImageFormat) -> Result<(Vec<u8>, (u32, u32)), String> {
    let img = image::load_from_memory_with_format(bytes, format)
        .map_err(|err| format!("Failed to decode clipboard image: {err}"))?;
    let dims = (img.width(), img.height());
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png)
        .map_err(|err| format!("Failed to encode clipboard PNG: {err}"))?;
    Ok((out.into_inner(), dims))
}

/// Inspect image dimensions without fully decoding pixels when possible.
pub fn inspect_image_dimensions(kind: ClipboardDataKind, bytes: &[u8]) -> Option<(u32, u32)> {
    match kind {
        ClipboardDataKind::Png => parse_png_dimensions(bytes),
        ClipboardDataKind::Jpeg => parse_jpeg_dimensions(bytes),
        ClipboardDataKind::Webp => parse_webp_dimensions(bytes),
        ClipboardDataKind::Svg | ClipboardDataKind::Html | ClipboardDataKind::Text => None,
    }
}

fn parse_png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || &bytes[0..8] != b"\x89PNG\r\n\x1a\n" || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((w, h))
}

fn parse_jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut i = 2;
    while i + 9 < bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = bytes[i + 1];
        i += 2;
        if marker == 0xD8 || marker == 0xD9 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            continue;
        }
        if i + 2 > bytes.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
        if matches!(
            marker,
            0xC0 | 0xC1 | 0xC2 | 0xC3 | 0xC5 | 0xC6 | 0xC7 | 0xC9 | 0xCA | 0xCB | 0xCD | 0xCE | 0xCF
        ) {
            if i + 7 <= bytes.len() {
                let h = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as u32;
                let w = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
                return Some((w, h));
            }
            return None;
        }
        if seg_len < 2 {
            break;
        }
        i += seg_len;
    }
    None
}

fn parse_webp_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 30 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return None;
    }
    match &bytes[12..16] {
        b"VP8X" => {
            let w = 1 + u32::from_le_bytes([bytes[24], bytes[25], bytes[26], 0]);
            let h = 1 + u32::from_le_bytes([bytes[27], bytes[28], bytes[29], 0]);
            Some((w, h))
        }
        b"VP8 " if bytes.len() >= 30 => {
            let w = (u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3FFF) as u32;
            let h = (u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3FFF) as u32;
            Some((w, h))
        }
        b"VP8L" if bytes.len() >= 25 => {
            let bits = u32::from_le_bytes(bytes[21..25].try_into().ok()?);
            let w = (bits & 0x3FFF) + 1;
            let h = ((bits >> 14) & 0x3FFF) + 1;
            Some((w, h))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgba};

    #[test]
    fn bmp_converts_to_png_and_preserves_dimensions() {
        let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
            ImageBuffer::from_fn(4, 3, |x, y| Rgba([(x * 50) as u8, (y * 70) as u8, 128, 255]));
        let mut bmp_buf = Cursor::new(Vec::new());
        img.write_to(&mut bmp_buf, ImageFormat::Bmp).unwrap();
        let bmp_bytes = bmp_buf.into_inner();

        let (png_bytes, dims) = bmp_or_tiff_to_png(&bmp_bytes, ImageFormat::Bmp).unwrap();
        assert_eq!(dims, (4, 3));
        assert_eq!(inspect_image_dimensions(ClipboardDataKind::Png, &png_bytes), Some((4, 3)));

        // Also test stripping the 14-byte BMP file header (simulating Windows CF_DIB).
        let (png_from_dib, dib_dims) = dib_to_png(&bmp_bytes[14..]).unwrap();
        assert_eq!(dib_dims, (4, 3));
        assert_eq!(inspect_image_dimensions(ClipboardDataKind::Png, &png_from_dib), Some((4, 3)));

        // Round-trip PNG -> CF_DIB -> PNG.
        let dib_bytes = png_to_dib(&png_bytes).unwrap();
        let (png_rt, rt_dims) = dib_to_png(&dib_bytes).unwrap();
        assert_eq!(rt_dims, (4, 3));
        assert_eq!(inspect_image_dimensions(ClipboardDataKind::Png, &png_rt), Some((4, 3)));
    }

    #[test]
    fn inspect_dimensions_handles_non_images_and_invalid_bytes() {
        assert_eq!(inspect_image_dimensions(ClipboardDataKind::Text, b"hello"), None);
        assert_eq!(inspect_image_dimensions(ClipboardDataKind::Html, b"<p>hi</p>"), None);
        assert_eq!(inspect_image_dimensions(ClipboardDataKind::Svg, b"<svg/>"), None);
        assert_eq!(inspect_image_dimensions(ClipboardDataKind::Png, b"not a png"), None);
    }
}
