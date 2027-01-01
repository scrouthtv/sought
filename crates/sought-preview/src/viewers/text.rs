use crate::block_cache::BLOCK_SIZE;
use crate::cursor::{
    byte_idx_to_char_idx, char_idx_to_byte_idx, primary_modifier, TextCursorState, TextPos,
    Utf8ChunkDecoder,
};
use crate::registry::{
    is_likely_binary, PreviewContext, PreviewEvent, PreviewInstance, PreviewModule, SearchOutcome,
    SearchQuery,
};
use crate::stream::{
    read_chunk_sync, run_preview_worker, search_utf8_stream, sniff_binary_sample_ref,
};
use crate::styles::{divider_style, tab_button_style, to_color};
use crate::virtual_scrollbar::VirtualScrollbar;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::text::{self as adv_text, Paragraph as _, Text as AdvText};
use iced::advanced::widget::{self, Widget};
use iced::advanced::{Clipboard, Shell};
use iced::alignment::Vertical;
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::mouse;
use iced::widget::operation::{self, AbsoluteOffset};
use iced::widget::{button, column, container, row, scrollable, text, Id, Space};
use iced::{
    Background, Border, Element, Event, Font, Length, Padding, Point, Rectangle, Shadow, Size, Task,
};
use sought_fs::format_size;
use sought_theme::AppPalette;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LINE_HEIGHT: f32 = 18.0;
const OVERSCAN_LINES: usize = 8;
const MAX_DISPLAY_LINE_CHARS: usize = 2048;
/// Approximate monospace advance width relative to font size for virtualization estimates.
const MONO_CHAR_WIDTH_RATIO: f32 = 0.6;
const CONTENT_H_PADDING: f32 = 20.0;
const TEXT_PAD_X: f32 = 10.0;
const TEXT_PAD_Y: f32 = 6.0;
const TEXT_PARAGRAPH_CACHE_CAP: usize = 192;
const MULTI_CLICK_WINDOW: Duration = Duration::from_millis(400);
const MULTI_CLICK_MAX_DIST_SQ: f32 = 36.0;
/// Seekable files larger than 2 MiB automatically use a Total Commander Lister–style O(1)-RAM
/// sliding byte window paired with a byte-mapped virtual scrollbar.
const TEXT_WINDOWED_THRESHOLD: u64 = 2 * 1024 * 1024;
/// Sliding window size kept in RAM for large seekable text files (64 KiB — ~1,000–1,500 lines,
/// aligned 1:1 with `BLOCK_SIZE` for sub-millisecond reads & background decodes).
const TEXT_WINDOW_BYTES: usize = BLOCK_SIZE;
/// Number of pre-decoded 64 KiB text windows kept in LRU RAM (~1 MiB max) for 0 ms scrubbing.
const DECODED_WINDOW_CACHE_CAP: usize = 16;
/// Maximum RAM retained for non-seekable / streaming-only files before trimming old lines.
const TEXT_STREAM_MAX_RAM_BYTES: usize = 4 * 1024 * 1024;

/// When seeking into the middle of a large file (`offset > 0`), advance past the first `\n`
/// (up to 4 KiB) so the window starts cleanly on a line & UTF-8 boundary. If no newline exists
/// (e.g. a minified or binary line), skip UTF-8 continuation bytes so we start on a valid char.
fn snap_window_to_line_start(bytes: &[u8], offset: u64) -> usize {
    if offset == 0 || bytes.is_empty() {
        return 0;
    }
    let scan_limit = bytes.len().min(4096);
    if let Some(pos) = bytes[..scan_limit].iter().position(|&b| b == b'\n') {
        let next = pos + 1;
        if next < bytes.len() {
            return next;
        }
    }
    let mut skip = 0usize;
    while skip < bytes.len().min(4) && (bytes[skip] & 0xC0) == 0x80 {
        skip += 1;
    }
    skip
}

/// Built-in plain-text viewer accepting all MIME types (`*/*`) with virtualized rendering
/// and on-demand chunked streaming decoded off the UI thread into a contiguous buffer.
pub struct TextModule;

impl PreviewModule for TextModule {
    fn label(&self) -> &'static str {
        "Text"
    }

    fn priority(&self) -> u8 {
        10
    }

    fn accepted_mimes(&self) -> &'static [&'static str] {
        &["*/*"]
    }

    fn create(&self) -> Box<dyn PreviewInstance> {
        Box::new(TextInstance::default())
    }

    fn supports_search(&self, _mime: Option<&str>, _entry: &sought_fs::FileEntry) -> bool {
        true
    }

    fn search_text(
        &self,
        fs: &dyn sought_fs::FileSystem,
        entry: &sought_fs::FileEntry,
        query: &SearchQuery,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<SearchOutcome, String> {
        if let Some(sample) = sniff_binary_sample_ref(fs, &entry.path, 4096)
            && is_likely_binary(&sample)
        {
            return Ok(SearchOutcome::Unsupported);
        }
        search_utf8_stream(fs, &entry.path, query, cancel)
    }
}

pub(crate) fn is_unsafe_display_char(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{2028}'
                | '\u{2029}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
        )
}

pub(crate) fn text_scrollable_direction(word_wrap: bool) -> scrollable::Direction {
    if word_wrap {
        scrollable::Direction::Vertical(scrollable::Scrollbar::default())
    } else {
        scrollable::Direction::Both {
            vertical: scrollable::Scrollbar::default(),
            horizontal: scrollable::Scrollbar::default(),
        }
    }
}

pub(crate) fn chars_per_row(available_width: f32, font_size: f32) -> usize {
    let char_w = (font_size * MONO_CHAR_WIDTH_RATIO).max(4.0);
    (available_width.max(char_w) / char_w).floor().max(1.0) as usize
}

pub(crate) fn estimate_visual_rows(char_len: usize, chars_per_row: usize) -> usize {
    if chars_per_row == 0 {
        return 1;
    }
    char_len.max(1).div_ceil(chars_per_row)
}

/// Compute `(first, last, top_space, bottom_space)` for a virtualized word-wrapped list.
pub(crate) fn wrapped_visible_range<F>(
    total_lines: usize,
    scroll_y: f32,
    vp_h: f32,
    line_h: f32,
    chars_per_row: usize,
    line_chars: F,
) -> (usize, usize, f32, f32)
where
    F: Fn(usize) -> usize,
{
    if total_lines == 0 {
        return (0, 0, 0.0, 0.0);
    }
    let start_y = (scroll_y - OVERSCAN_LINES as f32 * line_h).max(0.0);
    let end_y = scroll_y + vp_h + OVERSCAN_LINES as f32 * line_h;

    let mut y = 0.0;
    let mut first = 0usize;
    let mut first_y = 0.0;
    let mut found_first = false;
    let mut last = total_lines;
    let mut last_y = 0.0;
    let mut found_last = false;

    for idx in 0..total_lines {
        let h = estimate_visual_rows(line_chars(idx), chars_per_row) as f32 * line_h;
        if !found_first && y + h > start_y {
            first = idx;
            first_y = y;
            found_first = true;
        }
        y += h;
        if found_first && !found_last && y >= end_y {
            last = idx + 1;
            last_y = y;
            found_last = true;
        }
    }

    if !found_first {
        first = total_lines;
        first_y = y;
        last = total_lines;
        last_y = y;
    } else if !found_last {
        last = total_lines;
        last_y = y;
    }

    let bottom_space = (y - last_y).max(0.0);
    (first, last, first_y, bottom_space)
}

pub(crate) fn wrap_toggle_button(palette: AppPalette, active: bool) -> Element<'static, PreviewEvent> {
    button(text("Wrap").size(12))
        .padding(Padding::from([2, 8]))
        .style(tab_button_style(palette, active))
        .on_press(PreviewEvent::ToggleWordWrap)
        .into()
}

/// Worker-side streaming decoder that produces sanitized contiguous text + relative line ranges
/// off the UI thread so `TextInstance::update` does zero per-char decoding on the main thread.
#[derive(Default, Clone)]
struct TextStreamState {
    utf8: Utf8ChunkDecoder,
    partial_line: String,
    partial_line_chars: usize,
    pending_cr: bool,
}

struct DecodedTextChunk {
    offset: u64,
    bytes_len: u64,
    total_size: Option<u64>,
    eof: bool,
    seekable: bool,
    /// When `true`, replace the viewer's buffer with this sliding window instead of appending.
    replace_window: bool,
    /// Exact byte offset in the file corresponding to `completed_ranges[0]`.
    window_base: u64,
    /// Exact byte offset in the file at the end of this chunk.
    window_end: u64,
    /// Contiguous UTF-8 bytes for all completed lines in this chunk.
    completed_buf: String,
    /// `(start_byte, end_byte)` ranges relative to `completed_buf`.
    completed_ranges: Vec<(usize, usize)>,
    /// Precomputed char lengths matching `completed_ranges`.
    completed_char_lens: Vec<usize>,
    /// Approximate/exact file byte offset for each line in `completed_ranges`.
    completed_byte_offsets: Vec<u64>,
    /// Updated partial trailing line and stream carry-over state.
    partial_line: String,
    partial_line_chars: usize,
    stream: TextStreamState,
    /// True when the file was detected as binary and decoded in pure-ASCII safe mode
    /// (avoiding random RTL/BiDi/unassigned UTF-8 sequences that stall font fallback & skew selection).
    binary_ascii: bool,
}

#[derive(Clone)]
struct CachedDecodedWindow {
    buffer: String,
    line_ranges: Vec<(usize, usize)>,
    line_char_lens: Vec<usize>,
    line_byte_offsets: Vec<u64>,
    partial_line: String,
    partial_line_chars: usize,
    max_line_chars: usize,
    window_base: u64,
    window_end: u64,
    eof: bool,
    last_used: u64,
}

#[derive(Default)]
struct DecodedWindowCache {
    entries: HashMap<u64, CachedDecodedWindow>,
    clock: u64,
}

impl DecodedWindowCache {
    fn clear(&mut self) {
        self.entries.clear();
        self.clock = 0;
    }

    fn get(&mut self, aligned_start: u64) -> Option<CachedDecodedWindow> {
        self.clock = self.clock.wrapping_add(1);
        let tick = self.clock;
        let entry = self.entries.get_mut(&aligned_start)?;
        entry.last_used = tick;
        Some(entry.clone())
    }

    fn insert(&mut self, aligned_start: u64, mut window: CachedDecodedWindow) {
        self.clock = self.clock.wrapping_add(1);
        window.last_used = self.clock;
        if self.entries.len() >= DECODED_WINDOW_CACHE_CAP
            && !self.entries.contains_key(&aligned_start)
            && let Some((&evict_key, _)) = self.entries.iter().min_by_key(|(_, e)| e.last_used)
        {
            self.entries.remove(&evict_key);
        }
        self.entries.insert(aligned_start, window);
    }
}

type DecodedLines = (String, Vec<(usize, usize)>, Vec<usize>, Vec<u64>);

impl TextStreamState {
    fn reset(&mut self) {
        self.utf8.reset();
        self.partial_line.clear();
        self.partial_line_chars = 0;
        self.pending_cr = false;
    }

    /// Fast, pure-ASCII decoder for binary files viewed in Text mode (Total Commander Lister style).
    /// Maps printable ASCII (`0x20..=0x7E`) verbatim, tabs to 4 spaces, `\r\n`/`\n` to newlines,
    /// and all non-printable / high bytes (`0x00..=0x1F`, `0x7F..=0xFF`) to `'.'`.
    /// Guarantees 100% pure-ASCII LTR output so `cosmic-text` uses `Shaping::Basic` with zero
    /// font-fallback scans and pixel-exact linear mouse selection.
    fn decode_binary_ascii_chunk(
        &mut self,
        chunk: &[u8],
        base_byte_offset: u64,
        eof: bool,
    ) -> DecodedLines {
        let mut completed_buf = String::with_capacity(chunk.len());
        let mut completed_ranges = Vec::new();
        let mut completed_char_lens = Vec::new();
        let mut completed_byte_offsets = Vec::new();
        let mut cur_line_byte = base_byte_offset;
        let mut raw_byte_pos = base_byte_offset;

        let flush = |partial: &mut String,
                     partial_chars: &mut usize,
                     buf: &mut String,
                     ranges: &mut Vec<(usize, usize)>,
                     lens: &mut Vec<usize>,
                     offsets: &mut Vec<u64>,
                     line_start: &mut u64,
                     now_byte: u64| {
            let start = buf.len();
            buf.push_str(partial);
            let end = buf.len();
            ranges.push((start, end));
            lens.push(*partial_chars);
            offsets.push(*line_start);
            *line_start = now_byte;
            partial.clear();
            *partial_chars = 0;
        };

        for &b in chunk {
            raw_byte_pos = raw_byte_pos.saturating_add(1);
            if self.pending_cr {
                self.pending_cr = false;
                if b == b'\n' {
                    flush(
                        &mut self.partial_line,
                        &mut self.partial_line_chars,
                        &mut completed_buf,
                        &mut completed_ranges,
                        &mut completed_char_lens,
                        &mut completed_byte_offsets,
                        &mut cur_line_byte,
                        raw_byte_pos,
                    );
                    continue;
                }
                self.partial_line.push('.');
                self.partial_line_chars += 1;
                if self.partial_line_chars >= MAX_DISPLAY_LINE_CHARS {
                    flush(
                        &mut self.partial_line,
                        &mut self.partial_line_chars,
                        &mut completed_buf,
                        &mut completed_ranges,
                        &mut completed_char_lens,
                        &mut completed_byte_offsets,
                        &mut cur_line_byte,
                        raw_byte_pos,
                    );
                }
            }
            match b {
                b'\n' => {
                    flush(
                        &mut self.partial_line,
                        &mut self.partial_line_chars,
                        &mut completed_buf,
                        &mut completed_ranges,
                        &mut completed_char_lens,
                        &mut completed_byte_offsets,
                        &mut cur_line_byte,
                        raw_byte_pos,
                    );
                }
                b'\r' => self.pending_cr = true,
                b'\t' => {
                    self.partial_line.push_str("    ");
                    self.partial_line_chars += 4;
                    if self.partial_line_chars >= MAX_DISPLAY_LINE_CHARS {
                        flush(
                            &mut self.partial_line,
                            &mut self.partial_line_chars,
                            &mut completed_buf,
                            &mut completed_ranges,
                            &mut completed_char_lens,
                            &mut completed_byte_offsets,
                            &mut cur_line_byte,
                            raw_byte_pos,
                        );
                    }
                }
                0x20..=0x7E => {
                    self.partial_line.push(b as char);
                    self.partial_line_chars += 1;
                    if self.partial_line_chars >= MAX_DISPLAY_LINE_CHARS {
                        flush(
                            &mut self.partial_line,
                            &mut self.partial_line_chars,
                            &mut completed_buf,
                            &mut completed_ranges,
                            &mut completed_char_lens,
                            &mut completed_byte_offsets,
                            &mut cur_line_byte,
                            raw_byte_pos,
                        );
                    }
                }
                _ => {
                    self.partial_line.push('.');
                    self.partial_line_chars += 1;
                    if self.partial_line_chars >= MAX_DISPLAY_LINE_CHARS {
                        flush(
                            &mut self.partial_line,
                            &mut self.partial_line_chars,
                            &mut completed_buf,
                            &mut completed_ranges,
                            &mut completed_char_lens,
                            &mut completed_byte_offsets,
                            &mut cur_line_byte,
                            raw_byte_pos,
                        );
                    }
                }
            }
        }

        if eof && self.pending_cr {
            self.pending_cr = false;
            self.partial_line.push('.');
            self.partial_line_chars += 1;
        }

        (
            completed_buf,
            completed_ranges,
            completed_char_lens,
            completed_byte_offsets,
        )
    }

    fn decode_chunk(
        &mut self,
        chunk: &[u8],
        base_byte_offset: u64,
        eof: bool,
    ) -> DecodedLines {
        let mut decoded = String::with_capacity(chunk.len());
        self.utf8.decode(chunk, eof, &mut decoded);

        let mut completed_buf = String::with_capacity(decoded.len());
        let mut completed_ranges = Vec::new();
        let mut completed_char_lens = Vec::new();
        let mut completed_byte_offsets = Vec::new();
        let mut cur_line_byte = base_byte_offset;
        let mut raw_byte_pos = base_byte_offset;

        let flush = |partial: &mut String,
                     partial_chars: &mut usize,
                     buf: &mut String,
                     ranges: &mut Vec<(usize, usize)>,
                     lens: &mut Vec<usize>,
                     offsets: &mut Vec<u64>,
                     line_start: &mut u64,
                     now_byte: u64| {
            let start = buf.len();
            buf.push_str(partial);
            let end = buf.len();
            ranges.push((start, end));
            lens.push(*partial_chars);
            offsets.push(*line_start);
            *line_start = now_byte;
            partial.clear();
            *partial_chars = 0;
        };

        for c in decoded.chars() {
            raw_byte_pos = raw_byte_pos.saturating_add(c.len_utf8() as u64);
            if self.pending_cr {
                self.pending_cr = false;
                if c == '\n' {
                    flush(
                        &mut self.partial_line,
                        &mut self.partial_line_chars,
                        &mut completed_buf,
                        &mut completed_ranges,
                        &mut completed_char_lens,
                        &mut completed_byte_offsets,
                        &mut cur_line_byte,
                        raw_byte_pos,
                    );
                    continue;
                }
                // Bare CR (not followed by LF): sanitize so cosmic-text never sees a
                // multi-paragraph bidi split inside a single line.
                self.partial_line.push('·');
                self.partial_line_chars += 1;
                if self.partial_line_chars >= MAX_DISPLAY_LINE_CHARS {
                    flush(
                        &mut self.partial_line,
                        &mut self.partial_line_chars,
                        &mut completed_buf,
                        &mut completed_ranges,
                        &mut completed_char_lens,
                        &mut completed_byte_offsets,
                        &mut cur_line_byte,
                        raw_byte_pos,
                    );
                }
            }

            match c {
                '\n' => flush(
                    &mut self.partial_line,
                    &mut self.partial_line_chars,
                    &mut completed_buf,
                    &mut completed_ranges,
                    &mut completed_char_lens,
                    &mut completed_byte_offsets,
                    &mut cur_line_byte,
                    raw_byte_pos,
                ),
                '\r' => self.pending_cr = true,
                '\t' => {
                    for _ in 0..4 {
                        self.partial_line.push(' ');
                        self.partial_line_chars += 1;
                        if self.partial_line_chars >= MAX_DISPLAY_LINE_CHARS {
                            flush(
                                &mut self.partial_line,
                                &mut self.partial_line_chars,
                                &mut completed_buf,
                                &mut completed_ranges,
                                &mut completed_char_lens,
                                &mut completed_byte_offsets,
                                &mut cur_line_byte,
                                raw_byte_pos,
                            );
                        }
                    }
                }
                c if is_unsafe_display_char(c) => {
                    self.partial_line.push('·');
                    self.partial_line_chars += 1;
                    if self.partial_line_chars >= MAX_DISPLAY_LINE_CHARS {
                        flush(
                            &mut self.partial_line,
                            &mut self.partial_line_chars,
                            &mut completed_buf,
                            &mut completed_ranges,
                            &mut completed_char_lens,
                            &mut completed_byte_offsets,
                            &mut cur_line_byte,
                            raw_byte_pos,
                        );
                    }
                }
                c => {
                    self.partial_line.push(c);
                    self.partial_line_chars += 1;
                    if self.partial_line_chars >= MAX_DISPLAY_LINE_CHARS {
                        flush(
                            &mut self.partial_line,
                            &mut self.partial_line_chars,
                            &mut completed_buf,
                            &mut completed_ranges,
                            &mut completed_char_lens,
                            &mut completed_byte_offsets,
                            &mut cur_line_byte,
                            raw_byte_pos,
                        );
                    }
                }
            }
        }

        if eof && self.pending_cr {
            self.pending_cr = false;
            self.partial_line.push('·');
            self.partial_line_chars += 1;
        }

        (
            completed_buf,
            completed_ranges,
            completed_char_lens,
            completed_byte_offsets,
        )
    }
}

fn read_and_decode_text_task(
    ctx: &PreviewContext,
    offset: u64,
    chunk_bytes: usize,
    mut stream: TextStreamState,
    replace_window: bool,
    binary_hint: bool,
) -> Task<PreviewEvent> {
    let fs = Arc::clone(&ctx.fs);
    let path = ctx.path.clone();
    let cancel = Arc::clone(&ctx.cancel);
    let generation = ctx.generation;
    run_preview_worker(generation, move || {
        if cancel.load(Ordering::Acquire) {
            return PreviewEvent::LoadError {
                generation,
                message: "Cancelled".to_string(),
            };
        }
        let (bytes, total_size, eof, seekable) =
            match read_chunk_sync(fs.as_ref(), &path, offset, chunk_bytes, &cancel) {
                Ok(res) => res,
                Err(message) => return PreviewEvent::LoadError { generation, message },
            };
        let bytes_len = bytes.len() as u64;
        let binary_ascii = binary_hint || is_likely_binary(&bytes);
        let skip = if replace_window {
            snap_window_to_line_start(&bytes, offset)
        } else {
            0
        };
        let window_base = offset.saturating_add(skip as u64);
        let window_end = offset.saturating_add(bytes_len);
        if offset == 0 || replace_window {
            stream.reset();
        }
        let (completed_buf, completed_ranges, completed_char_lens, completed_byte_offsets) =
            if binary_ascii {
                stream.decode_binary_ascii_chunk(&bytes[skip..], window_base, eof)
            } else {
                stream.decode_chunk(&bytes[skip..], window_base, eof)
            };
        let partial_line = stream.partial_line.clone();
        let partial_line_chars = stream.partial_line_chars;

        PreviewEvent::Opaque {
            generation,
            payload: Arc::new(Mutex::new(Some(DecodedTextChunk {
                offset,
                bytes_len,
                total_size,
                eof,
                seekable,
                replace_window,
                window_base,
                window_end,
                completed_buf,
                completed_ranges,
                completed_char_lens,
                completed_byte_offsets,
                partial_line,
                partial_line_chars,
                stream,
                binary_ascii,
            }))),
        }
    })
}

#[derive(Default)]
struct TextInstance {
    bytes_loaded: u64,
    total_size: Option<u64>,
    eof: bool,
    seekable: bool,
    binary_ascii: bool,
    loading: bool,
    error: Option<String>,
    /// File byte range currently buffered in `buffer` (used in windowed & streaming-cap modes).
    window_base_offset: u64,
    window_end_offset: u64,
    /// File byte offset for each line in `line_ranges`.
    line_byte_offsets: Vec<u64>,
    pending_scroll_byte: Option<u64>,
    pending_virtual_ratio: Option<f32>,
    /// Ignore the next programmatic `Scrolled` event for edge-sliding so `VirtualScrollTo`
    /// never ping-pongs window reloads.
    suppress_edge_slide: bool,
    /// Single contiguous backing buffer for all completed lines (avoids per-line heap `String`s).
    buffer: String,
    /// `(start_byte, end_byte)` slices into `buffer`.
    line_ranges: Vec<(usize, usize)>,
    /// Precomputed UTF-8 char length per completed line for O(1) cursor/wrap queries.
    line_char_lens: Vec<usize>,
    /// Maximum character length across all currently buffered lines for O(1) horizontal width.
    max_line_chars: usize,
    partial_line: String,
    partial_line_chars: usize,
    stream: TextStreamState,
    /// Bounded 16-slot LRU cache of pre-decoded 64 KiB windows (~1 MiB max) for 0 ms scrubbing.
    decoded_cache: DecodedWindowCache,
    scroll_x: f32,
    scroll_y: f32,
    viewport_width: f32,
    viewport_height: f32,
    content_width: f32,
    content_height: f32,
    last_line_height: std::cell::Cell<f32>,
    last_font_size: std::cell::Cell<f32>,
    word_wrap: bool,
    scroll_id: String,
    cursor: TextCursorState,
}

impl TextInstance {
    fn effective_line_height(&self) -> f32 {
        let h = self.last_line_height.get();
        if h > 0.0 { h } else { LINE_HEIGHT }
    }

    fn effective_font_size(&self) -> f32 {
        let s = self.last_font_size.get();
        if s > 0.0 { s } else { 13.0 }
    }
    fn reset_content(&mut self) {
        self.buffer.clear();
        self.line_ranges.clear();
        self.line_char_lens.clear();
        self.max_line_chars = 0;
        self.line_byte_offsets.clear();
        self.partial_line.clear();
        self.partial_line_chars = 0;
        self.stream.reset();
        self.decoded_cache.clear();
        self.bytes_loaded = 0;
        self.window_base_offset = 0;
        self.window_end_offset = 0;
        self.pending_scroll_byte = None;
        self.pending_virtual_ratio = None;
        self.suppress_edge_slide = false;
        self.binary_ascii = false;
        self.cursor.reset();
    }

    /// True when the file is seekable and exceeds `TEXT_WINDOWED_THRESHOLD`, so Text keeps
    /// O(1) RAM (`TEXT_WINDOW_BYTES`) and drives a byte-mapped `VirtualScrollbar`.
    fn is_windowed(&self) -> bool {
        self.seekable && self.total_size.is_some_and(|t| t > TEXT_WINDOWED_THRESHOLD)
    }

    fn current_top_line(&self) -> usize {
        let line_h = self.effective_line_height();
        let count = self.displayed_line_count();
        if count == 0 {
            return 0;
        }
        ((self.scroll_y / line_h).floor().max(0.0) as usize).min(count - 1)
    }

    fn current_top_byte(&self) -> u64 {
        let top_line = self.current_top_line();
        self.line_byte_offsets
            .get(top_line)
            .copied()
            .unwrap_or(self.window_base_offset)
    }

    fn virtual_scrollbar_metrics(&self) -> (f32, f32) {
        let total = self.total_size.unwrap_or(self.window_end_offset).max(1);
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };
        let line_h = self.effective_line_height();
        let visible_lines = ((vp_h / line_h).ceil() as usize).max(1);
        let count = self.displayed_line_count();
        let top_line = self.current_top_line();
        let top_byte = self
            .line_byte_offsets
            .get(top_line)
            .copied()
            .unwrap_or(self.window_base_offset);
        let bot_line = (top_line + visible_lines).min(count.saturating_sub(1));
        let bot_byte = self
            .line_byte_offsets
            .get(bot_line)
            .copied()
            .unwrap_or(self.window_end_offset);
        let visible_bytes = bot_byte.saturating_sub(top_byte).max(1);
        let max_top = total.saturating_sub(visible_bytes);
        let pos = if max_top == 0 {
            0.0
        } else {
            (top_byte as f64 / max_top as f64).clamp(0.0, 1.0) as f32
        };
        let thumb_ratio = (visible_bytes as f64 / total as f64).clamp(0.0, 1.0) as f32;
        (pos, thumb_ratio)
    }

    fn seek_window(
        &mut self,
        ctx: &PreviewContext,
        target_byte: u64,
        lead_quarters: u64,
    ) -> Task<PreviewEvent> {
        let total = self.total_size.unwrap_or(u64::MAX);
        let clamped_target = target_byte.min(total.saturating_sub(1));
        let lead = (TEXT_WINDOW_BYTES as u64 * lead_quarters) / 4;
        let mut read_start = clamped_target.saturating_sub(lead);
        if total < u64::MAX && read_start + TEXT_WINDOW_BYTES as u64 > total {
            read_start = total.saturating_sub(TEXT_WINDOW_BYTES as u64);
        }
        let bs_u64 = BLOCK_SIZE as u64;
        let aligned_start = (read_start / bs_u64) * bs_u64;
        let read_len = if clamped_target >= aligned_start + TEXT_WINDOW_BYTES as u64 {
            TEXT_WINDOW_BYTES * 2
        } else {
            TEXT_WINDOW_BYTES
        };

        // O(1) RAM fast path: reuse pre-decoded window with zero UTF-8 decoding on the UI thread.
        if let Some(cached) = self.decoded_cache.get(aligned_start)
            && clamped_target >= cached.window_base
            && (clamped_target < cached.window_end || cached.eof)
        {
            self.buffer = cached.buffer;
            self.line_ranges = cached.line_ranges;
            self.line_char_lens = cached.line_char_lens;
            self.line_byte_offsets = cached.line_byte_offsets;
            self.partial_line = cached.partial_line;
            self.partial_line_chars = cached.partial_line_chars;
            self.max_line_chars = cached.max_line_chars;
            self.window_base_offset = cached.window_base;
            self.window_end_offset = cached.window_end;
            self.bytes_loaded = cached.window_end;
            self.eof = cached.eof;
            self.cursor.clear_selection();

            let line_h = self.effective_line_height();
            let vp_h = if self.viewport_height > 0.0 {
                self.viewport_height
            } else {
                600.0
            };
            let max_scroll =
                (self.displayed_line_count() as f32 * line_h + 12.0 - vp_h).max(0.0);
            let target_line = self
                .line_byte_offsets
                .partition_point(|&b| b <= clamped_target)
                .saturating_sub(1);
            self.scroll_y = (target_line as f32 * line_h).clamp(0.0, max_scroll);
            self.cursor.cursor = TextPos {
                line: target_line.min(self.displayed_line_count().saturating_sub(1)),
                col: 0,
            };
            self.suppress_edge_slide = true;
            let x = if self.word_wrap { 0.0 } else { self.scroll_x };
            return operation::scroll_to(
                Id::from(self.scroll_id.clone()),
                AbsoluteOffset { x, y: self.scroll_y },
            );
        }

        self.loading = true;
        self.pending_scroll_byte = Some(clamped_target);
        read_and_decode_text_task(
            ctx,
            aligned_start,
            read_len,
            TextStreamState::default(),
            true,
            self.binary_ascii,
        )
    }

    fn apply_decoded_chunk(&mut self, chunk: DecodedTextChunk) -> Task<PreviewEvent> {
        self.seekable = chunk.seekable;
        self.total_size = chunk.total_size;
        self.eof = chunk.eof;
        self.binary_ascii |= chunk.binary_ascii;

        if chunk.replace_window || self.is_windowed() {
            self.buffer = chunk.completed_buf;
            self.line_ranges = chunk.completed_ranges;
            self.line_char_lens = chunk.completed_char_lens;
            self.line_byte_offsets = chunk.completed_byte_offsets;
            self.partial_line = chunk.partial_line;
            self.partial_line_chars = chunk.partial_line_chars;
            self.max_line_chars = self
                .line_char_lens
                .iter()
                .copied()
                .max()
                .unwrap_or(0)
                .max(self.partial_line_chars);
            self.stream = chunk.stream;
            self.window_base_offset = chunk.window_base;
            self.window_end_offset = chunk.window_end;
            self.bytes_loaded = chunk.window_end;
            self.cursor.clear_selection();

            if chunk.offset.is_multiple_of(BLOCK_SIZE as u64) {
                self.decoded_cache.insert(
                    chunk.offset,
                    CachedDecodedWindow {
                        buffer: self.buffer.clone(),
                        line_ranges: self.line_ranges.clone(),
                        line_char_lens: self.line_char_lens.clone(),
                        line_byte_offsets: self.line_byte_offsets.clone(),
                        partial_line: self.partial_line.clone(),
                        partial_line_chars: self.partial_line_chars,
                        max_line_chars: self.max_line_chars,
                        window_base: self.window_base_offset,
                        window_end: self.window_end_offset,
                        eof: self.eof,
                        last_used: 0,
                    },
                );
            }

            let mut tasks = Vec::new();
            let line_h = self.effective_line_height();
            let vp_h = if self.viewport_height > 0.0 {
                self.viewport_height
            } else {
                600.0
            };
            let max_scroll =
                (self.displayed_line_count() as f32 * line_h + 12.0 - vp_h).max(0.0);
            if let Some(target_byte) = self.pending_scroll_byte.take() {
                let target_line = self
                    .line_byte_offsets
                    .partition_point(|&b| b <= target_byte)
                    .saturating_sub(1);
                self.scroll_y = (target_line as f32 * line_h).clamp(0.0, max_scroll);
                self.cursor.cursor = TextPos {
                    line: target_line.min(self.displayed_line_count().saturating_sub(1)),
                    col: 0,
                };
                let x = if self.word_wrap { 0.0 } else { self.scroll_x };
                self.suppress_edge_slide = true;
                tasks.push(operation::scroll_to(
                    Id::from(self.scroll_id.clone()),
                    AbsoluteOffset { x, y: self.scroll_y },
                ));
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

        if chunk.offset == 0 {
            self.reset_content();
            self.seekable = chunk.seekable;
            self.total_size = chunk.total_size;
            self.eof = chunk.eof;
        }
        let base = self.buffer.len();
        self.buffer.push_str(&chunk.completed_buf);
        self.line_ranges.reserve(chunk.completed_ranges.len());
        for (s, e) in chunk.completed_ranges {
            self.line_ranges.push((base + s, base + e));
        }
        if let Some(&chunk_max) = chunk.completed_char_lens.iter().max() {
            self.max_line_chars = self.max_line_chars.max(chunk_max);
        }
        self.line_char_lens.extend_from_slice(&chunk.completed_char_lens);
        self.line_byte_offsets
            .extend_from_slice(&chunk.completed_byte_offsets);
        self.partial_line = chunk.partial_line;
        self.partial_line_chars = chunk.partial_line_chars;
        self.max_line_chars = self.max_line_chars.max(self.partial_line_chars);
        self.stream = chunk.stream;
        self.bytes_loaded = chunk.offset + chunk.bytes_len;
        self.window_end_offset = self.bytes_loaded;

        // Non-seekable stream RAM cap: trim oldest half of lines if exceeding 4 MiB.
        if !self.seekable && self.buffer.len() > TEXT_STREAM_MAX_RAM_BYTES && self.line_ranges.len() > 2 {
            let drop_lines = self.line_ranges.len() / 2;
            let keep_byte_start = self.line_ranges[drop_lines].0;
            let new_buf = self.buffer[keep_byte_start..].to_string();
            let mut new_ranges = Vec::with_capacity(self.line_ranges.len() - drop_lines);
            for &(s, e) in &self.line_ranges[drop_lines..] {
                new_ranges.push((s - keep_byte_start, e - keep_byte_start));
            }
            self.buffer = new_buf;
            self.line_ranges = new_ranges;
            self.line_char_lens.drain(..drop_lines);
            self.line_byte_offsets.drain(..drop_lines);
            if let Some(&first_b) = self.line_byte_offsets.first() {
                self.window_base_offset = first_b;
            }
            self.cursor.cursor.line = self.cursor.cursor.line.saturating_sub(drop_lines);
            self.cursor.clear_selection();
            let trim_px = drop_lines as f32 * self.effective_line_height();
            self.scroll_y = (self.scroll_y - trim_px).max(0.0);
            let x = if self.word_wrap { 0.0 } else { self.scroll_x };
            return operation::scroll_to(
                Id::from(self.scroll_id.clone()),
                AbsoluteOffset { x, y: self.scroll_y },
            );
        }
        Task::none()
    }

    /// Synchronous helper retained for direct `PreviewEvent::ChunkLoaded` injection in tests.
    fn append_bytes(&mut self, chunk: &[u8], eof: bool) {
        let base_file_off = self.bytes_loaded;
        let (completed_buf, completed_ranges, completed_char_lens, completed_byte_offsets) =
            self.stream.decode_chunk(chunk, base_file_off, eof);
        let base = self.buffer.len();
        self.buffer.push_str(&completed_buf);
        for (s, e) in completed_ranges {
            self.line_ranges.push((base + s, base + e));
        }
        if let Some(&chunk_max) = completed_char_lens.iter().max() {
            self.max_line_chars = self.max_line_chars.max(chunk_max);
        }
        self.line_char_lens.extend_from_slice(&completed_char_lens);
        self.line_byte_offsets
            .extend_from_slice(&completed_byte_offsets);
        self.partial_line = self.stream.partial_line.clone();
        self.partial_line_chars = self.stream.partial_line_chars;
        self.max_line_chars = self.max_line_chars.max(self.partial_line_chars);
    }

    fn start_chunk(&mut self, ctx: &PreviewContext, offset: u64) -> Task<PreviewEvent> {
        self.loading = true;
        let chunk_bytes = if offset == 0
            && ctx
                .size_bytes
                .is_some_and(|s| s > TEXT_WINDOWED_THRESHOLD)
        {
            TEXT_WINDOW_BYTES
        } else {
            (ctx.config.clamped_chunk_size_kb() as usize) * 1024
        };
        let stream = if offset == 0 {
            TextStreamState::default()
        } else {
            self.stream.clone()
        };
        let binary_hint = if offset == 0 { false } else { self.binary_ascii };
        read_and_decode_text_task(ctx, offset, chunk_bytes, stream, false, binary_hint)
    }

    fn displayed_line_count(&self) -> usize {
        self.line_ranges.len() + usize::from(!self.partial_line.is_empty())
    }

    fn line_at(&self, idx: usize) -> &str {
        if let Some(&(s, e)) = self.line_ranges.get(idx) {
            &self.buffer[s..e]
        } else {
            self.partial_line.as_str()
        }
    }

    fn line_char_len(&self, idx: usize) -> usize {
        if let Some(&len) = self.line_char_lens.get(idx) {
            len
        } else if idx == self.line_ranges.len() && !self.partial_line.is_empty() {
            self.partial_line_chars
        } else {
            0
        }
    }

    fn end_pos(&self) -> TextPos {
        let count = self.displayed_line_count();
        if count == 0 {
            TextPos::default()
        } else {
            let last = count - 1;
            TextPos {
                line: last,
                col: self.line_char_len(last),
            }
        }
    }

    fn ensure_cursor_visible(&mut self, ctx: &PreviewContext) -> Task<PreviewEvent> {
        let count = self.displayed_line_count();
        if count == 0 {
            return Task::none();
        }
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };
        let vp_w = if self.viewport_width > 0.0 {
            self.viewport_width
        } else {
            800.0
        };
        let line_h = self.effective_line_height();
        let font_size = self.effective_font_size();
        let top_pad = 6.0;
        let line_top = if self.word_wrap {
            let cpr = chars_per_row(vp_w - CONTENT_H_PADDING, font_size);
            let mut y = top_pad;
            for idx in 0..self.cursor.cursor.line {
                y += estimate_visual_rows(self.line_char_len(idx), cpr) as f32 * line_h;
            }
            let sub_row = self.cursor.cursor.col / cpr.max(1);
            y + sub_row as f32 * line_h
        } else {
            top_pad + self.cursor.cursor.line as f32 * line_h
        };
        let line_bottom = line_top + line_h;

        let mut new_y = self.scroll_y;
        if line_top < new_y {
            new_y = (line_top - top_pad).max(0.0);
        } else if line_bottom > new_y + vp_h {
            new_y = (line_bottom - vp_h + top_pad).max(0.0);
        }

        let mut new_x = if self.word_wrap { 0.0 } else { self.scroll_x };
        if !self.word_wrap {
            let char_w = font_size * MONO_CHAR_WIDTH_RATIO;
            let caret_x = 10.0 + self.cursor.cursor.col as f32 * char_w;
            if caret_x < new_x + 10.0 {
                new_x = (caret_x - 20.0).max(0.0);
            } else if caret_x > new_x + vp_w - 20.0 {
                new_x = (caret_x - vp_w + 30.0).max(0.0);
            }
            let max_scroll_x = (self.content_width - vp_w).max(0.0);
            if max_scroll_x > 0.0 {
                new_x = new_x.min(max_scroll_x);
            }
        }

        self.scroll_x = new_x;
        self.scroll_y = new_y;
        let scroll_task = operation::scroll_to(
            Id::from(self.scroll_id.clone()),
            AbsoluteOffset { x: new_x, y: new_y },
        );

        let near_bottom = self.cursor.cursor.line + 40 >= count;
        if near_bottom && !self.loading && !self.eof {
            return Task::batch([scroll_task, self.start_chunk(ctx, self.bytes_loaded)]);
        }
        scroll_task
    }

    fn toggle_word_wrap(&mut self) -> Task<PreviewEvent> {
        self.word_wrap = !self.word_wrap;
        self.scroll_x = 0.0;
        operation::scroll_to(
            Id::from(self.scroll_id.clone()),
            AbsoluteOffset {
                x: 0.0,
                y: self.scroll_y,
            },
        )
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
        let approx_h = self.displayed_line_count() as f32 * self.effective_line_height();
        if approx_h < vp_h * 1.5 {
            return self.start_chunk(ctx, self.bytes_loaded);
        }
        Task::none()
    }
}

struct TextLineWidget<'a> {
    line_idx: usize,
    content: &'a str,
    char_len: usize,
    content_hash: u64,
    font: Font,
    font_size: f32,
    line_height: f32,
    wrapping: text::Wrapping,
    min_width: f32,
    palette: AppPalette,
    cursor_col: Option<usize>,
    sel_range: Option<(usize, usize)>,
    is_current_line: bool,
    dragging: bool,
    modifiers: Modifiers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LineOverlayKey {
    content_hash: u64,
    sel_range: Option<(usize, usize)>,
    cursor_col: Option<usize>,
    bounds_w_bits: u32,
    bounds_h_bits: u32,
}

#[derive(Default)]
struct TextLineState {
    paragraph: adv_text::paragraph::Plain<<iced::Renderer as adv_text::Renderer>::Paragraph>,
    min_text_width: f32,
    overlay_key: Option<LineOverlayKey>,
    sel_rects: Vec<Rectangle>,
    caret_offset: Option<Point>,
    last_click: Option<(Instant, Point, u8)>,
}

fn hash_str(s: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

impl TextLineState {
    fn ensure_overlays(&mut self, widget: &TextLineWidget<'_>, laid_out_size: Size) {
        let key = LineOverlayKey {
            content_hash: widget.content_hash,
            sel_range: widget.sel_range,
            cursor_col: widget.cursor_col,
            bounds_w_bits: laid_out_size.width.to_bits(),
            bounds_h_bits: laid_out_size.height.to_bits(),
        };
        if self.overlay_key == Some(key) {
            return;
        }
        self.overlay_key = Some(key);
        self.sel_rects.clear();
        self.caret_offset = None;

        if let Some((sel_start, sel_end)) = widget.sel_range {
            if widget.content.is_empty() {
                self.sel_rects.push(Rectangle::new(
                    Point::ORIGIN,
                    Size::new(6.0, widget.line_height),
                ));
            } else if sel_start < sel_end {
                let sb = char_idx_to_byte_idx(widget.content, sel_start);
                let eb = char_idx_to_byte_idx(widget.content, sel_end);
                let spans = [
                    adv_text::Span::new(&widget.content[..sb]),
                    adv_text::Span::new(&widget.content[sb..eb]),
                    adv_text::Span::new(&widget.content[eb..]),
                ];
                let p = <iced::Renderer as adv_text::Renderer>::Paragraph::with_spans::<()>(
                    AdvText {
                        content: &spans,
                        bounds: laid_out_size,
                        size: widget.font_size.into(),
                        line_height: adv_text::LineHeight::Absolute(widget.line_height.into()),
                        font: widget.font,
                        align_x: adv_text::Alignment::Default,
                        align_y: Vertical::Top,
                        shaping: adv_text::Shaping::Auto,
                        wrapping: widget.wrapping,
                    },
                );
                self.sel_rects.extend(p.span_bounds(1));
            }
        }

        if let Some(col) = widget.cursor_col {
            let offset = if widget.content.is_empty() {
                Point::ORIGIN
            } else {
                let byte_idx = char_idx_to_byte_idx(widget.content, col);
                let raw = self.paragraph.raw();
                if let Some(pt) = raw.grapheme_position(0, byte_idx) {
                    pt
                } else {
                    let spans = [
                        adv_text::Span::new(&widget.content[..byte_idx]),
                        adv_text::Span::new(&widget.content[byte_idx..]),
                    ];
                    let p = <iced::Renderer as adv_text::Renderer>::Paragraph::with_spans::<()>(
                        AdvText {
                            content: &spans,
                            bounds: laid_out_size,
                            size: widget.font_size.into(),
                            line_height: adv_text::LineHeight::Absolute(widget.line_height.into()),
                            font: widget.font,
                            align_x: adv_text::Alignment::Default,
                            align_y: Vertical::Top,
                            shaping: adv_text::Shaping::Auto,
                            wrapping: widget.wrapping,
                        },
                    );
                    if let Some(last) = p.span_bounds(0).last() {
                        Point::new(last.x + last.width, last.y)
                    } else if let Some(first) = p.span_bounds(1).first() {
                        Point::new(first.x, first.y)
                    } else {
                        Point::new(self.min_text_width, 0.0)
                    }
                }
            };
            self.caret_offset = Some(offset);
        }
    }
}

impl Widget<PreviewEvent, iced::Theme, iced::Renderer> for TextLineWidget<'_> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<TextLineState>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(TextLineState::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(
            if matches!(self.wrapping, text::Wrapping::None) {
                Length::Shrink
            } else {
                Length::Fill
            },
            Length::Shrink,
        )
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let state = tree.state.downcast_mut::<TextLineState>();
        let display = if self.content.is_empty() {
            " "
        } else {
            self.content
        };
        let unwrapped = matches!(self.wrapping, text::Wrapping::None);
        let bounds = if unwrapped {
            Size::new(f32::INFINITY, self.line_height)
        } else {
            Size::new(limits.max().width, f32::INFINITY)
        };
        let shaping = if display.is_ascii() {
            adv_text::Shaping::Basic
        } else {
            adv_text::Shaping::Auto
        };
        state.paragraph.update(AdvText {
            content: display,
            bounds,
            size: self.font_size.into(),
            line_height: adv_text::LineHeight::Absolute(self.line_height.into()),
            font: self.font,
            align_x: adv_text::Alignment::Default,
            align_y: Vertical::Top,
            shaping,
            wrapping: self.wrapping,
        });
        let min = state.paragraph.min_bounds();
        state.min_text_width = min.width;
        let width = if unwrapped {
            min.width.max(self.min_width).max(1.0)
        } else {
            limits.max().width
        };
        let height = min.height.max(self.line_height);
        let laid_out = Size::new(width, height);
        state.ensure_overlays(self, laid_out);
        layout::Node::new(laid_out)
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
        let state = tree.state.downcast_mut::<TextLineState>();
        let unwrapped = matches!(self.wrapping, text::Wrapping::None);
        let text_width = state.min_text_width;
        let hit_col = |raw: &<iced::Renderer as adv_text::Renderer>::Paragraph, pos: Point| -> usize {
            if self.content.is_empty() {
                return 0;
            }
            let local = Point::new(pos.x - bounds.x, pos.y - bounds.y);
            if local.x <= 0.0 && (unwrapped || local.y <= self.line_height) {
                return 0;
            }
            if unwrapped && local.x >= text_width {
                return self.char_len;
            }
            match raw.hit_test(local) {
                Some(hit) => byte_idx_to_char_idx(self.content, hit.cursor()),
                None => {
                    if local.y < 0.0 || local.x <= 0.0 {
                        0
                    } else {
                        self.char_len
                    }
                }
            }
        };

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position_over(bounds) {
                    let now = Instant::now();
                    let clicks = if let Some((prev_t, prev_pos, prev_count)) = state.last_click
                        && now.duration_since(prev_t) <= MULTI_CLICK_WINDOW
                        && {
                            let dx = pos.x - prev_pos.x;
                            let dy = pos.y - prev_pos.y;
                            dx * dx + dy * dy <= MULTI_CLICK_MAX_DIST_SQ
                        } {
                        if prev_count >= 3 { 1 } else { prev_count + 1 }
                    } else {
                        1
                    };
                    state.last_click = Some((now, pos, clicks));

                    let col = hit_col(state.paragraph.raw(), pos);
                    if clicks >= 2 && self.modifiers.is_empty() {
                        shell.publish(PreviewEvent::TextCursorMultiClick {
                            line: self.line_idx,
                            col,
                            clicks,
                        });
                        shell.capture_event();
                        return;
                    }
                    shell.publish(PreviewEvent::TextCursorPress {
                        line: self.line_idx,
                        col,
                        extend: self.modifiers.shift(),
                    });
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                // Match on vertical band during drag so dragging right of shorter lines
                // continues selecting through the end of every traversed line.
                if self.dragging
                    && position.y >= bounds.y
                    && position.y < bounds.y + bounds.height
                {
                    let col = if position.x <= bounds.x {
                        0
                    } else if unwrapped && position.x >= bounds.x + text_width {
                        self.char_len
                    } else {
                        hit_col(state.paragraph.raw(), *position)
                    };
                    shell.publish(PreviewEvent::TextCursorDrag {
                        line: self.line_idx,
                        col,
                    });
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
        _tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Text
        } else {
            mouse::Interaction::default()
        }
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
        if !bounds.intersects(viewport) {
            return;
        }
        let state = tree.state.downcast_ref::<TextLineState>();
        use iced::advanced::Renderer as _;

        if self.is_current_line {
            renderer.fill_quad(
                Quad {
                    bounds,
                    border: Border::default(),
                    shadow: Shadow::default(),
                    snap: true,
                },
                Background::Color(to_color(self.palette.accent).scale_alpha(0.08)),
            );
        }

        if !state.sel_rects.is_empty() {
            let sel_color =
                Background::Color(to_color(self.palette.selection_bg).scale_alpha(0.5));
            for rect in &state.sel_rects {
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(
                            Point::new(bounds.x + rect.x, bounds.y + rect.y),
                            rect.size(),
                        ),
                        border: Border::default(),
                        shadow: Shadow::default(),
                        snap: true,
                    },
                    sel_color,
                );
            }
        }

        adv_text::Renderer::fill_paragraph(
            renderer,
            state.paragraph.raw(),
            bounds.position(),
            to_color(self.palette.view_fg),
            *viewport,
        );

        if let Some(offset) = state.caret_offset {
            renderer.fill_quad(
                Quad {
                    bounds: Rectangle::new(
                        Point::new(bounds.x + offset.x, bounds.y + offset.y),
                        Size::new(2.0, self.line_height),
                    ),
                    border: Border::default(),
                    shadow: Shadow::default(),
                    snap: true,
                },
                Background::Color(to_color(self.palette.accent)),
            );
        }
    }
}

impl<'a> From<TextLineWidget<'a>> for Element<'a, PreviewEvent> {
    fn from(widget: TextLineWidget<'a>) -> Self {
        Element::new(widget)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct TextLineCacheKey {
    line_idx: usize,
    content_hash: u64,
    font_size_bits: u32,
    line_height_bits: u32,
    font: Font,
}

type TextLineOverlayKey = (Option<(usize, usize)>, Option<usize>);

struct CachedTextLine {
    paragraph: adv_text::paragraph::Plain<<iced::Renderer as adv_text::Renderer>::Paragraph>,
    min_text_width: f32,
    last_used: u64,
    overlay_key: Option<TextLineOverlayKey>,
    sel_rects: Vec<Rectangle>,
    caret_offset: Option<Point>,
}

#[derive(Default)]
struct TextLineCache {
    entries: HashMap<TextLineCacheKey, CachedTextLine>,
    clock: u64,
    max_seen_width: f32,
    measured_font: Option<(Font, u32)>,
}

impl TextLineCache {
    fn get_or_shape_mut(
        &mut self,
        line_idx: usize,
        content: &str,
        font: Font,
        font_size: f32,
        line_height: f32,
    ) -> &mut CachedTextLine {
        let font_key = (font, font_size.to_bits());
        if self.measured_font != Some(font_key) {
            self.measured_font = Some(font_key);
            self.max_seen_width = 0.0;
        }
        let key = TextLineCacheKey {
            line_idx,
            content_hash: hash_str(content),
            font_size_bits: font_size.to_bits(),
            line_height_bits: line_height.to_bits(),
            font,
        };
        self.clock = self.clock.wrapping_add(1);
        let tick = self.clock;
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_used = tick;
            return self.entries.get_mut(&key).expect("just verified key");
        }
        let display = if content.is_empty() { " " } else { content };
        let shaping = if display.is_ascii() {
            adv_text::Shaping::Basic
        } else {
            adv_text::Shaping::Auto
        };
        let mut paragraph = adv_text::paragraph::Plain::default();
        paragraph.update(AdvText {
            content: display,
            bounds: Size::new(f32::INFINITY, line_height),
            size: font_size.into(),
            line_height: adv_text::LineHeight::Absolute(line_height.into()),
            font,
            align_x: adv_text::Alignment::Default,
            align_y: Vertical::Top,
            shaping,
            wrapping: text::Wrapping::None,
        });
        let min_text_width = paragraph.min_bounds().width;
        if min_text_width > self.max_seen_width {
            self.max_seen_width = min_text_width;
        }
        if self.entries.len() >= TEXT_PARAGRAPH_CACHE_CAP
            && let Some((&evict_key, _)) = self.entries.iter().min_by_key(|(_, e)| e.last_used)
        {
            self.entries.remove(&evict_key);
        }
        self.entries.insert(
            key,
            CachedTextLine {
                paragraph,
                min_text_width,
                last_used: tick,
                overlay_key: None,
                sel_rects: Vec::new(),
                caret_offset: None,
            },
        );
        self.entries.get_mut(&key).expect("just inserted key")
    }
}

fn ensure_cached_line_overlays(
    entry: &mut CachedTextLine,
    content: &str,
    font: Font,
    font_size: f32,
    line_height: f32,
    sel_range: Option<(usize, usize)>,
    cursor_col: Option<usize>,
) {
    let key = (sel_range, cursor_col);
    if entry.overlay_key == Some(key) {
        return;
    }
    entry.overlay_key = Some(key);
    entry.sel_rects.clear();
    entry.caret_offset = None;

    let bounds = Size::new(f32::INFINITY, line_height);
    if let Some((sel_start, sel_end)) = sel_range {
        if content.is_empty() {
            entry.sel_rects.push(Rectangle::new(
                Point::ORIGIN,
                Size::new(6.0, line_height),
            ));
        } else if sel_start < sel_end {
            let sb = char_idx_to_byte_idx(content, sel_start);
            let eb = char_idx_to_byte_idx(content, sel_end);
            let spans = [
                adv_text::Span::new(&content[..sb]),
                adv_text::Span::new(&content[sb..eb]),
                adv_text::Span::new(&content[eb..]),
            ];
            let p = <iced::Renderer as adv_text::Renderer>::Paragraph::with_spans::<()>(AdvText {
                content: &spans,
                bounds,
                size: font_size.into(),
                line_height: adv_text::LineHeight::Absolute(line_height.into()),
                font,
                align_x: adv_text::Alignment::Default,
                align_y: Vertical::Top,
                shaping: adv_text::Shaping::Auto,
                wrapping: text::Wrapping::None,
            });
            entry.sel_rects.extend(p.span_bounds(1));
        }
    }

    if let Some(col) = cursor_col {
        let offset = if content.is_empty() {
            Point::ORIGIN
        } else {
            let byte_idx = char_idx_to_byte_idx(content, col);
            let raw = entry.paragraph.raw();
            if let Some(pt) = raw.grapheme_position(0, byte_idx) {
                pt
            } else {
                let spans = [
                    adv_text::Span::new(&content[..byte_idx]),
                    adv_text::Span::new(&content[byte_idx..]),
                ];
                let p =
                    <iced::Renderer as adv_text::Renderer>::Paragraph::with_spans::<()>(AdvText {
                        content: &spans,
                        bounds,
                        size: font_size.into(),
                        line_height: adv_text::LineHeight::Absolute(line_height.into()),
                        font,
                        align_x: adv_text::Alignment::Default,
                        align_y: Vertical::Top,
                        shaping: adv_text::Shaping::Auto,
                        wrapping: text::Wrapping::None,
                    });
                if let Some(last) = p.span_bounds(0).last() {
                    Point::new(last.x + last.width, last.y)
                } else if let Some(first) = p.span_bounds(1).first() {
                    Point::new(first.x, first.y)
                } else {
                    Point::new(entry.min_text_width, 0.0)
                }
            }
        };
        entry.caret_offset = Some(offset);
    }
}

/// Single-widget virtualized plain-text viewport for unwrapped mode.
///
/// Replaces per-line `column![]` children so Iced's positional widget tree never thrashes
/// `cosmic-text` paragraph caches on scroll: only newly revealed lines are shaped.
struct VirtualTextViewport<'a> {
    inst: &'a TextInstance,
    font: Font,
    font_size: f32,
    line_height: f32,
    min_width: f32,
    palette: AppPalette,
}

#[derive(Default)]
struct VirtualTextViewportState {
    cache: RefCell<TextLineCache>,
    last_click: Option<(Instant, Point, u8)>,
}

impl VirtualTextViewport<'_> {
    fn hit_test_pos(
        &self,
        cache: &mut TextLineCache,
        bounds: Rectangle,
        pos: Point,
    ) -> Option<(usize, usize)> {
        let total = self.inst.displayed_line_count();
        if total == 0 {
            return None;
        }
        let rel_y = pos.y - bounds.y - TEXT_PAD_Y;
        let line_idx = if rel_y <= 0.0 {
            0
        } else {
            ((rel_y / self.line_height).floor() as usize).min(total - 1)
        };
        let content = self.inst.line_at(line_idx);
        let char_len = self.inst.line_char_len(line_idx);
        if content.is_empty() {
            return Some((line_idx, 0));
        }
        let local_x = pos.x - (bounds.x + TEXT_PAD_X);
        if local_x <= 0.0 {
            return Some((line_idx, 0));
        }
        let entry = cache.get_or_shape_mut(
            line_idx,
            content,
            self.font,
            self.font_size,
            self.line_height,
        );
        if local_x >= entry.min_text_width {
            return Some((line_idx, char_len));
        }
        let local = Point::new(
            local_x,
            (pos.y - (bounds.y + TEXT_PAD_Y + line_idx as f32 * self.line_height))
                .clamp(0.0, self.line_height),
        );
        let col = match entry.paragraph.raw().hit_test(local) {
            Some(hit) => byte_idx_to_char_idx(content, hit.cursor()),
            None => char_len,
        };
        Some((line_idx, col))
    }
}

impl Widget<PreviewEvent, iced::Theme, iced::Renderer> for VirtualTextViewport<'_> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<VirtualTextViewportState>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(VirtualTextViewportState::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        _renderer: &iced::Renderer,
        _limits: &layout::Limits,
    ) -> layout::Node {
        let state = tree.state.downcast_ref::<VirtualTextViewportState>();
        let cache = state.cache.borrow();
        let total_lines = self.inst.displayed_line_count();
        let char_w = self.font_size * MONO_CHAR_WIDTH_RATIO;
        let est_w = self.inst.max_line_chars as f32 * char_w + 16.0;
        let width = (est_w.max(cache.max_seen_width).max(self.min_width)) + TEXT_PAD_X * 2.0;
        let height = (total_lines as f32 * self.line_height).max(self.line_height) + TEXT_PAD_Y * 2.0;
        layout::Node::new(Size::new(width.max(1.0), height.max(1.0)))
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
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let state = tree.state.downcast_mut::<VirtualTextViewportState>();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position_over(*viewport)
                    && bounds.contains(pos)
                {
                    let now = Instant::now();
                    let clicks = if let Some((prev_t, prev_pos, prev_count)) = state.last_click
                        && now.duration_since(prev_t) <= MULTI_CLICK_WINDOW
                        && {
                            let dx = pos.x - prev_pos.x;
                            let dy = pos.y - prev_pos.y;
                            dx * dx + dy * dy <= MULTI_CLICK_MAX_DIST_SQ
                        } {
                        if prev_count >= 3 { 1 } else { prev_count + 1 }
                    } else {
                        1
                    };
                    state.last_click = Some((now, pos, clicks));

                    let mut cache = state.cache.borrow_mut();
                    if let Some((line, col)) = self.hit_test_pos(&mut cache, bounds, pos) {
                        if clicks >= 2 && self.inst.cursor.modifiers.is_empty() {
                            shell.publish(PreviewEvent::TextCursorMultiClick { line, col, clicks });
                            shell.capture_event();
                            return;
                        }
                        shell.publish(PreviewEvent::TextCursorPress {
                            line,
                            col,
                            extend: self.inst.cursor.modifiers.shift(),
                        });
                        shell.capture_event();
                    }
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) if self.inst.cursor.dragging => {
                let mut cache = state.cache.borrow_mut();
                if let Some((line, col)) = self.hit_test_pos(&mut cache, bounds, *position) {
                    shell.publish(PreviewEvent::TextCursorDrag { line, col });
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if self.inst.cursor.dragging =>
            {
                shell.publish(PreviewEvent::CursorDragEnd);
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(*viewport) && cursor.is_over(layout.bounds()) {
            mouse::Interaction::Text
        } else {
            mouse::Interaction::default()
        }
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
        if !bounds.intersects(viewport) {
            return;
        }
        let total_lines = self.inst.displayed_line_count();
        if total_lines == 0 {
            return;
        }
        let rel_top = (viewport.y - bounds.y - TEXT_PAD_Y).max(0.0);
        let rel_bot = (viewport.y + viewport.height - bounds.y - TEXT_PAD_Y).max(0.0);
        let first = (rel_top / self.line_height).floor() as usize;
        let last = ((rel_bot / self.line_height).ceil() as usize + 1).min(total_lines);
        if first >= last {
            return;
        }

        let state = tree.state.downcast_ref::<VirtualTextViewportState>();
        let mut cache = state.cache.borrow_mut();
        use iced::advanced::Renderer as _;

        let fg = to_color(self.palette.view_fg);
        let cur_bg = Background::Color(to_color(self.palette.accent).scale_alpha(0.08));
        let sel_bg = Background::Color(to_color(self.palette.selection_bg).scale_alpha(0.5));
        let caret_bg = Background::Color(to_color(self.palette.accent));
        let row_x = bounds.x + TEXT_PAD_X;
        let row_w = (bounds.width - TEXT_PAD_X * 2.0).max(1.0);

        for idx in first..last {
            let row_y = bounds.y + TEXT_PAD_Y + idx as f32 * self.line_height;
            let content = self.inst.line_at(idx);
            let char_len = self.inst.line_char_len(idx);
            let is_current = idx == self.inst.cursor.cursor.line;
            let cursor_col = is_current.then_some(self.inst.cursor.cursor.col);
            let sel_range = self.inst.cursor.selection_char_range_for_line(idx, char_len);

            if is_current {
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(
                            Point::new(row_x, row_y),
                            Size::new(row_w, self.line_height),
                        ),
                        border: Border::default(),
                        shadow: Shadow::default(),
                        snap: true,
                    },
                    cur_bg,
                );
            }

            let entry = cache.get_or_shape_mut(
                idx,
                content,
                self.font,
                self.font_size,
                self.line_height,
            );
            if sel_range.is_some() || cursor_col.is_some() {
                ensure_cached_line_overlays(
                    entry,
                    content,
                    self.font,
                    self.font_size,
                    self.line_height,
                    sel_range,
                    cursor_col,
                );
            }

            if sel_range.is_some() {
                for rect in &entry.sel_rects {
                    renderer.fill_quad(
                        Quad {
                            bounds: Rectangle::new(
                                Point::new(row_x + rect.x, row_y + rect.y),
                                rect.size(),
                            ),
                            border: Border::default(),
                            shadow: Shadow::default(),
                            snap: true,
                        },
                        sel_bg,
                    );
                }
            }

            adv_text::Renderer::fill_paragraph(
                renderer,
                entry.paragraph.raw(),
                Point::new(row_x, row_y),
                fg,
                *viewport,
            );

            if cursor_col.is_some()
                && let Some(offset) = entry.caret_offset
            {
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(
                            Point::new(row_x + offset.x, row_y + offset.y),
                            Size::new(2.0, self.line_height),
                        ),
                        border: Border::default(),
                        shadow: Shadow::default(),
                        snap: true,
                    },
                    caret_bg,
                );
            }
        }
    }
}

impl<'a> From<VirtualTextViewport<'a>> for Element<'a, PreviewEvent> {
    fn from(widget: VirtualTextViewport<'a>) -> Self {
        Element::new(widget)
    }
}

impl PreviewInstance for TextInstance {
    fn start(&mut self, ctx: &PreviewContext) -> Task<PreviewEvent> {
        self.scroll_id = ctx.scroll_id.clone();
        self.error = None;
        self.eof = false;
        self.content_height = 0.0;
        self.reset_content();
        self.start_chunk(ctx, 0)
    }

    fn set_modifiers(&mut self, modifiers: Modifiers) {
        self.cursor.modifiers = modifiers;
    }

    fn has_selection(&self) -> bool {
        self.cursor.has_selection()
    }

    fn clear_selection(&mut self) {
        self.cursor.clear_selection();
    }

    fn update(&mut self, ctx: &PreviewContext, event: PreviewEvent) -> Task<PreviewEvent> {
        match event {
            PreviewEvent::Opaque {
                generation,
                payload,
            } if generation == ctx.generation => {
                self.loading = false;
                let maybe = payload
                    .downcast_ref::<Mutex<Option<DecodedTextChunk>>>()
                    .and_then(|m| m.lock().ok().and_then(|mut g| g.take()));
                if let Some(chunk) = maybe {
                    let apply_task = self.apply_decoded_chunk(chunk);
                    let fill_task = self.maybe_autofill_viewport(ctx);
                    return Task::batch([apply_task, fill_task]);
                }
                Task::none()
            }
            PreviewEvent::ChunkLoaded {
                generation,
                offset,
                bytes,
                total_size,
                eof,
                ..
            } if generation == ctx.generation => {
                self.loading = false;
                if offset == 0 {
                    self.reset_content();
                }
                self.bytes_loaded = offset + bytes.len() as u64;
                self.total_size = total_size;
                self.eof = eof;
                self.append_bytes(&bytes, eof);
                Task::none()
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
                self.start_chunk(ctx, self.bytes_loaded)
            }
            PreviewEvent::ToggleWordWrap => self.toggle_word_wrap(),
            PreviewEvent::TextCursorPress { line, col, extend } => {
                let count = self.displayed_line_count();
                let lens = &self.line_char_lens;
                let partial_len = self.partial_line_chars;
                let has_partial = !self.partial_line.is_empty();
                self.cursor.press(line, col, extend, count, |i| {
                    if let Some(&l) = lens.get(i) {
                        l
                    } else if has_partial && i == lens.len() {
                        partial_len
                    } else {
                        0
                    }
                });
                Task::none()
            }
            PreviewEvent::TextCursorMultiClick { line, col, clicks } => {
                let count = self.displayed_line_count();
                let line_text = self.line_at(line).to_string();
                self.cursor
                    .select_multi_click(line, col, clicks, count, &line_text);
                Task::none()
            }
            PreviewEvent::TextCursorDrag { line, col } => {
                let count = self.displayed_line_count();
                let lens = &self.line_char_lens;
                let partial_len = self.partial_line_chars;
                let has_partial = !self.partial_line.is_empty();
                self.cursor.drag(line, col, count, |i| {
                    if let Some(&l) = lens.get(i) {
                        l
                    } else if has_partial && i == lens.len() {
                        partial_len
                    } else {
                        0
                    }
                });
                Task::none()
            }
            PreviewEvent::CursorDragEnd => {
                self.cursor.drag_end();
                Task::none()
            }
            PreviewEvent::Scrolled(vp) => {
                self.scroll_x = vp.absolute_offset().x;
                self.scroll_y = vp.absolute_offset().y;
                self.viewport_width = vp.bounds().width;
                self.viewport_height = vp.bounds().height;
                self.content_width = vp.content_bounds().width;
                self.content_height = vp.content_bounds().height;
                if self.is_windowed() {
                    if self.suppress_edge_slide {
                        self.suppress_edge_slide = false;
                        return Task::none();
                    }
                    if !self.loading && self.content_height > self.viewport_height * 1.5 {
                        let near_bottom =
                            self.scroll_y + self.viewport_height >= self.content_height * 0.90;
                        let near_top = self.scroll_y <= self.content_height * 0.10;
                        if near_bottom && !self.eof {
                            let top_byte = self.current_top_byte();
                            return self.seek_window(ctx, top_byte, 1);
                        } else if near_top && self.window_base_offset > 0 {
                            let top_byte = self.current_top_byte();
                            return self.seek_window(ctx, top_byte, 3);
                        }
                    }
                    return Task::none();
                }
                let content_h = self.content_height;
                let near_bottom =
                    content_h > 0.0 && self.scroll_y + self.viewport_height >= content_h * 0.85;
                if near_bottom && !self.loading && !self.eof {
                    return self.start_chunk(ctx, self.bytes_loaded);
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
                let line_h = self.effective_line_height();
                let vp_h = if self.viewport_height > 0.0 {
                    self.viewport_height
                } else {
                    600.0
                };
                let target_byte = (ratio.clamp(0.0, 1.0) as f64 * total.saturating_sub(1) as f64)
                    .round() as u64;
                if target_byte >= self.window_base_offset
                    && (target_byte < self.window_end_offset || self.eof)
                {
                    let target_line = self
                        .line_byte_offsets
                        .partition_point(|&b| b <= target_byte)
                        .saturating_sub(1);
                    let max_scroll =
                        (self.displayed_line_count() as f32 * line_h + 12.0 - vp_h).max(0.0);
                    self.scroll_y = (target_line as f32 * line_h).clamp(0.0, max_scroll);
                    self.suppress_edge_slide = true;
                    let x = if self.word_wrap { 0.0 } else { self.scroll_x };
                    return operation::scroll_to(
                        Id::from(self.scroll_id.clone()),
                        AbsoluteOffset { x, y: self.scroll_y },
                    );
                }
                if self.loading {
                    self.pending_virtual_ratio = Some(ratio);
                    return Task::none();
                }
                self.seek_window(ctx, target_byte, 1)
            }
            _ => Task::none(),
        }
    }

    fn scroll_by(&mut self, ctx: &PreviewContext, delta_y: f32) -> Task<PreviewEvent> {
        let total_lines = self.displayed_line_count();
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };
        let estimated_h = total_lines as f32 * self.effective_line_height() + 12.0;
        let effective_h = self.content_height.max(estimated_h);
        let max_scroll = (effective_h - vp_h).max(0.0);
        let new_y = (self.scroll_y + delta_y).clamp(0.0, max_scroll);
        self.scroll_y = new_y;
        let x = if self.word_wrap { 0.0 } else { self.scroll_x };
        let scroll_task = operation::scroll_to(
            Id::from(self.scroll_id.clone()),
            AbsoluteOffset { x, y: new_y },
        );
        if self.is_windowed() {
            if !self.loading && max_scroll > 0.0 {
                if new_y >= max_scroll * 0.90 && !self.eof {
                    let top_byte = self.current_top_byte();
                    return Task::batch([scroll_task, self.seek_window(ctx, top_byte, 1)]);
                }
                if new_y <= max_scroll * 0.10 && self.window_base_offset > 0 {
                    let top_byte = self.current_top_byte();
                    return Task::batch([scroll_task, self.seek_window(ctx, top_byte, 3)]);
                }
            }
            return scroll_task;
        }
        let near_bottom = max_scroll > 0.0 && new_y >= max_scroll * 0.85;
        if near_bottom && !self.loading && !self.eof {
            return Task::batch([scroll_task, self.start_chunk(ctx, self.bytes_loaded)]);
        }
        scroll_task
    }

    fn handle_key(
        &mut self,
        ctx: &PreviewContext,
        key: &Key,
        modifiers: Modifiers,
    ) -> (bool, Task<PreviewEvent>) {
        let primary = primary_modifier();
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };
        let page_lines = ((vp_h / self.effective_line_height()).floor() as isize)
            .saturating_sub(2)
            .max(1);
        let count = self.displayed_line_count();
        let lens = &self.line_char_lens;
        let partial_len = self.partial_line_chars;
        let has_partial = !self.partial_line.is_empty();
        let len_at = |i: usize| {
            if let Some(&l) = lens.get(i) {
                l
            } else if has_partial && i == lens.len() {
                partial_len
            } else {
                0
            }
        };

        if modifiers.is_empty() {
            match key {
                Key::Named(Named::Escape) => {
                    if self.cursor.has_selection() {
                        self.cursor.clear_selection();
                        return (true, Task::none());
                    }
                    return (false, Task::none());
                }
                Key::Named(Named::ArrowLeft) => {
                    self.cursor.step_left(false, count, len_at);
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::ArrowRight) => {
                    self.cursor.step_right(false, count, len_at);
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::ArrowUp) => {
                    self.cursor.step_vertical(-1, false, count, len_at);
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::ArrowDown) => {
                    self.cursor.step_vertical(1, false, count, len_at);
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::PageUp) => {
                    self.cursor.step_vertical(-page_lines, false, count, len_at);
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::PageDown) => {
                    self.cursor.step_vertical(page_lines, false, count, len_at);
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::Home) => {
                    self.cursor.preferred_col = None;
                    let line = self.cursor.cursor.line;
                    self.cursor
                        .move_to(TextPos { line, col: 0 }, false, count, len_at);
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::End) => {
                    self.cursor.preferred_col = None;
                    let line = self.cursor.cursor.line;
                    let col = len_at(line);
                    self.cursor
                        .move_to(TextPos { line, col }, false, count, len_at);
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Character(c) if c.eq_ignore_ascii_case("w") => {
                    return (true, self.toggle_word_wrap());
                }
                _ => return (false, Task::none()),
            }
        }

        if modifiers == Modifiers::SHIFT {
            match key {
                Key::Named(Named::ArrowLeft) => {
                    self.cursor.step_left(true, count, len_at);
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::ArrowRight) => {
                    self.cursor.step_right(true, count, len_at);
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::ArrowUp) => {
                    self.cursor.step_vertical(-1, true, count, len_at);
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::ArrowDown) => {
                    self.cursor.step_vertical(1, true, count, len_at);
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::PageUp) => {
                    self.cursor.step_vertical(-page_lines, true, count, len_at);
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::PageDown) => {
                    self.cursor.step_vertical(page_lines, true, count, len_at);
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::Home) => {
                    self.cursor.preferred_col = None;
                    let line = self.cursor.cursor.line;
                    self.cursor
                        .move_to(TextPos { line, col: 0 }, true, count, len_at);
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::End) => {
                    self.cursor.preferred_col = None;
                    let line = self.cursor.cursor.line;
                    let col = len_at(line);
                    self.cursor
                        .move_to(TextPos { line, col }, true, count, len_at);
                    return (true, self.ensure_cursor_visible(ctx));
                }
                _ => return (false, Task::none()),
            }
        }

        if modifiers == primary || modifiers == Modifiers::CTRL {
            match key {
                Key::Named(Named::Home) => {
                    self.cursor.preferred_col = None;
                    self.cursor
                        .move_to(TextPos::default(), false, count, len_at);
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::End) => {
                    self.cursor.preferred_col = None;
                    let end = self.end_pos();
                    let lens = &self.line_char_lens;
                    let partial_len = self.partial_line_chars;
                    let has_partial = !self.partial_line.is_empty();
                    self.cursor.move_to(end, false, count, |i| {
                        if let Some(&l) = lens.get(i) {
                            l
                        } else if has_partial && i == lens.len() {
                            partial_len
                        } else {
                            0
                        }
                    });
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::ArrowLeft) => {
                    let cur = self.line_at(self.cursor.cursor.line).to_string();
                    let lens = &self.line_char_lens;
                    let partial_len = self.partial_line_chars;
                    let has_partial = !self.partial_line.is_empty();
                    self.cursor.step_word_left(false, count, &cur, |i| {
                        if let Some(&l) = lens.get(i) {
                            l
                        } else if has_partial && i == lens.len() {
                            partial_len
                        } else {
                            0
                        }
                    });
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::ArrowRight) => {
                    let cur = self.line_at(self.cursor.cursor.line).to_string();
                    let lens = &self.line_char_lens;
                    let partial_len = self.partial_line_chars;
                    let has_partial = !self.partial_line.is_empty();
                    self.cursor.step_word_right(false, count, &cur, |i| {
                        if let Some(&l) = lens.get(i) {
                            l
                        } else if has_partial && i == lens.len() {
                            partial_len
                        } else {
                            0
                        }
                    });
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Character(c) if c.eq_ignore_ascii_case("a") && modifiers == primary => {
                    self.cursor.select_all(count, len_at);
                    return (true, Task::none());
                }
                Key::Character(c) if c.eq_ignore_ascii_case("c") && modifiers == primary => {
                    if let Some(selected) = self.cursor.selected_text(count, |i| self.line_at(i)) {
                        return (true, Task::done(PreviewEvent::CopyText(selected)));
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
                Key::Named(Named::Home) => {
                    self.cursor.preferred_col = None;
                    self.cursor.move_to(TextPos::default(), true, count, len_at);
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::End) => {
                    self.cursor.preferred_col = None;
                    let end = self.end_pos();
                    let lens = &self.line_char_lens;
                    let partial_len = self.partial_line_chars;
                    let has_partial = !self.partial_line.is_empty();
                    self.cursor.move_to(end, true, count, |i| {
                        if let Some(&l) = lens.get(i) {
                            l
                        } else if has_partial && i == lens.len() {
                            partial_len
                        } else {
                            0
                        }
                    });
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::ArrowLeft) => {
                    let cur = self.line_at(self.cursor.cursor.line).to_string();
                    let lens = &self.line_char_lens;
                    let partial_len = self.partial_line_chars;
                    let has_partial = !self.partial_line.is_empty();
                    self.cursor.step_word_left(true, count, &cur, |i| {
                        if let Some(&l) = lens.get(i) {
                            l
                        } else if has_partial && i == lens.len() {
                            partial_len
                        } else {
                            0
                        }
                    });
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::ArrowRight) => {
                    let cur = self.line_at(self.cursor.cursor.line).to_string();
                    let lens = &self.line_char_lens;
                    let partial_len = self.partial_line_chars;
                    let has_partial = !self.partial_line.is_empty();
                    self.cursor.step_word_right(true, count, &cur, |i| {
                        if let Some(&l) = lens.get(i) {
                            l
                        } else if has_partial && i == lens.len() {
                            partial_len
                        } else {
                            0
                        }
                    });
                    return (true, self.ensure_cursor_visible(ctx));
                }
                _ => return (false, Task::none()),
            }
        }

        (false, Task::none())
    }

    fn view(&self, palette: AppPalette, font_spec: &sought_config::FontSpec) -> Element<'_, PreviewEvent> {
        let font = crate::resolve_font(font_spec, Font::MONOSPACE);
        let font_size = font_spec.clamped_size() as f32;
        let line_h = crate::line_height_for_font_size(font_spec.clamped_size());
        self.last_font_size.set(font_size);
        self.last_line_height.set(line_h);
        if let Some(err) = &self.error {
            return container(
                text(err)
                    .size(13)
                    .color(to_color(palette.danger_fg)),
            )
            .padding(12)
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
        }

        let total_lines = self.displayed_line_count();
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };
        let vp_w = if self.viewport_width > 0.0 {
            self.viewport_width
        } else {
            800.0
        };

        let content_el: Element<'_, PreviewEvent> = if !self.word_wrap {
            VirtualTextViewport {
                inst: self,
                font,
                font_size,
                line_height: line_h,
                min_width: (vp_w - CONTENT_H_PADDING).max(1.0),
                palette,
            }
            .into()
        } else {
            let cpr = chars_per_row(vp_w - CONTENT_H_PADDING, font_size);
            let (first, last, top_space, bottom_space) =
                wrapped_visible_range(total_lines, self.scroll_y, vp_h, line_h, cpr, |idx| {
                    self.line_char_len(idx)
                });
            let mut list = column![].width(Length::Fill).padding(Padding::from([6, 10]));
            if top_space > 0.0 {
                list = list.push(Space::new().height(top_space));
            }
            let min_line_w = (vp_w - CONTENT_H_PADDING).max(1.0);
            for idx in first..last {
                let line_str = self.line_at(idx);
                let char_len = self.line_char_len(idx);
                let is_current = idx == self.cursor.cursor.line;
                let cursor_col = is_current.then_some(self.cursor.cursor.col);
                let sel_range = self.cursor.selection_char_range_for_line(idx, char_len);
                let line_widget = TextLineWidget {
                    line_idx: idx,
                    content: line_str,
                    char_len,
                    content_hash: hash_str(line_str),
                    font,
                    font_size,
                    line_height: line_h,
                    wrapping: text::Wrapping::WordOrGlyph,
                    min_width: min_line_w,
                    palette,
                    cursor_col,
                    sel_range,
                    is_current_line: is_current,
                    dragging: self.cursor.dragging,
                    modifiers: self.cursor.modifiers,
                };
                list = list.push(line_widget);
            }
            if bottom_space > 0.0 {
                list = list.push(Space::new().height(bottom_space));
            }
            list.into()
        };

        let body: Element<'_, PreviewEvent> = if self.is_windowed() {
            let dir = if self.word_wrap {
                scrollable::Direction::Vertical(scrollable::Scrollbar::hidden())
            } else {
                scrollable::Direction::Both {
                    vertical: scrollable::Scrollbar::hidden(),
                    horizontal: scrollable::Scrollbar::default(),
                }
            };
            let scroll = scrollable(content_el)
                .id(self.scroll_id.clone())
                .direction(dir)
                .on_scroll(PreviewEvent::Scrolled)
                .width(Length::Fill)
                .height(Length::Fill);
            let (pos, thumb_ratio) = self.virtual_scrollbar_metrics();
            row![scroll, VirtualScrollbar::new(pos, thumb_ratio, palette)]
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        } else {
            scrollable(content_el)
                .id(self.scroll_id.clone())
                .direction(text_scrollable_direction(self.word_wrap))
                .on_scroll(PreviewEvent::Scrolled)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        };

        let mut bar_row = row![
            text(self.status_text())
                .size(12)
                .color(to_color(palette.muted_fg)),
            Space::new().width(Length::Fill),
        ]
        .align_y(Vertical::Center)
        .spacing(8);

        if self.loading && !self.eof {
            bar_row = bar_row.push(
                text("Streaming…")
                    .size(12)
                    .color(to_color(palette.muted_fg)),
            );
        }
        bar_row = bar_row.push(wrap_toggle_button(palette, self.word_wrap));

        let bar = container(bar_row)
            .padding(Padding::from([4, 10]))
            .width(Length::Fill);

        column![
            body,
            container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)),
            bar,
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    fn status_text(&self) -> String {
        let loaded = format_size(self.bytes_loaded);
        let base = if self.is_windowed() {
            let total = self.total_size.unwrap_or(self.window_end_offset).max(1);
            let top_byte = self.current_top_byte();
            let pct = (top_byte as f64 / total as f64 * 100.0).clamp(0.0, 100.0);
            format!(
                "{pct:.1}% · 0x{top_byte:X} / {} (windowed)",
                format_size(total)
            )
        } else {
            match self.total_size {
                Some(total) if !self.eof => format!("Loaded {loaded} / {}", format_size(total)),
                Some(total) => format!("{} ({} lines)", format_size(total), self.displayed_line_count()),
                None if !self.seekable && self.window_base_offset > 0 => {
                    format!("{loaded} (stream)")
                }
                None => format!("{loaded} ({} lines)", self.displayed_line_count()),
            }
        };
        let pos = if self.is_windowed() {
            format!("Col {}", self.cursor.cursor.col + 1)
        } else {
            format!(
                "Ln {}, Col {}",
                self.cursor.cursor.line + 1,
                self.cursor.cursor.col + 1
            )
        };
        if self.cursor.has_selection() {
            let sel = self.cursor.selected_char_count(|i| self.line_char_len(i));
            format!("{base}  |  {pos}  |  Sel {sel} chars")
        } else {
            format!("{base}  |  {pos}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_bytes_sanitizes_control_and_bidi_paragraph_separators() {
        let mut inst = TextInstance::default();
        let payload = "שלום\x1Ehello\rworld\u{0085}test\u{2029}end\r\nsecond\tline\n";
        inst.append_bytes(payload.as_bytes(), true);

        assert_eq!(inst.line_ranges.len(), 2);
        assert_eq!(inst.line_at(0), "שלום·hello·world·test·end");
        assert_eq!(inst.line_at(1), "second    line");
        assert!((0..inst.displayed_line_count())
            .all(|i| !inst.line_at(i).chars().any(is_unsafe_display_char)));
    }

    #[test]
    fn append_bytes_wraps_very_long_binary_lines() {
        let mut inst = TextInstance::default();
        let blob = vec![b'A'; MAX_DISPLAY_LINE_CHARS * 2 + 5];
        inst.append_bytes(&blob, false);
        assert_eq!(inst.line_ranges.len(), 2);
        assert_eq!(inst.partial_line.len(), 5);
    }

    #[test]
    fn append_bytes_preserves_multibyte_utf8_across_chunks() {
        let mut inst = TextInstance::default();
        let raw = "héllo € world\n".as_bytes();
        // Split right inside the 3-byte '€' character.
        inst.append_bytes(&raw[..8], false);
        inst.append_bytes(&raw[8..], true);
        assert_eq!(inst.line_at(0), "héllo € world");
    }

    #[test]
    fn snap_window_to_line_start_aligns_newlines_and_utf8_boundaries() {
        assert_eq!(snap_window_to_line_start(b"abc\ndef\n", 0), 0);
        assert_eq!(snap_window_to_line_start(b"partial\nnext line\n", 100), 8);
        // No newline, starts on UTF-8 continuation bytes -> skips to valid boundary.
        let mut bytes = vec![0x80, 0x80, b'A', b'B'];
        assert_eq!(snap_window_to_line_start(&bytes, 100), 2);
        bytes.clear();
        assert_eq!(snap_window_to_line_start(&bytes, 100), 0);
    }

    #[test]
    fn text_windowed_mode_replaces_buffer_and_maps_scrollbar_proportionally() {
        let mut inst = TextInstance::default();
        let total = 100 * 1024 * 1024u64; // 100 MiB
        let chunk = DecodedTextChunk {
            offset: 50 * 1024 * 1024,
            bytes_len: 1024,
            total_size: Some(total),
            eof: false,
            seekable: true,
            replace_window: true,
            window_base: 50 * 1024 * 1024,
            window_end: 50 * 1024 * 1024 + 1024,
            completed_buf: "lineAlineB".to_string(),
            completed_ranges: vec![(0, 5), (5, 10)],
            completed_char_lens: vec![5, 5],
            completed_byte_offsets: vec![50 * 1024 * 1024, 50 * 1024 * 1024 + 512],
            partial_line: String::new(),
            partial_line_chars: 0,
            stream: TextStreamState::default(),
            binary_ascii: false,
        };
        let _ = inst.apply_decoded_chunk(chunk);
        assert!(inst.is_windowed());
        let (pos, thumb) = inst.virtual_scrollbar_metrics();
        assert!((pos - 0.5).abs() < 0.01, "expected ~50% scrollbar pos, got {pos}");
        assert!(thumb > 0.0 && thumb < 0.01);
        assert!(inst.status_text().contains("windowed"));
    }

    #[test]
    fn wrapped_visible_range_estimates_multiline_offsets() {
        let lengths = [20usize, 100, 10, 50];
        let (first, last, top, bottom) =
            wrapped_visible_range(lengths.len(), 0.0, 500.0, 18.0, 20, |i| lengths[i]);
        assert_eq!(first, 0);
        assert_eq!(last, 4);
        assert_eq!(top, 0.0);
        assert_eq!(bottom, 0.0);

        assert_eq!(estimate_visual_rows(0, 20), 1);
        assert_eq!(estimate_visual_rows(20, 20), 1);
        assert_eq!(estimate_visual_rows(21, 20), 2);
        assert_eq!(estimate_visual_rows(100, 20), 5);
    }

    fn test_ctx() -> PreviewContext {
        let fs: Arc<dyn sought_fs::FileSystem> = Arc::new(sought_fs::MockFs::new(true));
        PreviewContext {
            fs,
            path: std::path::PathBuf::from("/long.txt"),
            mime: Some("text/plain".to_string()),
            size_bytes: Some(100),
            config: sought_config::PreviewConfig::default(),
            generation: 1,
            cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            scroll_id: "test-scroll".to_string(),
        }
    }

    #[test]
    fn word_wrap_toggle_resets_horizontal_scroll() {
        let mut inst = TextInstance {
            scroll_x: 120.0,
            viewport_width: 400.0,
            content_width: 900.0,
            ..Default::default()
        };
        let ctx = test_ctx();

        let (handled, _) =
            inst.handle_key(&ctx, &Key::Character("w".into()), Modifiers::empty());
        assert!(handled);
        assert!(inst.word_wrap);
        assert_eq!(inst.scroll_x, 0.0);

        inst.append_bytes(b"hello world", true);
        let (handled, _) =
            inst.handle_key(&ctx, &Key::Named(Named::ArrowRight), Modifiers::empty());
        assert!(handled);
        assert_eq!(inst.cursor.cursor, TextPos { line: 0, col: 1 });
    }

    #[test]
    fn text_cursor_movement_selection_and_escape() {
        let mut inst = TextInstance::default();
        inst.append_bytes(b"hello world\nhi\nthird line here", true);
        let ctx = test_ctx();
        let selected = |inst: &TextInstance| {
            inst.cursor
                .selected_text(inst.displayed_line_count(), |i| inst.line_at(i))
        };

        let _ = inst.handle_key(&ctx, &Key::Named(Named::ArrowRight), Modifiers::empty());
        assert_eq!(inst.cursor.cursor, TextPos { line: 0, col: 1 });
        let _ = inst.handle_key(&ctx, &Key::Named(Named::ArrowRight), Modifiers::CTRL);
        assert_eq!(inst.cursor.cursor, TextPos { line: 0, col: 6 });

        // Sticky preferred_col across shorter line
        let _ = inst.handle_key(&ctx, &Key::Named(Named::ArrowDown), Modifiers::empty());
        assert_eq!(inst.cursor.cursor, TextPos { line: 1, col: 2 });
        let _ = inst.handle_key(&ctx, &Key::Named(Named::ArrowDown), Modifiers::empty());
        assert_eq!(inst.cursor.cursor, TextPos { line: 2, col: 6 });

        // Home/End & Ctrl+Home/Ctrl+End
        let _ = inst.handle_key(&ctx, &Key::Named(Named::Home), Modifiers::empty());
        assert_eq!(inst.cursor.cursor, TextPos { line: 2, col: 0 });
        let _ = inst.handle_key(&ctx, &Key::Named(Named::End), Modifiers::empty());
        assert_eq!(inst.cursor.cursor, TextPos { line: 2, col: 15 });
        let _ = inst.handle_key(&ctx, &Key::Named(Named::Home), Modifiers::CTRL);
        assert_eq!(inst.cursor.cursor, TextPos { line: 0, col: 0 });

        // Shift selection across multiple lines
        let _ = inst.handle_key(&ctx, &Key::Named(Named::End), Modifiers::SHIFT);
        assert_eq!(selected(&inst).as_deref(), Some("hello world"));
        let _ = inst.handle_key(&ctx, &Key::Named(Named::ArrowRight), Modifiers::SHIFT);
        let _ = inst.handle_key(&ctx, &Key::Named(Named::ArrowRight), Modifiers::SHIFT);
        assert_eq!(selected(&inst).as_deref(), Some("hello world\nh"));

        // First Escape clears selection; second Escape propagates.
        let (handled, _) = inst.handle_key(&ctx, &Key::Named(Named::Escape), Modifiers::empty());
        assert!(handled);
        assert!(!inst.cursor.has_selection());
        let (handled, _) = inst.handle_key(&ctx, &Key::Named(Named::Escape), Modifiers::empty());
        assert!(!handled);

        // Ctrl+A selects all loaded text
        let (handled, _) =
            inst.handle_key(&ctx, &Key::Character("a".into()), primary_modifier());
        assert!(handled);
        assert_eq!(
            selected(&inst).as_deref(),
            Some("hello world\nhi\nthird line here")
        );

        // Mouse press, drag, release
        let _ = inst.update(
            &ctx,
            PreviewEvent::TextCursorPress {
                line: 0,
                col: 1,
                extend: false,
            },
        );
        let _ = inst.update(&ctx, PreviewEvent::TextCursorDrag { line: 0, col: 5 });
        let _ = inst.update(&ctx, PreviewEvent::CursorDragEnd);
        assert_eq!(selected(&inst).as_deref(), Some("ello"));

        // Double-click word & triple-click line
        let _ = inst.update(
            &ctx,
            PreviewEvent::TextCursorMultiClick {
                line: 0,
                col: 7,
                clicks: 2,
            },
        );
        assert_eq!(selected(&inst).as_deref(), Some("world"));
        let _ = inst.update(
            &ctx,
            PreviewEvent::TextCursorMultiClick {
                line: 0,
                col: 7,
                clicks: 3,
            },
        );
        assert_eq!(selected(&inst).as_deref(), Some("hello world"));
    }
}
