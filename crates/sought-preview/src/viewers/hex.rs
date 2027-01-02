use crate::block_cache::{BlockCache, BLOCK_SIZE};
use crate::registry::{HexColumn, PreviewContext, PreviewEvent, PreviewInstance, PreviewModule};
use crate::stream::read_chunk_task;
use crate::styles::{control_button_style, divider_style, input_style, tab_button_style, to_color};
use crate::virtual_scrollbar::VirtualScrollbar;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::text::{self as adv_text, Text as AdvText};
use iced::advanced::widget::{self, Widget};
use iced::advanced::{Clipboard, Shell};
use iced::alignment::Vertical;
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::mouse;
use iced::widget::operation::{self, AbsoluteOffset};
use iced::widget::{
    button, column, container, mouse_area, row, scrollable, text, text_input, Id, Space,
};
use iced::{
    Background, Border, Element, Event, Font, Length, Padding, Point, Rectangle, Shadow, Size, Task,
};
use sought_config::{PreviewConfig, PreviewViewerState};
use sought_fs::format_size;
use sought_theme::AppPalette;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

const BYTES_PER_ROW: usize = 16;
const ROW_HEIGHT: f32 = 18.0;
const HEX_ROW_CHARS: usize = 78;
const HEX_PAD_X: f32 = 10.0;
const HEX_PAD_Y: f32 = 6.0;
const HEX_PARAGRAPH_CACHE_CAP: usize = 192;
/// Sliding window size for large seekable files (128 KiB = 8,192 rows, 4× faster reads than 512 KiB).
const HEX_WINDOW_BYTES: usize = 128 * 1024;
/// Maximum RAM retained for non-seekable / streaming-only files before trimming old rows.
const HEX_STREAM_MAX_RAM_BYTES: usize = 4 * 1024 * 1024;
const COPIED_TOAST_DURATION: Duration = Duration::from_millis(1500);
const UNFOCUS_ID: &str = "__sought_preview_unfocus__";

fn primary_modifier() -> Modifiers {
    if cfg!(target_os = "macos") {
        Modifiers::COMMAND
    } else {
        Modifiers::CTRL
    }
}

fn hex_cell_col(col: usize) -> usize {
    10 + col * 3 + usize::from(col >= 8)
}

fn ascii_cell_col(col: usize) -> usize {
    61 + col
}

fn hit_test_hex_col(local_x: f32, char_w: f32, row_len: usize) -> Option<usize> {
    if row_len == 0 || char_w <= 0.0 || local_x < 0.0 {
        return None;
    }
    let char_col = (local_x / char_w).floor() as usize;
    let hex_start = 10usize;
    let hex_end = 59usize;
    if char_col < hex_start || char_col >= hex_end {
        return None;
    }
    let col = if char_col < 34 {
        (char_col - 10) / 3
    } else {
        (char_col - 11) / 3
    };
    Some(col.min(row_len - 1))
}

fn hit_test_ascii_col(local_x: f32, char_w: f32, row_len: usize) -> Option<usize> {
    if row_len == 0 || char_w <= 0.0 || local_x < 0.0 {
        return None;
    }
    let char_col = (local_x / char_w).floor() as usize;
    let ascii_start = 61usize;
    let ascii_end = ascii_start + BYTES_PER_ROW;
    if char_col < ascii_start || char_col >= ascii_end {
        return None;
    }
    Some((char_col - ascii_start).min(row_len - 1))
}

fn hit_test_press(local_x: f32, char_w: f32, row_len: usize) -> Option<(usize, HexColumn)> {
    if let Some(col) = hit_test_hex_col(local_x, char_w, row_len) {
        return Some((col, HexColumn::Hex));
    }
    if let Some(col) = hit_test_ascii_col(local_x, char_w, row_len) {
        return Some((col, HexColumn::Ascii));
    }
    None
}

fn hit_test_drag_in_column(
    local_x: f32,
    char_w: f32,
    row_len: usize,
    column: HexColumn,
) -> Option<usize> {
    if row_len == 0 || char_w <= 0.0 {
        return None;
    }
    let char_col = (local_x / char_w).floor();
    match column {
        HexColumn::Hex => {
            if char_col < 10.0 {
                Some(0)
            } else if char_col >= 59.0 {
                Some(row_len - 1)
            } else {
                let c = char_col as usize;
                let col = if c < 34 { (c - 10) / 3 } else { (c - 11) / 3 };
                Some(col.min(row_len - 1))
            }
        }
        HexColumn::Ascii => {
            if char_col < 61.0 {
                Some(0)
            } else if char_col >= (61 + BYTES_PER_ROW) as f32 {
                Some(row_len - 1)
            } else {
                Some(((char_col as usize) - 61).min(row_len - 1))
            }
        }
    }
}

fn format_hex_bytes(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 3);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let _ = write!(out, "{b:02X}");
    }
    out
}

fn format_ascii_copy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .chars()
        .map(|c| {
            if c == '\n' || c == '\r' || c == '\t' || !c.is_control() {
                c
            } else {
                '.'
            }
        })
        .collect()
}

fn ascii_control_name(b: u8) -> Option<&'static str> {
    Some(match b {
        0x00 => "NUL",
        0x01 => "SOH",
        0x02 => "STX",
        0x03 => "ETX",
        0x04 => "EOT",
        0x05 => "ENQ",
        0x06 => "ACK",
        0x07 => "BEL",
        0x08 => "BS",
        0x09 => "TAB",
        0x0A => "LF",
        0x0B => "VT",
        0x0C => "FF",
        0x0D => "CR",
        0x0E => "SO",
        0x0F => "SI",
        0x10 => "DLE",
        0x11 => "DC1",
        0x12 => "DC2",
        0x13 => "DC3",
        0x14 => "DC4",
        0x15 => "NAK",
        0x16 => "SYN",
        0x17 => "ETB",
        0x18 => "CAN",
        0x19 => "EM",
        0x1A => "SUB",
        0x1B => "ESC",
        0x1C => "FS",
        0x1D => "GS",
        0x1E => "RS",
        0x1F => "US",
        0x7F => "DEL",
        _ => return None,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InspectedValues {
    pub(crate) int8: Option<String>,
    pub(crate) int16: Option<String>,
    pub(crate) int32: Option<String>,
    pub(crate) int64: Option<String>,
    pub(crate) int128: Option<String>,
    pub(crate) float32: Option<String>,
    pub(crate) float64: Option<String>,
    pub(crate) ch: Option<String>,
}

impl InspectedValues {
    pub(crate) fn inspect(bytes: &[u8], signed: bool, big_endian: bool) -> Self {
        let int8 = bytes.first().map(|&b| {
            if signed {
                (b as i8).to_string()
            } else {
                b.to_string()
            }
        });
        let int16 = bytes.get(..2).map(|s| {
            let arr: [u8; 2] = s.try_into().unwrap();
            match (signed, big_endian) {
                (true, false) => i16::from_le_bytes(arr).to_string(),
                (true, true) => i16::from_be_bytes(arr).to_string(),
                (false, false) => u16::from_le_bytes(arr).to_string(),
                (false, true) => u16::from_be_bytes(arr).to_string(),
            }
        });
        let int32 = bytes.get(..4).map(|s| {
            let arr: [u8; 4] = s.try_into().unwrap();
            match (signed, big_endian) {
                (true, false) => i32::from_le_bytes(arr).to_string(),
                (true, true) => i32::from_be_bytes(arr).to_string(),
                (false, false) => u32::from_le_bytes(arr).to_string(),
                (false, true) => u32::from_be_bytes(arr).to_string(),
            }
        });
        let int64 = bytes.get(..8).map(|s| {
            let arr: [u8; 8] = s.try_into().unwrap();
            match (signed, big_endian) {
                (true, false) => i64::from_le_bytes(arr).to_string(),
                (true, true) => i64::from_be_bytes(arr).to_string(),
                (false, false) => u64::from_le_bytes(arr).to_string(),
                (false, true) => u64::from_be_bytes(arr).to_string(),
            }
        });
        let int128 = bytes.get(..16).map(|s| {
            let arr: [u8; 16] = s.try_into().unwrap();
            match (signed, big_endian) {
                (true, false) => i128::from_le_bytes(arr).to_string(),
                (true, true) => i128::from_be_bytes(arr).to_string(),
                (false, false) => u128::from_le_bytes(arr).to_string(),
                (false, true) => u128::from_be_bytes(arr).to_string(),
            }
        });
        let float32 = bytes.get(..4).map(|s| {
            let arr: [u8; 4] = s.try_into().unwrap();
            let v = if big_endian {
                f32::from_be_bytes(arr)
            } else {
                f32::from_le_bytes(arr)
            };
            format_float(v as f64)
        });
        let float64 = bytes.get(..8).map(|s| {
            let arr: [u8; 8] = s.try_into().unwrap();
            let v = if big_endian {
                f64::from_be_bytes(arr)
            } else {
                f64::from_le_bytes(arr)
            };
            format_float(v)
        });
        let ch = bytes.first().map(|&b| {
            if let Some(name) = ascii_control_name(b) {
                return format!("{name} (0x{b:02X})");
            }
            let slice = &bytes[..bytes.len().min(4)];
            match std::str::from_utf8(slice) {
                Ok(s) => format_char_opt(s.chars().next(), b),
                Err(e) if e.valid_up_to() > 0 => {
                    let valid = &slice[..e.valid_up_to()];
                    format_char_opt(std::str::from_utf8(valid).ok().and_then(|s| s.chars().next()), b)
                }
                Err(_) => format!("invalid UTF-8 (0x{b:02X})"),
            }
        });

        Self {
            int8,
            int16,
            int32,
            int64,
            int128,
            float32,
            float64,
            ch,
        }
    }
}

fn format_float(v: f64) -> String {
    if v.is_nan() {
        "NaN".to_string()
    } else if v.is_infinite() {
        if v.is_sign_negative() {
            "-Inf".to_string()
        } else {
            "+Inf".to_string()
        }
    } else if v == 0.0 {
        if v.is_sign_negative() {
            "-0".to_string()
        } else {
            "0".to_string()
        }
    } else {
        let abs = v.abs();
        if !(1e-4..1e7).contains(&abs) {
            format!("{v:.4e}")
        } else {
            format!("{v:.6}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_string()
        }
    }
}

fn format_string_selection(bytes: &[u8]) -> String {
    const MAX_PREVIEW_CHARS: usize = 32;
    let decoded = String::from_utf8_lossy(bytes);
    let mut out = String::new();
    let mut truncated = false;
    for (count, ch) in decoded.chars().enumerate() {
        if count >= MAX_PREVIEW_CHARS {
            truncated = true;
            break;
        }
        match ch {
            '\0' => out.push_str("\\0"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                use std::fmt::Write;
                let _ = write!(out, "\\x{:02X}", c as u32);
            }
            c => out.push(c),
        }
    }
    if truncated {
        format!("\"{out}…\"")
    } else {
        format!("\"{out}\"")
    }
}

fn format_char_opt(ch: Option<char>, raw_first: u8) -> String {
    match ch {
        Some(c) if !c.is_control() => format!("'{c}' (U+{:04X})", c as u32),
        Some(c) => format!("U+{:04X}", c as u32),
        None => format!("0x{raw_first:02X}"),
    }
}

/// Built-in hexadecimal viewer accepting all MIME types (`*/*`) with virtualized 16-byte rows,
/// streaming chunk loading, and seekable offset jumping.
pub struct HexModule;

impl PreviewModule for HexModule {
    fn label(&self) -> &'static str {
        "Hex"
    }

    fn priority(&self) -> u8 {
        10
    }

    fn accepted_mimes(&self) -> &'static [&'static str] {
        &["*/*"]
    }

    fn prefers_binary(&self) -> bool {
        true
    }

    fn create(&self) -> Box<dyn PreviewInstance> {
        Box::new(HexInstance::default())
    }
}

struct HexInstance {
    base_offset: u64,
    bytes: Vec<u8>,
    block_cache: BlockCache,
    total_size: Option<u64>,
    eof: bool,
    seekable: bool,
    loading: bool,
    error: Option<String>,
    jump_input: String,
    jump_error: Option<String>,
    jump_focused: bool,
    scroll_y: f32,
    viewport_height: f32,
    content_height: f32,
    last_row_height: Cell<f32>,
    scroll_id: String,
    cursor: usize,
    anchor: Option<usize>,
    active_column: HexColumn,
    pending_cursor_offset: Option<usize>,
    pending_scroll_byte: Option<u64>,
    pending_virtual_ratio: Option<f32>,
    dragging: bool,
    modifiers: Modifiers,
    inspector_signed: bool,
    inspector_big_endian: bool,
    copied_feedback: Option<(String, Instant)>,
    pending_restore: Option<PreviewViewerState>,
}

impl Default for HexInstance {
    fn default() -> Self {
        Self {
            base_offset: 0,
            bytes: Vec::new(),
            block_cache: BlockCache::default(),
            total_size: None,
            eof: false,
            seekable: false,
            loading: false,
            error: None,
            jump_input: String::new(),
            jump_error: None,
            jump_focused: false,
            scroll_y: 0.0,
            viewport_height: 0.0,
            content_height: 0.0,
            last_row_height: Cell::new(ROW_HEIGHT),
            scroll_id: String::new(),
            cursor: 0,
            anchor: None,
            active_column: HexColumn::Hex,
            pending_cursor_offset: None,
            pending_scroll_byte: None,
            pending_virtual_ratio: None,
            dragging: false,
            modifiers: Modifiers::empty(),
            inspector_signed: true,
            inspector_big_endian: false,
            copied_feedback: None,
            pending_restore: None,
        }
    }
}

impl HexInstance {
    fn row_count(&self) -> usize {
        self.bytes.len().div_ceil(BYTES_PER_ROW)
    }

    fn selection_range(&self) -> Option<(usize, usize)> {
        if self.bytes.is_empty() {
            return None;
        }
        let anchor = self.anchor?;
        let max_idx = self.bytes.len() - 1;
        let a = anchor.min(max_idx);
        let c = self.cursor.min(max_idx);
        if a == c && !self.dragging {
            None
        } else {
            Some((a.min(c), a.max(c)))
        }
    }

    fn has_selection(&self) -> bool {
        self.selection_range().is_some()
    }

    fn selected_copy_string(&self) -> Option<String> {
        if self.bytes.is_empty() {
            return None;
        }
        let max_idx = self.bytes.len() - 1;
        let (start, end) = self
            .selection_range()
            .unwrap_or((self.cursor.min(max_idx), self.cursor.min(max_idx)));
        let slice = &self.bytes[start..=end];
        Some(match self.active_column {
            HexColumn::Hex => format_hex_bytes(slice),
            HexColumn::Ascii => format_ascii_copy(slice),
        })
    }

    fn effective_row_height(&self) -> f32 {
        let h = self.last_row_height.get();
        if h > 0.0 { h } else { ROW_HEIGHT }
    }

    /// True when the file is seekable and larger than a single sliding window, so Hex keeps
    /// O(1) RAM (`HEX_WINDOW_BYTES`) and drives a byte-exact `VirtualScrollbar`.
    fn is_windowed(&self) -> bool {
        self.seekable && self.total_size.is_some_and(|t| t > HEX_WINDOW_BYTES as u64)
    }

    /// Compute `(position, thumb_ratio)` in `0.0..=1.0` for the exact byte-mapped scrollbar.
    fn virtual_scrollbar_metrics(&self) -> (f32, f32) {
        let total = self.total_size.unwrap_or(self.bytes.len() as u64).max(1);
        let total_rows = total.div_ceil(BYTES_PER_ROW as u64).max(1);
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };
        let row_h = self.effective_row_height();
        let visible_rows = ((vp_h / row_h).ceil() as u64).max(1);
        let top_row = (self.base_offset / BYTES_PER_ROW as u64)
            + ((self.scroll_y / row_h).floor().max(0.0) as u64);
        let max_top = total_rows.saturating_sub(visible_rows);
        let pos = if max_top == 0 {
            0.0
        } else {
            (top_row as f64 / max_top as f64).clamp(0.0, 1.0) as f32
        };
        let thumb_ratio = (visible_rows as f64 / total_rows as f64).clamp(0.0, 1.0) as f32;
        (pos, thumb_ratio)
    }

    /// Seek the sliding window so `target_byte` sits comfortably inside the loaded `HEX_WINDOW_BYTES`.
    /// Hits the 64 KiB `BlockCache` in 0 ms when all needed blocks are already hot in RAM.
    fn seek_window(
        &mut self,
        ctx: &PreviewContext,
        target_byte: u64,
        lead_fraction_quarters: u64,
    ) -> Task<PreviewEvent> {
        let total = self.total_size.unwrap_or(u64::MAX);
        let clamped_target = target_byte.min(total.saturating_sub(1));
        let lead = (HEX_WINDOW_BYTES as u64 * lead_fraction_quarters) / 4;
        let mut window_base = clamped_target.saturating_sub(lead);
        if total < u64::MAX && window_base + HEX_WINDOW_BYTES as u64 > total {
            window_base = total.saturating_sub(HEX_WINDOW_BYTES as u64);
        }
        window_base = (window_base / BYTES_PER_ROW as u64) * BYTES_PER_ROW as u64;
        let desired_len = if total < u64::MAX {
            (total - window_base).min(HEX_WINDOW_BYTES as u64) as usize
        } else {
            HEX_WINDOW_BYTES
        };

        // Fast path: serve straight from the 64 KiB LRU BlockCache with zero disk I/O.
        if total < u64::MAX
            && desired_len > 0
            && self
                .block_cache
                .missing_blocks(window_base, window_base + desired_len as u64, total)
                .is_empty()
        {
            let mut buf = vec![0u8; desired_len];
            let got = self.block_cache.read_into(window_base, &mut buf);
            if got > 0 {
                buf.truncate(got);
                for b in BlockCache::block_index(window_base)
                    ..=BlockCache::block_index(window_base + got as u64 - 1)
                {
                    self.block_cache.touch(b);
                }
                self.base_offset = window_base;
                self.bytes = buf;
                self.eof = window_base + self.bytes.len() as u64 >= total;
                self.anchor = None;
                let row_h = self.effective_row_height();
                let vp_h = if self.viewport_height > 0.0 {
                    self.viewport_height
                } else {
                    600.0
                };
                let max_scroll = (self.row_count() as f32 * row_h + 12.0 - vp_h).max(0.0);
                let rel = clamped_target.saturating_sub(self.base_offset) as usize;
                let target_row = rel / BYTES_PER_ROW;
                self.scroll_y = (target_row as f32 * row_h).clamp(0.0, max_scroll);
                self.cursor = rel.min(self.bytes.len().saturating_sub(1));
                return operation::scroll_to(
                    Id::from(self.scroll_id.clone()),
                    AbsoluteOffset {
                        x: 0.0,
                        y: self.scroll_y,
                    },
                );
            }
        }

        self.loading = true;
        self.pending_scroll_byte = Some(clamped_target);
        // Align disk read to 64 KiB block boundaries so the returned chunks populate BlockCache cleanly.
        let aligned_base = (window_base / BLOCK_SIZE as u64) * BLOCK_SIZE as u64;
        read_chunk_task(ctx, aligned_base, HEX_WINDOW_BYTES)
    }

    fn cache_aligned_blocks(&mut self, offset: u64, bytes: &[u8]) {
        if !offset.is_multiple_of(BLOCK_SIZE as u64) {
            return;
        }
        let mut pos = 0usize;
        while pos < bytes.len() {
            let end = (pos + BLOCK_SIZE).min(bytes.len());
            let b_idx = BlockCache::block_index(offset + pos as u64);
            self.block_cache.insert(b_idx, bytes[pos..end].to_vec());
            pos = end;
        }
    }

    fn current_top_byte(&self) -> u64 {
        let row_h = self.effective_row_height();
        let top_row = (self.scroll_y / row_h).floor().max(0.0) as u64;
        self.base_offset + top_row * BYTES_PER_ROW as u64
    }

    fn maybe_autofill_viewport(&mut self, ctx: &PreviewContext) -> Task<PreviewEvent> {
        if self.loading || self.eof || self.is_windowed() {
            return Task::none();
        }
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };
        let row_h = self.effective_row_height();
        let estimated_h = self.row_count() as f32 * row_h + 12.0;
        let content_h = self.content_height.max(estimated_h);
        if self.scroll_y + vp_h >= content_h * 0.85 || estimated_h < vp_h * 1.5 {
            self.loading = true;
            let next_offset = self.base_offset + self.bytes.len() as u64;
            let chunk_bytes = (ctx.config.clamped_chunk_size_kb() as usize) * 1024;
            return read_chunk_task(ctx, next_offset, chunk_bytes);
        }
        Task::none()
    }

    fn move_cursor(&mut self, ctx: &PreviewContext, target: usize, extend: bool) -> Task<PreviewEvent> {
        if self.bytes.is_empty() {
            return Task::none();
        }
        let clamped = target.min(self.bytes.len() - 1);
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
        } else {
            self.anchor = None;
        }
        self.cursor = clamped;
        self.ensure_cursor_visible(ctx)
    }

    fn ensure_cursor_visible(&mut self, ctx: &PreviewContext) -> Task<PreviewEvent> {
        if self.bytes.is_empty() {
            return Task::none();
        }
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };
        let row_idx = self.cursor / BYTES_PER_ROW;
        let row_h = self.effective_row_height();
        let top_pad = 6.0;
        let row_top = top_pad + row_idx as f32 * row_h;
        let row_bottom = row_top + row_h;
        let mut new_y = self.scroll_y;
        if row_top < new_y {
            new_y = (row_top - top_pad).max(0.0);
        } else if row_bottom > new_y + vp_h {
            new_y = (row_bottom - vp_h + top_pad).max(0.0);
        }
        let max_scroll = (self.row_count() as f32 * row_h + 12.0 - vp_h).max(0.0);
        new_y = new_y.clamp(0.0, max_scroll);
        self.scroll_y = new_y;
        let scroll_task = operation::scroll_to(
            Id::from(self.scroll_id.clone()),
            AbsoluteOffset { x: 0.0, y: new_y },
        );
        if self.is_windowed() {
            if !self.loading {
                let near_bottom = row_idx + 24 >= self.row_count();
                let near_top = row_idx < 24;
                if near_bottom && !self.eof {
                    let top_byte = self.current_top_byte();
                    return Task::batch([scroll_task, self.seek_window(ctx, top_byte, 1)]);
                }
                if near_top && self.base_offset > 0 {
                    let top_byte = self.current_top_byte();
                    return Task::batch([scroll_task, self.seek_window(ctx, top_byte, 3)]);
                }
            }
            return scroll_task;
        }
        let near_bottom = row_idx + 24 >= self.row_count();
        if near_bottom && !self.loading && !self.eof {
            self.loading = true;
            let next_offset = self.base_offset + self.bytes.len() as u64;
            let chunk_bytes = (ctx.config.clamped_chunk_size_kb() as usize) * 1024;
            return Task::batch([scroll_task, read_chunk_task(ctx, next_offset, chunk_bytes)]);
        }
        scroll_task
    }

    fn inspector_view(&self, palette: AppPalette, font: Font, font_size: f32) -> Element<'_, PreviewEvent> {
        let label_size = (font_size - 1.0).max(10.0);
        let values = if self.bytes.is_empty() {
            InspectedValues::inspect(&[], self.inspector_signed, self.inspector_big_endian)
        } else {
            let idx = self.cursor.min(self.bytes.len() - 1);
            InspectedValues::inspect(&self.bytes[idx..], self.inspector_signed, self.inspector_big_endian)
        };
        let abs_offset = self.base_offset + self.cursor.min(self.bytes.len().saturating_sub(1)) as u64;
        let offset_label = if self.bytes.is_empty() {
            "Offset: —".to_string()
        } else {
            format!("Offset: 0x{abs_offset:08X} ({abs_offset})")
        };

        let signed_btn = button(text("Signed").size(11))
            .padding(Padding::from([1, 6]))
            .style(tab_button_style(palette, self.inspector_signed))
            .on_press(PreviewEvent::HexSetSigned(true));
        let unsigned_btn = button(text("Unsigned").size(11))
            .padding(Padding::from([1, 6]))
            .style(tab_button_style(palette, !self.inspector_signed))
            .on_press(PreviewEvent::HexSetSigned(false));
        let le_btn = button(text("LE").size(11))
            .padding(Padding::from([1, 6]))
            .style(tab_button_style(palette, !self.inspector_big_endian))
            .on_press(PreviewEvent::HexSetBigEndian(false));
        let be_btn = button(text("BE").size(11))
            .padding(Padding::from([1, 6]))
            .style(tab_button_style(palette, self.inspector_big_endian))
            .on_press(PreviewEvent::HexSetBigEndian(true));

        let mut header = row![
            text("Data Inspector")
                .size(12)
                .color(to_color(palette.window_fg)),
            Space::new().width(10),
            text(offset_label)
                .size(11)
                .font(font)
                .color(to_color(palette.muted_fg)),
        ]
        .spacing(4)
        .align_y(Vertical::Center);

        if let Some((feedback, _)) = &self.copied_feedback {
            let toast = container(
                text(feedback.as_str())
                    .size(11)
                    .color(to_color(palette.accent)),
            )
            .padding(Padding::from([1, 7]))
            .style(move |_| container::Style {
                background: Some(Background::Color(
                    to_color(palette.accent).scale_alpha(0.16),
                )),
                border: Border {
                    color: to_color(palette.accent).scale_alpha(0.55),
                    width: 1.0,
                    radius: 10.0.into(),
                },
                ..Default::default()
            });
            header = header.push(Space::new().width(8)).push(toast);
        }

        header = header
            .push(Space::new().width(Length::Fill))
            .push(signed_btn)
            .push(unsigned_btn)
            .push(Space::new().width(8))
            .push(le_btn)
            .push(be_btn);

        let cell = |label: &'static str, val: Option<String>| {
            let value_el: Element<'_, PreviewEvent> = match val {
                Some(v) => {
                    let copy_val = v.clone();
                    button(
                        text(v)
                            .font(font)
                            .size(label_size)
                            .color(to_color(palette.view_fg))
                            .wrapping(text::Wrapping::None),
                    )
                    .padding(Padding::from([1, 4]))
                    .style(move |_, status| button::Style {
                        background: if matches!(
                            status,
                            button::Status::Hovered | button::Status::Pressed
                        ) {
                            Some(Background::Color(
                                to_color(palette.accent).scale_alpha(0.14),
                            ))
                        } else {
                            None
                        },
                        text_color: to_color(palette.view_fg),
                        border: Border {
                            color: if matches!(
                                status,
                                button::Status::Hovered | button::Status::Pressed
                            ) {
                                to_color(palette.accent).scale_alpha(0.45)
                            } else {
                                iced::Color::TRANSPARENT
                            },
                            width: 1.0,
                            radius: 3.0.into(),
                        },
                        ..Default::default()
                    })
                    .on_press(PreviewEvent::HexCopyInspectorValue {
                        label,
                        value: copy_val,
                    })
                    .into()
                }
                None => container(
                    text("—")
                        .font(font)
                        .size(label_size)
                        .color(to_color(palette.muted_fg))
                        .wrapping(text::Wrapping::None),
                )
                .padding(Padding::from([1, 4]))
                .into(),
            };
            row![
                container(
                    text(label)
                        .size(label_size)
                        .color(to_color(palette.muted_fg)),
                )
                .width(Length::Fixed(58.0)),
                value_el,
            ]
            .spacing(6)
            .align_y(Vertical::Center)
            .width(Length::FillPortion(1))
        };

        let (char_label, char_value) = if let Some((start, end)) = self.selection_range() {
            ("string", Some(format_string_selection(&self.bytes[start..=end])))
        } else {
            ("char", values.ch)
        };

        let grid = column![
            row![
                cell(if self.inspector_signed { "int8" } else { "uint8" }, values.int8),
                cell(if self.inspector_signed { "int128" } else { "uint128" }, values.int128),
            ]
            .spacing(16),
            row![
                cell(if self.inspector_signed { "int16" } else { "uint16" }, values.int16),
                cell("float32", values.float32),
            ]
            .spacing(16),
            row![
                cell(if self.inspector_signed { "int32" } else { "uint32" }, values.int32),
                cell("float64", values.float64),
            ]
            .spacing(16),
            row![
                cell(if self.inspector_signed { "int64" } else { "uint64" }, values.int64),
                cell(char_label, char_value),
            ]
            .spacing(16),
        ]
        .spacing(2);

        container(column![header, grid].spacing(4))
            .padding(Padding::from([6, 10]))
            .width(Length::Fill)
            .into()
    }

    fn parse_offset(input: &str) -> Option<u64> {
        let trimmed = input.trim();
        if let Some(hex) = trimmed
            .strip_prefix("0x")
            .or_else(|| trimmed.strip_prefix("0X"))
        {
            u64::from_str_radix(hex, 16).ok()
        } else {
            trimmed.parse::<u64>().ok()
        }
    }
}

fn format_hex_row_slice(offset: u64, slice: &[u8]) -> String {
    let mut out = String::with_capacity(80);
    use std::fmt::Write;
    let _ = write!(out, "{offset:08X}  ");
    for i in 0..BYTES_PER_ROW {
        if i == 8 {
            out.push(' ');
        }
        if let Some(&b) = slice.get(i) {
            let _ = write!(out, "{b:02X} ");
        } else {
            out.push_str("   ");
        }
    }
    out.push_str(" |");
    for &b in slice {
        if b.is_ascii_graphic() || b == b' ' {
            out.push(b as char);
        } else {
            out.push('.');
        }
    }
    for _ in slice.len()..BYTES_PER_ROW {
        out.push(' ');
    }
    out.push('|');
    out
}

fn hash_hex_row(offset: u64, slice: &[u8]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    offset.hash(&mut h);
    slice.hash(&mut h);
    h.finish()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct HexRowCacheKey {
    abs_offset: u64,
    bytes_hash: u64,
    font_size_bits: u32,
    row_height_bits: u32,
    font: Font,
}

struct CachedHexRow {
    paragraph: adv_text::paragraph::Plain<<iced::Renderer as adv_text::Renderer>::Paragraph>,
    last_used: u64,
}

#[derive(Default)]
struct HexRowCache {
    entries: HashMap<HexRowCacheKey, CachedHexRow>,
    clock: u64,
    char_w: f32,
    measured_font: Option<(Font, u32)>,
}

impl HexRowCache {
    fn get_or_shape(
        &mut self,
        abs_offset: u64,
        slice: &[u8],
        font: Font,
        font_size: f32,
        row_height: f32,
    ) -> &adv_text::paragraph::Plain<<iced::Renderer as adv_text::Renderer>::Paragraph> {
        let key = HexRowCacheKey {
            abs_offset,
            bytes_hash: hash_hex_row(abs_offset, slice),
            font_size_bits: font_size.to_bits(),
            row_height_bits: row_height.to_bits(),
            font,
        };
        self.clock = self.clock.wrapping_add(1);
        let tick = self.clock;
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_used = tick;
            return &self.entries[&key].paragraph;
        }
        let text = format_hex_row_slice(abs_offset, slice);
        let mut paragraph = adv_text::paragraph::Plain::default();
        paragraph.update(AdvText {
            content: text.as_str(),
            bounds: Size::new(f32::INFINITY, row_height),
            size: font_size.into(),
            line_height: adv_text::LineHeight::Absolute(row_height.into()),
            font,
            align_x: adv_text::Alignment::Default,
            align_y: Vertical::Top,
            shaping: adv_text::Shaping::Basic,
            wrapping: adv_text::Wrapping::None,
        });
        let w = paragraph.min_bounds().width;
        if w > 0.0 {
            self.char_w = w / HEX_ROW_CHARS as f32;
            self.measured_font = Some((font, font_size.to_bits()));
        }
        if self.entries.len() >= HEX_PARAGRAPH_CACHE_CAP
            && let Some((&evict_key, _)) = self.entries.iter().min_by_key(|(_, e)| e.last_used)
        {
            self.entries.remove(&evict_key);
        }
        self.entries.insert(
            key,
            CachedHexRow {
                paragraph,
                last_used: tick,
            },
        );
        &self.entries[&key].paragraph
    }

    fn char_width(&self, font: Font, font_size: f32) -> f32 {
        if self.measured_font == Some((font, font_size.to_bits())) && self.char_w > 0.0 {
            self.char_w
        } else {
            font_size * 0.6
        }
    }
}

/// Single-widget virtualized Hex viewport owning a keyed 192-slot `Paragraph` LRU cache.
/// Scrolling by 1 row shapes only 1 new row instead of re-shaping all visible rows.
struct VirtualHexViewport<'a> {
    bytes: &'a [u8],
    base_offset: u64,
    font: Font,
    font_size: f32,
    row_height: f32,
    palette: AppPalette,
    cursor_byte: usize,
    sel_range: Option<(usize, usize)>,
    active_column: HexColumn,
    dragging: bool,
    modifiers: Modifiers,
}

#[derive(Default)]
struct VirtualHexViewportState {
    cache: RefCell<HexRowCache>,
}

impl VirtualHexViewport<'_> {
    fn row_count(&self) -> usize {
        self.bytes.len().div_ceil(BYTES_PER_ROW)
    }

    fn row_for_y(&self, bounds_y: f32, pos_y: f32) -> Option<usize> {
        let total = self.row_count();
        if total == 0 {
            return None;
        }
        let local_y = pos_y - bounds_y - HEX_PAD_Y;
        if local_y < 0.0 {
            return None;
        }
        let idx = (local_y / self.row_height).floor() as usize;
        (idx < total).then_some(idx)
    }
}

impl Widget<PreviewEvent, iced::Theme, iced::Renderer> for VirtualHexViewport<'_> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<VirtualHexViewportState>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(VirtualHexViewportState::default())
    }

    fn size(&self) -> Size<Length> {
        let h = (self.row_count() as f32 * self.row_height + HEX_PAD_Y * 2.0).max(self.row_height);
        Size::new(Length::Fill, Length::Fixed(h))
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let state = tree.state.downcast_ref::<VirtualHexViewportState>();
        let char_w = state.cache.borrow().char_width(self.font, self.font_size);
        let min_w = HEX_ROW_CHARS as f32 * char_w + HEX_PAD_X * 2.0;
        let h = (self.row_count() as f32 * self.row_height + HEX_PAD_Y * 2.0).max(self.row_height);
        layout::Node::new(Size::new(limits.max().width.max(min_w), h))
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, PreviewEvent>,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let state = tree.state.downcast_ref::<VirtualHexViewportState>();
        let char_w = state.cache.borrow().char_width(self.font, self.font_size);

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position_over(bounds)
                    && let Some(row_idx) = self.row_for_y(bounds.y, pos.y)
                {
                    let row_start = row_idx * BYTES_PER_ROW;
                    let row_len = (self.bytes.len() - row_start).min(BYTES_PER_ROW);
                    if let Some((col, column)) =
                        hit_test_press(pos.x - bounds.x - HEX_PAD_X, char_w, row_len)
                    {
                        shell.publish(PreviewEvent::HexCursorPress {
                            byte_idx: row_start + col,
                            column,
                            extend: self.modifiers.shift(),
                        });
                        shell.capture_event();
                    }
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) if self.dragging => {
                let total = self.row_count();
                if total > 0 {
                    let local_y = (position.y - bounds.y - HEX_PAD_Y).max(0.0);
                    let row_idx = ((local_y / self.row_height).floor() as usize).min(total - 1);
                    let row_start = row_idx * BYTES_PER_ROW;
                    let row_len = (self.bytes.len() - row_start).min(BYTES_PER_ROW);
                    if let Some(col) = hit_test_drag_in_column(
                        position.x - bounds.x - HEX_PAD_X,
                        char_w,
                        row_len,
                        self.active_column,
                    ) {
                        shell.publish(PreviewEvent::HexCursorDrag {
                            byte_idx: row_start + col,
                        });
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if self.dragging => {
                shell.publish(PreviewEvent::CursorDragEnd);
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let bounds = layout.bounds();
        if let Some(pos) = cursor.position_over(bounds)
            && let Some(row_idx) = self.row_for_y(bounds.y, pos.y)
        {
            let state = tree.state.downcast_ref::<VirtualHexViewportState>();
            let char_w = state.cache.borrow().char_width(self.font, self.font_size);
            let row_start = row_idx * BYTES_PER_ROW;
            let row_len = (self.bytes.len() - row_start).min(BYTES_PER_ROW);
            if hit_test_press(pos.x - bounds.x - HEX_PAD_X, char_w, row_len).is_some() {
                return mouse::Interaction::Pointer;
            }
        }
        mouse::Interaction::default()
    }

    fn draw(
        &self,
        tree: &widget::Tree,
        renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let total = self.row_count();
        if total == 0 || !bounds.intersects(viewport) {
            return;
        }
        let vis_top = (viewport.y - bounds.y - HEX_PAD_Y).max(0.0);
        let vis_bot = (viewport.y + viewport.height - bounds.y - HEX_PAD_Y).max(0.0);
        let first = (vis_top / self.row_height).floor() as usize;
        let last = ((vis_bot / self.row_height).ceil() as usize + 1).min(total);
        if first >= last {
            return;
        }

        let state = tree.state.downcast_ref::<VirtualHexViewportState>();
        let mut cache = state.cache.borrow_mut();
        use iced::advanced::Renderer as _;

        let hex_alpha = if self.active_column == HexColumn::Hex {
            0.50
        } else {
            0.28
        };
        let ascii_alpha = if self.active_column == HexColumn::Ascii {
            0.50
        } else {
            0.28
        };
        let hex_sel_bg =
            Background::Color(to_color(self.palette.selection_bg).scale_alpha(hex_alpha));
        let ascii_sel_bg =
            Background::Color(to_color(self.palette.selection_bg).scale_alpha(ascii_alpha));
        let hex_active = self.active_column == HexColumn::Hex;

        for idx in first..last {
            let row_start = idx * BYTES_PER_ROW;
            let row_end = (row_start + BYTES_PER_ROW).min(self.bytes.len());
            let row_len = row_end - row_start;
            let abs_offset = self.base_offset + row_start as u64;
            let slice = &self.bytes[row_start..row_end];
            let row_y = bounds.y + HEX_PAD_Y + idx as f32 * self.row_height;
            let row_x = bounds.x + HEX_PAD_X;
            let row_bounds =
                Rectangle::new(Point::new(row_x, row_y), Size::new(bounds.width, self.row_height));

            // Ensure paragraph is cached before reading char_w (first row measures exact char_w).
            let _ = cache.get_or_shape(abs_offset, slice, self.font, self.font_size, self.row_height);
            let char_w = cache.char_width(self.font, self.font_size);

            let has_cursor = self.cursor_byte >= row_start && self.cursor_byte < row_end;
            if has_cursor {
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(
                            Point::new(bounds.x, row_y),
                            Size::new(bounds.width, self.row_height),
                        ),
                        border: Border::default(),
                        shadow: Shadow::default(),
                        snap: true,
                    },
                    Background::Color(to_color(self.palette.accent).scale_alpha(0.06)),
                );
            }

            if let Some((sel_start, sel_end)) = self.sel_range
                && row_end > sel_start
                && row_start <= sel_end
            {
                for col in 0..row_len {
                    let byte_idx = row_start + col;
                    if byte_idx >= sel_start && byte_idx <= sel_end {
                        let hx = row_x + hex_cell_col(col) as f32 * char_w;
                        let width = if col + 1 < row_len && byte_idx < sel_end && col != 7 {
                            char_w * 3.0
                        } else {
                            char_w * 2.0
                        };
                        renderer.fill_quad(
                            Quad {
                                bounds: Rectangle::new(
                                    Point::new(hx, row_y),
                                    Size::new(width, self.row_height),
                                ),
                                border: Border::default(),
                                shadow: Shadow::default(),
                                snap: true,
                            },
                            hex_sel_bg,
                        );
                        let ax = row_x + ascii_cell_col(col) as f32 * char_w;
                        renderer.fill_quad(
                            Quad {
                                bounds: Rectangle::new(
                                    Point::new(ax, row_y),
                                    Size::new(char_w, self.row_height),
                                ),
                                border: Border::default(),
                                shadow: Shadow::default(),
                                snap: true,
                            },
                            ascii_sel_bg,
                        );
                    }
                }
            }

            if has_cursor {
                let col = self.cursor_byte - row_start;
                let hx = row_x + hex_cell_col(col) as f32 * char_w;
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(
                            Point::new(hx - 1.0, row_y),
                            Size::new(char_w * 2.0 + 2.0, self.row_height),
                        ),
                        border: Border {
                            color: if hex_active {
                                to_color(self.palette.accent)
                            } else {
                                to_color(self.palette.accent).scale_alpha(0.65)
                            },
                            width: if hex_active { 1.5 } else { 1.0 },
                            radius: 2.0.into(),
                        },
                        shadow: Shadow::default(),
                        snap: true,
                    },
                    Background::Color(
                        to_color(self.palette.accent).scale_alpha(if hex_active { 0.28 } else { 0.14 }),
                    ),
                );
                let ax = row_x + ascii_cell_col(col) as f32 * char_w;
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(
                            Point::new(ax, row_y),
                            Size::new(char_w, self.row_height),
                        ),
                        border: Border {
                            color: if !hex_active {
                                to_color(self.palette.accent)
                            } else {
                                to_color(self.palette.accent).scale_alpha(0.65)
                            },
                            width: if !hex_active { 1.5 } else { 1.0 },
                            radius: if !hex_active { 2.0.into() } else { 1.0.into() },
                        },
                        shadow: Shadow::default(),
                        snap: true,
                    },
                    Background::Color(
                        to_color(self.palette.accent).scale_alpha(if !hex_active { 0.28 } else { 0.14 }),
                    ),
                );
            }

            let para = cache.get_or_shape(abs_offset, slice, self.font, self.font_size, self.row_height);
            adv_text::Renderer::fill_paragraph(
                renderer,
                para.raw(),
                row_bounds.position(),
                to_color(self.palette.view_fg),
                *viewport,
            );
        }
    }
}

impl<'a> From<VirtualHexViewport<'a>> for Element<'a, PreviewEvent> {
    fn from(widget: VirtualHexViewport<'a>) -> Self {
        Element::new(widget)
    }
}

impl PreviewInstance for HexInstance {
    fn start(&mut self, ctx: &PreviewContext) -> Task<PreviewEvent> {
        self.scroll_id = ctx.scroll_id.clone();
        self.base_offset = 0;
        self.bytes.clear();
        self.block_cache.clear();
        self.eof = false;
        self.loading = true;
        self.error = None;
        self.jump_error = None;
        self.jump_focused = false;
        self.content_height = 0.0;
        self.cursor = 0;
        self.anchor = None;
        self.active_column = HexColumn::Hex;
        self.pending_cursor_offset = None;
        self.pending_scroll_byte = None;
        self.pending_virtual_ratio = None;
        self.dragging = false;
        self.copied_feedback = None;
        self.pending_restore = None;
        self.inspector_signed = ctx.config.hex_inspector_signed;
        self.inspector_big_endian = ctx.config.hex_inspector_big_endian;
        let chunk_bytes = (ctx.config.clamped_chunk_size_kb() as usize * 1024).min(HEX_WINDOW_BYTES);
        read_chunk_task(ctx, 0, chunk_bytes)
    }

    fn save_state(&self) -> Option<PreviewViewerState> {
        if self.bytes.is_empty() && self.base_offset == 0 {
            return None;
        }
        Some(PreviewViewerState {
            scroll_y_px: self.scroll_y.round() as i32,
            byte_offset: (self.base_offset > 0).then_some(self.base_offset),
            hex_cursor: Some(self.cursor),
            hex_anchor: self.anchor,
            hex_ascii_column: Some(self.active_column == HexColumn::Ascii),
            ..Default::default()
        })
    }

    fn restore_state(
        &mut self,
        _ctx: &PreviewContext,
        state: PreviewViewerState,
    ) -> Task<PreviewEvent> {
        self.pending_restore = Some(state);
        Task::none()
    }

    fn apply_config(&mut self, config: &PreviewConfig) {
        self.inspector_signed = config.hex_inspector_signed;
        self.inspector_big_endian = config.hex_inspector_big_endian;
    }

    fn export_config(&self, config: &mut PreviewConfig) -> bool {
        let mut changed = false;
        if config.hex_inspector_signed != self.inspector_signed {
            config.hex_inspector_signed = self.inspector_signed;
            changed = true;
        }
        if config.hex_inspector_big_endian != self.inspector_big_endian {
            config.hex_inspector_big_endian = self.inspector_big_endian;
            changed = true;
        }
        changed
    }

    fn set_modifiers(&mut self, modifiers: Modifiers) {
        self.modifiers = modifiers;
    }

    fn has_selection(&self) -> bool {
        HexInstance::has_selection(self)
    }

    fn clear_selection(&mut self) {
        self.anchor = None;
        self.dragging = false;
    }

    fn input_focused(&self) -> bool {
        self.jump_focused
    }

    fn has_transient_feedback(&self) -> bool {
        self.copied_feedback.is_some()
    }

    fn tick_transient_feedback(&mut self, now: Instant) {
        if let Some((_, expires_at)) = &self.copied_feedback
            && now >= *expires_at
        {
            self.copied_feedback = None;
        }
    }

    fn update(&mut self, ctx: &PreviewContext, event: PreviewEvent) -> Task<PreviewEvent> {
        match event {
            PreviewEvent::ChunkLoaded {
                generation,
                offset,
                bytes,
                total_size,
                eof,
                seekable,
            } if generation == ctx.generation => {
                self.loading = false;
                self.total_size = total_size;
                self.eof = eof;
                self.seekable = seekable;
                let mut tasks = Vec::new();
                if self.is_windowed() {
                    // Populate the 64 KiB LRU BlockCache and replace the active window.
                    self.cache_aligned_blocks(offset, &bytes);
                    self.base_offset = offset;
                    self.bytes = bytes;
                    self.anchor = None;
                    let row_h = self.effective_row_height();
                    let vp_h = if self.viewport_height > 0.0 {
                        self.viewport_height
                    } else {
                        600.0
                    };
                    let max_scroll =
                        (self.row_count() as f32 * row_h + 12.0 - vp_h).max(0.0);
                    if let Some(target_byte) = self.pending_scroll_byte.take() {
                        let rel = target_byte.saturating_sub(self.base_offset) as usize;
                        let target_row = rel / BYTES_PER_ROW;
                        self.scroll_y = (target_row as f32 * row_h).clamp(0.0, max_scroll);
                        if let Some(cur) = self.pending_cursor_offset.take() {
                            self.cursor = cur.min(self.bytes.len().saturating_sub(1));
                        } else {
                            self.cursor = rel.min(self.bytes.len().saturating_sub(1));
                        }
                        tasks.push(operation::scroll_to(
                            Id::from(self.scroll_id.clone()),
                            AbsoluteOffset {
                                x: 0.0,
                                y: self.scroll_y,
                            },
                        ));
                    } else {
                        self.scroll_y = 0.0;
                        let target = self.pending_cursor_offset.take().unwrap_or(0);
                        self.cursor = target.min(self.bytes.len().saturating_sub(1));
                    }
                    if let Some(ratio) = self.pending_virtual_ratio.take() {
                        tasks.push(Task::done(PreviewEvent::VirtualScrollTo(ratio)));
                    }
                    return if tasks.is_empty() {
                        Task::none()
                    } else {
                        Task::batch(tasks)
                    };
                }
                if offset == self.base_offset + self.bytes.len() as u64 {
                    self.bytes.extend_from_slice(&bytes);
                    // Non-seekable stream RAM cap: trim oldest full rows if exceeding 4 MiB.
                    if !self.seekable && self.bytes.len() > HEX_STREAM_MAX_RAM_BYTES {
                        let trim = ((self.bytes.len() / 2) / BYTES_PER_ROW) * BYTES_PER_ROW;
                        if trim > 0 && trim < self.bytes.len() {
                            self.bytes.drain(..trim);
                            self.base_offset += trim as u64;
                            self.cursor = self.cursor.saturating_sub(trim);
                            self.anchor = self.anchor.map(|a| a.saturating_sub(trim));
                            let trim_px = (trim / BYTES_PER_ROW) as f32 * self.effective_row_height();
                            self.scroll_y = (self.scroll_y - trim_px).max(0.0);
                            tasks.push(operation::scroll_to(
                                Id::from(self.scroll_id.clone()),
                                AbsoluteOffset {
                                    x: 0.0,
                                    y: self.scroll_y,
                                },
                            ));
                        }
                    }
                } else {
                    // Fresh window from a jump
                    self.base_offset = offset;
                    self.bytes = bytes;
                    self.scroll_y = 0.0;
                    self.anchor = None;
                    let target = self.pending_cursor_offset.take().unwrap_or(0);
                    self.cursor = target.min(self.bytes.len().saturating_sub(1));
                }
                if let Some(st) = self.pending_restore.take() {
                    let max_idx = self.bytes.len().saturating_sub(1);
                    if let Some(c) = st.hex_cursor {
                        self.cursor = c.min(max_idx);
                    }
                    self.anchor = st.hex_anchor.map(|a| a.min(max_idx));
                    if let Some(ascii) = st.hex_ascii_column {
                        self.active_column = if ascii {
                            HexColumn::Ascii
                        } else {
                            HexColumn::Hex
                        };
                    }
                    self.scroll_y = st.scroll_y_px.max(0) as f32;
                    tasks.push(crate::stream::deferred_scroll_to(
                        &self.scroll_id,
                        generation,
                        0.0,
                        self.scroll_y,
                    ));
                }
                let fill = self.maybe_autofill_viewport(ctx);
                if tasks.is_empty() {
                    fill
                } else {
                    tasks.push(fill);
                    Task::batch(tasks)
                }
            }
            PreviewEvent::LoadError {
                generation,
                message,
            } if generation == ctx.generation => {
                self.loading = false;
                if message != "Cancelled" {
                    self.error = Some(message);
                }
                Task::none()
            }
            PreviewEvent::LoadMore => {
                if self.loading || self.eof {
                    return Task::none();
                }
                self.loading = true;
                let next_offset = self.base_offset + self.bytes.len() as u64;
                let chunk_bytes = (ctx.config.clamped_chunk_size_kb() as usize) * 1024;
                read_chunk_task(ctx, next_offset, chunk_bytes)
            }
            PreviewEvent::Scrolled(vp) => {
                self.scroll_y = vp.absolute_offset().y;
                self.viewport_height = vp.bounds().height;
                self.content_height = vp.content_bounds().height;
                if self.is_windowed() {
                    if !self.loading && self.content_height > 0.0 {
                        let near_bottom =
                            self.scroll_y + self.viewport_height >= self.content_height * 0.85;
                        let near_top = self.scroll_y <= self.content_height * 0.15;
                        if near_bottom && !self.eof {
                            let top_byte = self.current_top_byte();
                            return self.seek_window(ctx, top_byte, 1);
                        }
                        if near_top && self.base_offset > 0 {
                            let top_byte = self.current_top_byte();
                            return self.seek_window(ctx, top_byte, 3);
                        }
                    }
                    return Task::none();
                }
                let near_bottom = self.content_height > 0.0
                    && self.scroll_y + self.viewport_height >= self.content_height * 0.85;
                if near_bottom && !self.loading && !self.eof {
                    self.loading = true;
                    let next_offset = self.base_offset + self.bytes.len() as u64;
                    let chunk_bytes = (ctx.config.clamped_chunk_size_kb() as usize) * 1024;
                    return read_chunk_task(ctx, next_offset, chunk_bytes);
                }
                Task::none()
            }
            PreviewEvent::VirtualScrollTo(ratio) => {
                if !self.is_windowed() {
                    return Task::none();
                }
                let total = self.total_size.unwrap_or(0);
                if total == 0 {
                    return Task::none();
                }
                let row_h = self.effective_row_height();
                let vp_h = if self.viewport_height > 0.0 {
                    self.viewport_height
                } else {
                    600.0
                };
                let total_rows = total.div_ceil(BYTES_PER_ROW as u64);
                let visible_rows = ((vp_h / row_h).ceil() as u64).max(1);
                let max_top_row = total_rows.saturating_sub(visible_rows);
                let target_row = (ratio.clamp(0.0, 1.0) as f64 * max_top_row as f64).round() as u64;
                let target_byte = target_row * BYTES_PER_ROW as u64;
                let win_end = self.base_offset + self.bytes.len() as u64;
                let vis_bytes = visible_rows * BYTES_PER_ROW as u64;
                if target_byte >= self.base_offset
                    && (target_byte + vis_bytes <= win_end || self.eof)
                {
                    // Already inside the current window: scroll instantaneously without I/O.
                    let local_row = (target_byte - self.base_offset) / BYTES_PER_ROW as u64;
                    let max_scroll = (self.row_count() as f32 * row_h + 12.0 - vp_h).max(0.0);
                    self.scroll_y = (local_row as f32 * row_h).clamp(0.0, max_scroll);
                    return operation::scroll_to(
                        Id::from(self.scroll_id.clone()),
                        AbsoluteOffset {
                            x: 0.0,
                            y: self.scroll_y,
                        },
                    );
                }
                if self.loading {
                    self.pending_virtual_ratio = Some(ratio);
                    return Task::none();
                }
                self.seek_window(ctx, target_byte, 1)
            }
            PreviewEvent::HexCursorPress {
                byte_idx,
                column,
                extend,
            } => {
                let unfocus_task = if self.jump_focused {
                    self.jump_focused = false;
                    operation::focus(Id::new(UNFOCUS_ID))
                } else {
                    Task::none()
                };
                if self.bytes.is_empty() {
                    return unfocus_task;
                }
                self.active_column = column;
                self.dragging = true;
                let clamped = byte_idx.min(self.bytes.len() - 1);
                if extend {
                    if self.anchor.is_none() {
                        self.anchor = Some(self.cursor);
                    }
                } else {
                    self.anchor = Some(clamped);
                }
                self.cursor = clamped;
                unfocus_task
            }
            PreviewEvent::HexCursorDrag { byte_idx } => {
                if !self.dragging || self.bytes.is_empty() {
                    return Task::none();
                }
                let clamped = byte_idx.min(self.bytes.len() - 1);
                if self.anchor.is_none() {
                    self.anchor = Some(self.cursor);
                }
                self.cursor = clamped;
                Task::none()
            }
            PreviewEvent::CursorDragEnd => {
                self.dragging = false;
                if self.anchor == Some(self.cursor) {
                    self.anchor = None;
                }
                Task::none()
            }
            PreviewEvent::HexCopyInspectorValue { label, value } => {
                self.copied_feedback = Some((
                    format!("Copied {label}"),
                    Instant::now() + COPIED_TOAST_DURATION,
                ));
                Task::done(PreviewEvent::CopyText(value))
            }
            PreviewEvent::HexSetSigned(signed) => {
                self.inspector_signed = signed;
                Task::none()
            }
            PreviewEvent::HexSetBigEndian(big_endian) => {
                self.inspector_big_endian = big_endian;
                Task::none()
            }
            PreviewEvent::JumpInputFocused(focused) => {
                self.jump_focused = focused;
                Task::none()
            }
            PreviewEvent::JumpInputChanged(val) => {
                self.jump_focused = true;
                self.jump_input = val;
                self.jump_error = None;
                Task::none()
            }
            PreviewEvent::JumpSubmit => {
                if !self.seekable {
                    return Task::none();
                }
                match Self::parse_offset(&self.jump_input) {
                    Some(target) => {
                        let aligned = (target / BYTES_PER_ROW as u64) * BYTES_PER_ROW as u64;
                        self.pending_cursor_offset = Some((target - aligned) as usize);
                        self.loading = true;
                        self.error = None;
                        self.jump_error = None;
                        self.jump_focused = false;
                        self.base_offset = aligned;
                        self.bytes.clear();
                        self.anchor = None;
                        let chunk_bytes = (ctx.config.clamped_chunk_size_kb() as usize) * 1024;
                        Task::batch([
                            operation::focus(Id::new(UNFOCUS_ID)),
                            read_chunk_task(ctx, aligned, chunk_bytes),
                        ])
                    }
                    None => {
                        self.jump_error = Some("Invalid offset (use decimal or 0x...)".to_string());
                        Task::none()
                    }
                }
            }
            _ => Task::none(),
        }
    }

    fn scroll_by(&mut self, ctx: &PreviewContext, delta_y: f32) -> Task<PreviewEvent> {
        let total_rows = self.row_count();
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };
        let content_h = if self.content_height > 0.0 {
            self.content_height
        } else {
            total_rows as f32 * self.effective_row_height() + 12.0
        };
        let max_scroll = (content_h - vp_h).max(0.0);
        let new_y = (self.scroll_y + delta_y).clamp(0.0, max_scroll);
        self.scroll_y = new_y;
        let scroll_task = operation::scroll_to(
            Id::from(self.scroll_id.clone()),
            AbsoluteOffset { x: 0.0, y: new_y },
        );
        if self.is_windowed() {
            if !self.loading && max_scroll > 0.0 {
                if new_y >= max_scroll * 0.85 && !self.eof {
                    let top_byte = self.current_top_byte();
                    return Task::batch([scroll_task, self.seek_window(ctx, top_byte, 1)]);
                }
                if new_y <= max_scroll * 0.15 && self.base_offset > 0 {
                    let top_byte = self.current_top_byte();
                    return Task::batch([scroll_task, self.seek_window(ctx, top_byte, 3)]);
                }
            }
            return scroll_task;
        }
        let near_bottom = max_scroll > 0.0 && new_y >= max_scroll * 0.85;
        if near_bottom && !self.loading && !self.eof {
            self.loading = true;
            let next_offset = self.base_offset + self.bytes.len() as u64;
            let chunk_bytes = (ctx.config.clamped_chunk_size_kb() as usize) * 1024;
            return Task::batch([scroll_task, read_chunk_task(ctx, next_offset, chunk_bytes)]);
        }
        scroll_task
    }

    fn handle_key(
        &mut self,
        ctx: &PreviewContext,
        key: &Key,
        modifiers: Modifiers,
    ) -> (bool, Task<PreviewEvent>) {
        if self.jump_focused {
            if modifiers.is_empty() && matches!(key, Key::Named(Named::Escape)) {
                self.jump_focused = false;
                return (true, operation::focus(Id::new(UNFOCUS_ID)));
            }
            return (false, Task::none());
        }

        let primary = primary_modifier();
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };
        let page_rows = ((vp_h / self.effective_row_height()).floor() as usize)
            .saturating_sub(2)
            .max(1);
        let page_bytes = page_rows * BYTES_PER_ROW;
        let last_idx = self.bytes.len().saturating_sub(1);

        if modifiers.is_empty() {
            match key {
                Key::Named(Named::Escape) => {
                    if self.has_selection() {
                        self.anchor = None;
                        self.dragging = false;
                        return (true, Task::none());
                    }
                    return (false, Task::none());
                }
                Key::Named(Named::Tab) => {
                    self.active_column = match self.active_column {
                        HexColumn::Hex => HexColumn::Ascii,
                        HexColumn::Ascii => HexColumn::Hex,
                    };
                    return (true, Task::none());
                }
                Key::Named(Named::ArrowLeft) => {
                    return (true, self.move_cursor(ctx, self.cursor.saturating_sub(1), false));
                }
                Key::Named(Named::ArrowRight) => {
                    return (true, self.move_cursor(ctx, self.cursor.saturating_add(1), false));
                }
                Key::Named(Named::ArrowUp) => {
                    return (
                        true,
                        self.move_cursor(ctx, self.cursor.saturating_sub(BYTES_PER_ROW), false),
                    );
                }
                Key::Named(Named::ArrowDown) => {
                    return (
                        true,
                        self.move_cursor(ctx, self.cursor.saturating_add(BYTES_PER_ROW), false),
                    );
                }
                Key::Named(Named::PageUp) => {
                    return (
                        true,
                        self.move_cursor(ctx, self.cursor.saturating_sub(page_bytes), false),
                    );
                }
                Key::Named(Named::PageDown) => {
                    return (
                        true,
                        self.move_cursor(ctx, self.cursor.saturating_add(page_bytes), false),
                    );
                }
                Key::Named(Named::Home) => {
                    let row_start = (self.cursor / BYTES_PER_ROW) * BYTES_PER_ROW;
                    return (true, self.move_cursor(ctx, row_start, false));
                }
                Key::Named(Named::End) => {
                    let row_end = ((self.cursor / BYTES_PER_ROW) * BYTES_PER_ROW + BYTES_PER_ROW - 1)
                        .min(last_idx);
                    return (true, self.move_cursor(ctx, row_end, false));
                }
                _ => return (false, Task::none()),
            }
        }

        if modifiers == Modifiers::SHIFT {
            match key {
                Key::Named(Named::ArrowLeft) => {
                    return (true, self.move_cursor(ctx, self.cursor.saturating_sub(1), true));
                }
                Key::Named(Named::ArrowRight) => {
                    return (true, self.move_cursor(ctx, self.cursor.saturating_add(1), true));
                }
                Key::Named(Named::ArrowUp) => {
                    return (
                        true,
                        self.move_cursor(ctx, self.cursor.saturating_sub(BYTES_PER_ROW), true),
                    );
                }
                Key::Named(Named::ArrowDown) => {
                    return (
                        true,
                        self.move_cursor(ctx, self.cursor.saturating_add(BYTES_PER_ROW), true),
                    );
                }
                Key::Named(Named::PageUp) => {
                    return (
                        true,
                        self.move_cursor(ctx, self.cursor.saturating_sub(page_bytes), true),
                    );
                }
                Key::Named(Named::PageDown) => {
                    return (
                        true,
                        self.move_cursor(ctx, self.cursor.saturating_add(page_bytes), true),
                    );
                }
                Key::Named(Named::Home) => {
                    let row_start = (self.cursor / BYTES_PER_ROW) * BYTES_PER_ROW;
                    return (true, self.move_cursor(ctx, row_start, true));
                }
                Key::Named(Named::End) => {
                    let row_end = ((self.cursor / BYTES_PER_ROW) * BYTES_PER_ROW + BYTES_PER_ROW - 1)
                        .min(last_idx);
                    return (true, self.move_cursor(ctx, row_end, true));
                }
                _ => return (false, Task::none()),
            }
        }

        if modifiers == primary || modifiers == Modifiers::CTRL {
            match key {
                Key::Named(Named::Home) => return (true, self.move_cursor(ctx, 0, false)),
                Key::Named(Named::End) => return (true, self.move_cursor(ctx, last_idx, false)),
                Key::Named(Named::ArrowLeft) => {
                    return (true, self.move_cursor(ctx, self.cursor.saturating_sub(8), false));
                }
                Key::Named(Named::ArrowRight) => {
                    return (true, self.move_cursor(ctx, self.cursor.saturating_add(8), false));
                }
                Key::Character(c) if c.eq_ignore_ascii_case("a") && modifiers == primary => {
                    if !self.bytes.is_empty() {
                        self.anchor = Some(0);
                        self.cursor = last_idx;
                    }
                    return (true, Task::none());
                }
                Key::Character(c) if c.eq_ignore_ascii_case("c") && modifiers == primary => {
                    if let Some(copied) = self.selected_copy_string() {
                        return (true, Task::done(PreviewEvent::CopyText(copied)));
                    }
                    return (true, Task::none());
                }
                _ => return (false, Task::none()),
            }
        }

        if modifiers == (primary | Modifiers::SHIFT)
            || modifiers == (Modifiers::CTRL | Modifiers::SHIFT)
        {
            match key {
                Key::Named(Named::Home) => return (true, self.move_cursor(ctx, 0, true)),
                Key::Named(Named::End) => return (true, self.move_cursor(ctx, last_idx, true)),
                Key::Named(Named::ArrowLeft) => {
                    return (true, self.move_cursor(ctx, self.cursor.saturating_sub(8), true));
                }
                Key::Named(Named::ArrowRight) => {
                    return (true, self.move_cursor(ctx, self.cursor.saturating_add(8), true));
                }
                _ => return (false, Task::none()),
            }
        }

        (false, Task::none())
    }

    fn view(&self, palette: AppPalette, fonts: crate::PreviewFonts<'_>) -> Element<'_, PreviewEvent> {
        let font_spec = fonts.mono;
        let font = crate::resolve_font(font_spec, Font::MONOSPACE);
        let font_size = font_spec.clamped_size() as f32;
        let row_h = crate::line_height_for_font_size(font_spec.clamped_size());
        self.last_row_height.set(row_h);
        let mut root = column![].width(Length::Fill).height(Length::Fill);

        if self.seekable {
            let jump_input = mouse_area(
                text_input("Offset (e.g. 0x1000)", &self.jump_input)
                    .on_input(PreviewEvent::JumpInputChanged)
                    .on_submit(PreviewEvent::JumpSubmit)
                    .size(12)
                    .width(Length::Fixed(180.0))
                    .padding(Padding::from([2, 6]))
                    .style(input_style(palette)),
            )
            .on_press(PreviewEvent::JumpInputFocused(true));

            let go_btn = button(text("Go").size(12))
                .padding(Padding::from([2, 8]))
                .style(control_button_style(palette))
                .on_press(PreviewEvent::JumpSubmit);

            let mut bar_row = row![
                text("Go to offset:")
                    .size(12)
                    .color(to_color(palette.muted_fg)),
                jump_input,
                go_btn,
            ]
            .spacing(6)
            .align_y(Vertical::Center);

            if let Some(err) = &self.jump_error {
                bar_row = bar_row.push(text(err).size(12).color(to_color(palette.danger_fg)));
            }

            bar_row = bar_row.push(Space::new().width(Length::Fill));

            root = root
                .push(container(bar_row).padding(Padding::from([4, 10])).width(Length::Fill))
                .push(
                    container(Space::new().width(Length::Fill).height(1))
                        .style(divider_style(palette)),
                );
        }

        if let Some(err) = &self.error {
            return root
                .push(
                    container(text(err).size(13).color(to_color(palette.danger_fg)))
                        .padding(12),
                )
                .into();
        }

        let viewport_widget = VirtualHexViewport {
            bytes: &self.bytes,
            base_offset: self.base_offset,
            font,
            font_size,
            row_height: row_h,
            palette,
            cursor_byte: self.cursor,
            sel_range: self.selection_range(),
            active_column: self.active_column,
            dragging: self.dragging,
            modifiers: self.modifiers,
        };

        let body: Element<'_, PreviewEvent> = if self.is_windowed() {
            let scroll = scrollable(viewport_widget)
                .id(self.scroll_id.clone())
                .direction(scrollable::Direction::Vertical(
                    scrollable::Scrollbar::hidden(),
                ))
                .on_scroll(PreviewEvent::Scrolled)
                .width(Length::Fill)
                .height(Length::Fill);
            let (pos, thumb_ratio) = self.virtual_scrollbar_metrics();
            row![scroll, VirtualScrollbar::new(pos, thumb_ratio, palette)]
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        } else {
            scrollable(viewport_widget)
                .id(self.scroll_id.clone())
                .on_scroll(PreviewEvent::Scrolled)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        };

        root = root
            .push(body)
            .push(
                container(Space::new().width(Length::Fill).height(1))
                    .style(divider_style(palette)),
            )
            .push(self.inspector_view(palette, font, font_size));

        if !self.eof || self.is_windowed() {
            root = root
                .push(
                    container(Space::new().width(Length::Fill).height(1))
                        .style(divider_style(palette)),
                )
                .push(
                    container(
                        row![
                            text(self.status_text())
                                .size(12)
                                .color(to_color(palette.muted_fg)),
                            Space::new().width(Length::Fill),
                            text(if self.loading {
                                "Loading…"
                            } else {
                                "Scroll to load more"
                            })
                            .size(11)
                            .color(to_color(palette.muted_fg)),
                        ]
                        .align_y(Vertical::Center),
                    )
                    .padding(Padding::from([4, 10]))
                    .width(Length::Fill),
                );
        }

        root.into()
    }

    fn status_text(&self) -> String {
        let end = self.base_offset + self.bytes.len() as u64;
        match self.total_size {
            Some(total) => format!(
                "0x{:X}–0x{:X} / {} ({})",
                self.base_offset,
                end,
                format_size(total),
                if self.seekable { "seekable" } else { "stream" }
            ),
            None => format!("0x{:X}–0x{:X}", self.base_offset, end),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_ctx() -> PreviewContext {
        let fs: std::sync::Arc<dyn sought_fs::FileSystem> =
            std::sync::Arc::new(sought_fs::MockFs::new(true));
        PreviewContext {
            fs,
            path: std::path::PathBuf::from("/sample.bin"),
            mime: Some("application/octet-stream".to_string()),
            size_bytes: Some(32),
            modified: None,
            config: sought_config::PreviewConfig::default(),
            generation: 1,
            cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            scroll_id: "hex-test-scroll".to_string(),
        }
    }

    #[test]
    fn data_inspector_handles_signed_unsigned_endianness_and_short_slices() {
        // 0x80, 0x00, 0x00, 0x3F ...
        let bytes = [
            0x41u8, 0x00, 0x80, 0x3F, 0x00, 0x00, 0x00, 0x40, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06,
            0x07, 0x08,
        ];
        let le_s = InspectedValues::inspect(&bytes, true, false);
        assert_eq!(le_s.int8.as_deref(), Some("65"));
        assert_eq!(le_s.int16.as_deref(), Some("65"));
        assert_eq!(le_s.ch.as_deref(), Some("'A' (U+0041)"));
        assert!(le_s.int128.is_some());
        assert!(le_s.float32.is_some());
        assert!(le_s.float64.is_some());

        // Big endian differs for multi-byte types
        let be_u = InspectedValues::inspect(&[0xFF, 0x00], false, true);
        assert_eq!(be_u.int8.as_deref(), Some("255"));
        assert_eq!(be_u.int16.as_deref(), Some("65280"));
        assert_eq!(be_u.int32, None);
        assert_eq!(be_u.int64, None);
        assert_eq!(be_u.int128, None);
        assert_eq!(be_u.float32, None);
        assert_eq!(be_u.float64, None);

        // Signed negative int8/int16
        let neg_s = InspectedValues::inspect(&[0xFF, 0xFF], true, false);
        assert_eq!(neg_s.int8.as_deref(), Some("-1"));
        assert_eq!(neg_s.int16.as_deref(), Some("-1"));

        // Empty slice returns None everywhere
        let empty = InspectedValues::inspect(&[], true, false);
        assert_eq!(empty.int8, None);
        assert_eq!(empty.int16, None);
        assert_eq!(empty.ch, None);

        // Multi-byte UTF-8 character decoding
        let utf8 = InspectedValues::inspect("€".as_bytes(), true, false);
        assert_eq!(utf8.ch.as_deref(), Some("'€' (U+20AC)"));

        // Control byte decoding
        let ctrl = InspectedValues::inspect(&[0x0A], true, false);
        assert_eq!(ctrl.ch.as_deref(), Some("LF (0x0A)"));

        // Very small non-zero float uses scientific notation instead of rounding to 0
        let tiny_f32 = InspectedValues::inspect(&[0x46, 0x02, 0x01, 0x01], true, false);
        assert!(tiny_f32.float32.as_deref().unwrap().contains('e'));

        // String selection formatting (UTF-8 + escaped control chars + truncation)
        assert_eq!(
            format_string_selection(b"\x7FELF"),
            "\"\\x7FELF\""
        );
        assert_eq!(
            format_string_selection("hi €\n".as_bytes()),
            "\"hi €\\n\""
        );
        let long = vec![b'A'; 40];
        let formatted_long = format_string_selection(&long);
        assert!(formatted_long.ends_with("…\""));
    }

    #[test]
    fn hex_cursor_movement_selection_copy_and_escape() {
        let mut inst = HexInstance {
            bytes: (0u8..32).collect(),
            ..Default::default()
        };
        let ctx = test_ctx();

        assert_eq!(inst.cursor, 0);
        // Copy with no selection returns current byte
        assert_eq!(inst.selected_copy_string().as_deref(), Some("00"));

        // Arrow movement
        let _ = inst.handle_key(&ctx, &Key::Named(Named::ArrowRight), Modifiers::empty());
        assert_eq!(inst.cursor, 1);
        let _ = inst.handle_key(&ctx, &Key::Named(Named::ArrowDown), Modifiers::empty());
        assert_eq!(inst.cursor, 17);
        let _ = inst.handle_key(&ctx, &Key::Named(Named::Home), Modifiers::empty());
        assert_eq!(inst.cursor, 16);
        let _ = inst.handle_key(&ctx, &Key::Named(Named::End), Modifiers::empty());
        assert_eq!(inst.cursor, 31);
        let _ = inst.handle_key(&ctx, &Key::Named(Named::Home), Modifiers::CTRL);
        assert_eq!(inst.cursor, 0);

        // Shift selection
        let _ = inst.handle_key(&ctx, &Key::Named(Named::ArrowRight), Modifiers::SHIFT);
        let _ = inst.handle_key(&ctx, &Key::Named(Named::ArrowRight), Modifiers::SHIFT);
        assert_eq!(inst.selected_copy_string().as_deref(), Some("00 01 02"));

        // First Escape clears selection; second Escape propagates to close previewer.
        let (handled, _) = inst.handle_key(&ctx, &Key::Named(Named::Escape), Modifiers::empty());
        assert!(handled);
        assert!(!inst.has_selection());
        let (handled, _) = inst.handle_key(&ctx, &Key::Named(Named::Escape), Modifiers::empty());
        assert!(!handled);

        // Hit-testing hex and ASCII columns
        assert_eq!(hit_test_hex_col(10.0 * 8.0, 8.0, 16), Some(0));
        assert_eq!(hit_test_hex_col(35.0 * 8.0, 8.0, 16), Some(8));
        assert_eq!(hit_test_hex_col(2.0 * 8.0, 8.0, 16), None);
        assert_eq!(hit_test_ascii_col(61.0 * 8.0, 8.0, 16), Some(0));
        assert_eq!(hit_test_ascii_col(76.0 * 8.0, 8.0, 16), Some(15));
        assert_eq!(hit_test_ascii_col(60.0 * 8.0, 8.0, 16), None);
        assert_eq!(
            hit_test_press(63.0 * 8.0, 8.0, 16),
            Some((2, HexColumn::Ascii))
        );
        assert_eq!(
            hit_test_drag_in_column(5.0 * 8.0, 8.0, 16, HexColumn::Ascii),
            Some(0)
        );
        assert_eq!(
            hit_test_drag_in_column(90.0 * 8.0, 8.0, 16, HexColumn::Ascii),
            Some(15)
        );
    }

    #[test]
    fn hex_ascii_selection_copies_text_and_tab_switches_columns() {
        let mut inst = HexInstance {
            bytes: b"Hello\x00World!".to_vec(),
            ..Default::default()
        };
        let ctx = test_ctx();

        // Click & drag in ASCII column selects bytes 0..=4 ("Hello").
        let _ = inst.update(
            &ctx,
            PreviewEvent::HexCursorPress {
                byte_idx: 0,
                column: HexColumn::Ascii,
                extend: false,
            },
        );
        let _ = inst.update(&ctx, PreviewEvent::HexCursorDrag { byte_idx: 4 });
        let _ = inst.update(&ctx, PreviewEvent::CursorDragEnd);
        assert_eq!(inst.active_column, HexColumn::Ascii);
        assert_eq!(inst.selected_copy_string().as_deref(), Some("Hello"));

        // Selecting across a NUL byte replaces control chars with '.' while keeping text readable.
        let _ = inst.update(
            &ctx,
            PreviewEvent::HexCursorPress {
                byte_idx: 0,
                column: HexColumn::Ascii,
                extend: false,
            },
        );
        let _ = inst.update(&ctx, PreviewEvent::HexCursorDrag { byte_idx: 11 });
        let _ = inst.update(&ctx, PreviewEvent::CursorDragEnd);
        assert_eq!(inst.selected_copy_string().as_deref(), Some("Hello.World!"));

        // Tab toggles active column back to Hex, so copy switches to hex bytes.
        let (handled, _) = inst.handle_key(&ctx, &Key::Named(Named::Tab), Modifiers::empty());
        assert!(handled);
        assert_eq!(inst.active_column, HexColumn::Hex);
        assert_eq!(
            inst.selected_copy_string().as_deref(),
            Some("48 65 6C 6C 6F 00 57 6F 72 6C 64 21")
        );
    }

    #[test]
    fn hex_inspector_copy_shows_and_expires_toast_and_jump_input_isolates_keys() {
        let mut inst = HexInstance {
            bytes: b"ABCD".to_vec(),
            seekable: true,
            ..Default::default()
        };
        let ctx = test_ctx();

        assert!(!inst.has_transient_feedback());
        let _ = inst.update(
            &ctx,
            PreviewEvent::HexCopyInspectorValue {
                label: "int8",
                value: "65".to_string(),
            },
        );
        assert!(inst.has_transient_feedback());
        assert_eq!(
            inst.copied_feedback.as_ref().map(|(s, _)| s.as_str()),
            Some("Copied int8")
        );
        inst.tick_transient_feedback(Instant::now() + COPIED_TOAST_DURATION + Duration::from_millis(10));
        assert!(!inst.has_transient_feedback());

        // Focusing jump input marks input_focused() and stops HexInstance from consuming keys,
        // while Escape unfocuses it cleanly.
        let _ = inst.update(&ctx, PreviewEvent::JumpInputFocused(true));
        assert!(inst.input_focused());
        let (handled, _) = inst.handle_key(&ctx, &Key::Character("q".into()), Modifiers::empty());
        assert!(!handled);
        let (handled, _) = inst.handle_key(&ctx, &Key::Named(Named::Escape), Modifiers::empty());
        assert!(handled);
        assert!(!inst.input_focused());
    }

    #[test]
    fn hex_windowed_mode_replaces_buffer_and_maps_scrollbar_proportionally() {
        let mut inst = HexInstance::default();
        let ctx = test_ctx();
        let total = 100 * 1024 * 1024u64; // 100 MiB
        let _ = inst.update(
            &ctx,
            PreviewEvent::ChunkLoaded {
                generation: 1,
                offset: 50 * 1024 * 1024,
                bytes: vec![0xAB; 4096],
                total_size: Some(total),
                eof: false,
                seekable: true,
            },
        );
        assert!(inst.is_windowed());
        assert_eq!(inst.bytes.len(), 4096);
        let (pos, thumb) = inst.virtual_scrollbar_metrics();
        assert!((pos - 0.5).abs() < 0.01, "expected ~50% scrollbar pos, got {pos}");
        assert!(thumb > 0.0 && thumb < 0.01);
    }
}
