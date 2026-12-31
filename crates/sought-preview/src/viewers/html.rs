use crate::cursor::{
    is_word_char, primary_modifier, TextCursorState, TextPos,
};
use crate::registry::{
    PreviewContext, PreviewEvent, PreviewInstance, PreviewModule, SearchOutcome, SearchQuery,
};
use crate::stream::{load_document_task, run_on_worker, search_in_str};
use crate::styles::{divider_style, to_color};
use crate::viewers::markdown::{collect_markdown_blocks, SelectableMarkdownViewer};
#[cfg(feature = "image")]
use crate::viewers::markdown::LocalImageHandle;
use crate::viewers::text::is_unsafe_display_char;
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::widget::operation::{self, AbsoluteOffset};
use iced::widget::{column, container, markdown, scrollable, text, Id, Space};
use iced::{Element, Length, Padding, Task};
use sought_fs::{format_size, FileEntry, FileSystem};
use sought_theme::AppPalette;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

const MAX_IFRAME_DEPTH: usize = 3;
const MAX_LOCAL_MEDIA_BYTES: u64 = 16 * 1024 * 1024;
const MAX_IFRAME_BYTES: u64 = 2 * 1024 * 1024;

const SKIPPED_TAGS: &[&str] = &[
    "script",
    "style",
    "noscript",
    "object",
    "embed",
    "applet",
    "form",
    "input",
    "button",
    "select",
    "textarea",
    "canvas",
    "template",
    "head",
    "video",
    "audio",
    "source",
    "meta",
    "link",
];

/// Built-in safe, non-interactive HTML previewer powered by `htmd` (`html5ever`)
/// rendered through the shared theme-adaptive `SelectableMarkdownViewer`.
///
/// - **No JavaScript, forms, CSS, or remote network fetches.**
/// - **Local media & local `<iframe>`**: resolves relative paths strictly through `FileSystem`
///   (with recursion depth and cycle guards for iframes).
/// - **Strict link allowlist**: only `http://`, `https://`, and `mailto:` links are clickable.
pub struct HtmlModule;

impl PreviewModule for HtmlModule {
    fn label(&self) -> &'static str {
        "HTML"
    }

    fn priority(&self) -> u8 {
        90
    }

    fn accepted_mimes(&self) -> &'static [&'static str] {
        &["text/html", "application/xhtml+xml"]
    }

    fn matches(&self, mime: Option<&str>, entry: &FileEntry) -> bool {
        if self
            .accepted_mimes()
            .iter()
            .any(|p| crate::registry::mime_matches(p, mime))
        {
            return true;
        }
        matches!(
            entry.ext.to_ascii_lowercase().as_str(),
            "html" | "htm" | "xhtml"
        )
    }

    fn create(&self) -> Box<dyn PreviewInstance> {
        Box::new(HtmlInstance::default())
    }

    fn supports_search(&self, _mime: Option<&str>, _entry: &FileEntry) -> bool {
        true
    }

    fn search_text(
        &self,
        fs: &dyn FileSystem,
        entry: &FileEntry,
        query: &SearchQuery,
        cancel: &AtomicBool,
    ) -> Result<SearchOutcome, String> {
        if query.text.is_empty() || query.max_matches == 0 {
            return Ok(SearchOutcome::Matches {
                matches: Vec::new(),
                truncated: false,
            });
        }
        if cancel.load(std::sync::atomic::Ordering::Acquire) {
            return Err("Cancelled".to_string());
        }
        let max_bytes = query.max_bytes.unwrap_or(16 * 1024 * 1024);
        let bytes = read_file_capped(fs, &entry.path, max_bytes)?;
        let html = String::from_utf8_lossy(&bytes);
        let base_dir = entry.path.parent().unwrap_or_else(|| Path::new("/"));
        let mut visited = HashSet::new();
        visited.insert(entry.path.clone());
        let markdown = convert_html_safely(fs, base_dir, &html, 0, &mut visited, None);
        let mut matches = Vec::new();
        let truncated = search_in_str(&markdown, query, None, &mut matches);
        Ok(SearchOutcome::Matches { matches, truncated })
    }
}

fn is_safe_href(raw: &str) -> bool {
    let trimmed = raw.trim().to_ascii_lowercase();
    trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("mailto:")
}

fn is_remote_or_inline_uri(raw: &str) -> bool {
    let t = raw.trim().to_ascii_lowercase();
    t.starts_with("http://")
        || t.starts_with("https://")
        || t.starts_with("//")
        || t.starts_with("data:")
        || t.starts_with("javascript:")
        || t.starts_with("vbscript:")
}

fn strip_query_and_fragment(raw: &str) -> &str {
    let s = raw.split('#').next().unwrap_or(raw);
    s.split('?').next().unwrap_or(s).trim()
}

fn normalize_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c.as_os_str()),
        }
    }
    out
}

fn resolve_local_ref(base_dir: &Path, raw: &str) -> Option<PathBuf> {
    if is_remote_or_inline_uri(raw) {
        return None;
    }
    let clean = strip_query_and_fragment(raw);
    if clean.is_empty() {
        return None;
    }
    let clean = clean.strip_prefix("file://").unwrap_or(clean);
    let candidate = Path::new(clean);
    let joined = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        base_dir.join(candidate)
    };
    Some(normalize_path(&joined))
}

fn read_file_capped(fs: &dyn FileSystem, path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    let mut reader = fs.open_read(path)?;
    let mut out = Vec::new();
    let mut buf = [0u8; 32 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(|e| format!("Read error: {e}"))?;
        if n == 0 {
            break;
        }
        if out.len() as u64 + n as u64 > max_bytes {
            return Err("File exceeds size limit".to_string());
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}

fn sanitize_markdown_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        if c == '\n' || c == '\t' || !is_unsafe_display_char(c) {
            out.push(c);
        }
    }
    out
}

fn extract_html_title(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let start = lower.find("<title")?;
    let after_open = lower[start..].find('>')? + start + 1;
    let end = lower[after_open..].find("</title>")? + after_open;
    let title = html[after_open..end].trim();
    if title.is_empty() {
        None
    } else {
        Some(sanitize_markdown_text(title))
    }
}

fn get_attr(el: &htmd::Element<'_>, name: &str) -> String {
    el.node
        .attrs()
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| (*v).to_string())
        .unwrap_or_default()
}

fn convert_html_safely(
    fs: &dyn FileSystem,
    base_dir: &Path,
    html: &str,
    depth: usize,
    visited: &mut HashSet<PathBuf>,
    mut images: Option<&mut HashMap<String, Vec<u8>>>,
) -> String {
    let converter = htmd::HtmlToMarkdown::builder()
        .skip_tags(SKIPPED_TAGS.to_vec())
        .add_handler(vec!["a"], |handlers: &dyn htmd::element_handler::Handlers, el: &htmd::Element<'_>| {
            let href = get_attr(el, "href");
            let walked = handlers.walk_children(el.node, el.context);
            let text = walked.content.trim();
            if text.is_empty() {
                return None;
            }
            if is_safe_href(&href) {
                Some(format!("[{text}]({href})").into())
            } else {
                // Neutralize javascript:, file:, data:, etc. to plain non-clickable text.
                Some(text.to_string().into())
            }
        })
        .add_handler(vec!["img"], |_handlers: &dyn htmd::element_handler::Handlers, el: &htmd::Element<'_>| {
            let src = get_attr(el, "src");
            let alt = get_attr(el, "alt");
            Some(format!("__SOUGHT_IMG__({src}||{alt})__").into())
        })
        .add_handler(vec!["iframe"], |_handlers: &dyn htmd::element_handler::Handlers, el: &htmd::Element<'_>| {
            let src = get_attr(el, "src");
            if !src.trim().is_empty() && !is_remote_or_inline_uri(&src) {
                Some(format!("\n\n__SOUGHT_IFRAME__({src})__\n\n").into())
            } else {
                Some("".into())
            }
        })
        .build();

    let raw_md = converter
        .convert(html)
        .unwrap_or_else(|_| sanitize_markdown_text(html));

    // Post-process image markers (load local images through FileSystem; remote URLs stay placeholders).
    let mut md = String::with_capacity(raw_md.len());
    let mut rest = raw_md.as_str();
    while let Some(pos) = rest.find("__SOUGHT_IMG__(") {
        md.push_str(&rest[..pos]);
        let after = &rest[pos + "__SOUGHT_IMG__(".len()..];
        if let Some(end) = after.find(")__") {
            let payload = &after[..end];
            let (src, alt) = payload.split_once("||").unwrap_or((payload, ""));
            if let Some(out_imgs) = images.as_deref_mut()
                && let Some(path) = resolve_local_ref(base_dir, src)
                && let Ok(bytes) = read_file_capped(fs, &path, MAX_LOCAL_MEDIA_BYTES)
            {
                let key = format!("local-img:{src}");
                out_imgs.insert(key.clone(), bytes);
                md.push_str(&format!("![{alt}]({key})"));
            } else if !alt.trim().is_empty() {
                md.push_str(&format!("[Image: {}]", alt.trim()));
            } else if !src.trim().is_empty() {
                md.push_str(&format!("[Image: {}]", src.trim()));
            }
            rest = &after[end + 3..];
        } else {
            md.push_str("__SOUGHT_IMG__(");
            rest = after;
        }
    }
    md.push_str(rest);

    // Post-process local iframe markers with recursion depth and cycle guards.
    let mut final_md = String::with_capacity(md.len());
    let mut rest = md.as_str();
    while let Some(pos) = rest.find("__SOUGHT_IFRAME__(") {
        final_md.push_str(&rest[..pos]);
        let after = &rest[pos + "__SOUGHT_IFRAME__(".len()..];
        if let Some(end) = after.find(")__") {
            let src = &after[..end];
            let replacement = if depth >= MAX_IFRAME_DEPTH {
                format!("> [Embedded frame omitted (max depth): {src}]")
            } else if let Some(target_path) = resolve_local_ref(base_dir, src) {
                if visited.contains(&target_path) {
                    format!("> [Embedded frame cycle skipped: {src}]")
                } else if let Ok(bytes) = read_file_capped(fs, &target_path, MAX_IFRAME_BYTES) {
                    visited.insert(target_path.clone());
                    let inner_base = target_path.parent().unwrap_or(base_dir);
                    let inner_text = String::from_utf8_lossy(&bytes);
                    let ext = target_path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.to_ascii_lowercase())
                        .unwrap_or_default();
                    let rendered = if matches!(ext.as_str(), "html" | "htm" | "xhtml") {
                        convert_html_safely(
                            fs,
                            inner_base,
                            &inner_text,
                            depth + 1,
                            visited,
                            images.as_deref_mut(),
                        )
                    } else {
                        format!("```\n{}\n```", sanitize_markdown_text(&inner_text))
                    };
                    format!("> **Embedded:** `{src}`\n\n{rendered}")
                } else {
                    format!("> [Embedded frame not found: {src}]")
                }
            } else {
                String::new()
            };
            final_md.push_str(&replacement);
            rest = &after[end + 3..];
        } else {
            final_md.push_str("__SOUGHT_IFRAME__(");
            rest = after;
        }
    }
    final_md.push_str(rest);

    sanitize_markdown_text(&final_md)
}

struct HtmlConverted {
    markdown: String,
    title: Option<String>,
    images: HashMap<String, Vec<u8>>,
}

#[derive(Default)]
enum HtmlState {
    #[default]
    Loading,
    Progress {
        loaded: u64,
        total: Option<u64>,
    },
    TooLarge {
        file_size: u64,
        limit_bytes: u64,
    },
    Ready {
        items: Vec<markdown::Item>,
        blocks: Vec<String>,
        title: Option<String>,
        #[cfg(feature = "image")]
        local_images: HashMap<String, LocalImageHandle>,
    },
    Error(String),
}

#[derive(Default)]
struct HtmlInstance {
    state: HtmlState,
    bytes_len: u64,
    scroll_id: String,
    scroll_y: f32,
    viewport_height: f32,
    content_height: f32,
    cursor: TextCursorState,
}

impl HtmlInstance {
    fn blocks(&self) -> &[String] {
        match &self.state {
            HtmlState::Ready { blocks, .. } => blocks.as_slice(),
            _ => &[],
        }
    }

    fn block_len(&self, idx: usize) -> usize {
        self.blocks()
            .get(idx)
            .map(|s| s.chars().count())
            .unwrap_or(0)
    }

    fn ensure_cursor_visible(&self) -> Task<PreviewEvent> {
        let count = self.blocks().len();
        if count == 0 || self.content_height <= 0.0 {
            return Task::none();
        }
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };
        let approx_y =
            (self.cursor.cursor.line as f32 / count.max(1) as f32) * self.content_height;
        let max_scroll = (self.content_height - vp_h).max(0.0);
        let new_y = if approx_y < self.scroll_y {
            approx_y.clamp(0.0, max_scroll)
        } else if approx_y + 30.0 > self.scroll_y + vp_h {
            (approx_y + 30.0 - vp_h).clamp(0.0, max_scroll)
        } else {
            return Task::none();
        };
        operation::scroll_to(
            Id::from(self.scroll_id.clone()),
            AbsoluteOffset { x: 0.0, y: new_y },
        )
    }

    fn move_cursor(&mut self, target: TextPos, extend: bool) -> Task<PreviewEvent> {
        let lens: Vec<usize> = self.blocks().iter().map(|s| s.chars().count()).collect();
        self.cursor
            .move_to(target, extend, lens.len(), |i| lens.get(i).copied().unwrap_or(0));
        self.ensure_cursor_visible()
    }

    fn step_left(&mut self, extend: bool) -> Task<PreviewEvent> {
        self.cursor.preferred_col = None;
        if !extend && let Some((start, _)) = self.cursor.selection_range() {
            self.cursor.clear_selection();
            self.cursor.cursor = start;
            return self.ensure_cursor_visible();
        }
        let next = if self.cursor.cursor.col > 0 {
            TextPos {
                line: self.cursor.cursor.line,
                col: self.cursor.cursor.col - 1,
            }
        } else if self.cursor.cursor.line > 0 {
            let prev = self.cursor.cursor.line - 1;
            TextPos {
                line: prev,
                col: self.block_len(prev),
            }
        } else {
            self.cursor.cursor
        };
        self.move_cursor(next, extend)
    }

    fn step_right(&mut self, extend: bool) -> Task<PreviewEvent> {
        self.cursor.preferred_col = None;
        if !extend && let Some((_, end)) = self.cursor.selection_range() {
            self.cursor.clear_selection();
            self.cursor.cursor = end;
            return self.ensure_cursor_visible();
        }
        let count = self.blocks().len();
        if count == 0 {
            return Task::none();
        }
        let line_len = self.block_len(self.cursor.cursor.line);
        let next = if self.cursor.cursor.col < line_len {
            TextPos {
                line: self.cursor.cursor.line,
                col: self.cursor.cursor.col + 1,
            }
        } else if self.cursor.cursor.line + 1 < count {
            TextPos {
                line: self.cursor.cursor.line + 1,
                col: 0,
            }
        } else {
            self.cursor.cursor
        };
        self.move_cursor(next, extend)
    }

    fn step_word_left(&mut self, extend: bool) -> Task<PreviewEvent> {
        self.cursor.preferred_col = None;
        if self.cursor.cursor.col == 0 {
            return self.step_left(extend);
        }
        let chars: Vec<char> = self.blocks()[self.cursor.cursor.line].chars().collect();
        let mut col = self.cursor.cursor.col.min(chars.len());
        while col > 0 && !is_word_char(chars[col - 1]) {
            col -= 1;
        }
        while col > 0 && is_word_char(chars[col - 1]) {
            col -= 1;
        }
        self.move_cursor(
            TextPos {
                line: self.cursor.cursor.line,
                col,
            },
            extend,
        )
    }

    fn step_word_right(&mut self, extend: bool) -> Task<PreviewEvent> {
        self.cursor.preferred_col = None;
        let line_len = self.block_len(self.cursor.cursor.line);
        if self.cursor.cursor.col >= line_len {
            return self.step_right(extend);
        }
        let chars: Vec<char> = self.blocks()[self.cursor.cursor.line].chars().collect();
        let mut col = self.cursor.cursor.col.min(chars.len());
        while col < chars.len() && is_word_char(chars[col]) {
            col += 1;
        }
        while col < chars.len() && !is_word_char(chars[col]) {
            col += 1;
        }
        self.move_cursor(
            TextPos {
                line: self.cursor.cursor.line,
                col,
            },
            extend,
        )
    }

    fn step_vertical(&mut self, delta: isize, extend: bool) -> Task<PreviewEvent> {
        let count = self.blocks().len();
        if count == 0 {
            return Task::none();
        }
        let desired_col = self.cursor.preferred_col.unwrap_or(self.cursor.cursor.col);
        self.cursor.preferred_col = Some(desired_col);
        let target_line = if delta < 0 {
            self.cursor.cursor.line.saturating_sub(delta.unsigned_abs())
        } else {
            self.cursor.cursor.line.saturating_add(delta as usize).min(count - 1)
        };
        let target_col = desired_col.min(self.block_len(target_line));
        self.move_cursor(
            TextPos {
                line: target_line,
                col: target_col,
            },
            extend,
        )
    }
}

impl PreviewInstance for HtmlInstance {
    fn start(&mut self, ctx: &PreviewContext) -> Task<PreviewEvent> {
        self.scroll_id = ctx.scroll_id.clone();
        self.state = HtmlState::Loading;
        self.cursor.reset();
        load_document_task(ctx, false)
    }

    fn set_modifiers(&mut self, modifiers: Modifiers) {
        self.cursor.modifiers = modifiers;
    }

    fn update(&mut self, ctx: &PreviewContext, event: PreviewEvent) -> Task<PreviewEvent> {
        match event {
            PreviewEvent::DocumentProgress {
                generation,
                bytes_loaded,
                total_size,
            } if generation == ctx.generation => {
                self.state = HtmlState::Progress {
                    loaded: bytes_loaded,
                    total: total_size,
                };
                Task::none()
            }
            PreviewEvent::DocumentTooLarge {
                generation,
                file_size,
                limit_bytes,
            } if generation == ctx.generation => {
                self.state = HtmlState::TooLarge {
                    file_size,
                    limit_bytes,
                };
                Task::none()
            }
            PreviewEvent::DocumentLoaded { generation, bytes } if generation == ctx.generation => {
                self.bytes_len = bytes.len() as u64;
                let fs = Arc::clone(&ctx.fs);
                let doc_path = ctx.path.clone();
                let cancel = Arc::clone(&ctx.cancel);
                run_on_worker(move || {
                    if cancel.load(std::sync::atomic::Ordering::Acquire) {
                        return PreviewEvent::LoadError {
                            generation,
                            message: "Cancelled".to_string(),
                        };
                    }
                    let html = String::from_utf8_lossy(&bytes);
                    let title = extract_html_title(&html);
                    let base_dir = doc_path.parent().unwrap_or_else(|| Path::new("/"));
                    let mut visited = HashSet::new();
                    visited.insert(doc_path.clone());
                    let mut images = HashMap::new();
                    let markdown = convert_html_safely(
                        fs.as_ref(),
                        base_dir,
                        &html,
                        0,
                        &mut visited,
                        Some(&mut images),
                    );
                    PreviewEvent::Opaque {
                        generation,
                        payload: Arc::new(HtmlConverted {
                            markdown,
                            title,
                            images,
                        }),
                    }
                })
            }
            PreviewEvent::Opaque {
                generation,
                payload,
            } if generation == ctx.generation => {
                if let Some(converted) = payload.downcast_ref::<HtmlConverted>() {
                    let items: Vec<markdown::Item> = markdown::parse(&converted.markdown).collect();
                    let style = markdown::Style::from_palette(iced::Theme::Dark.palette());
                    let blocks = collect_markdown_blocks(&items, style);
                    #[cfg(feature = "image")]
                    let local_images: HashMap<String, LocalImageHandle> = converted
                        .images
                        .iter()
                        .map(|(k, bytes)| {
                            let is_svg = k.to_ascii_lowercase().ends_with(".svg");
                            let handle = if is_svg {
                                LocalImageHandle::Svg(iced::widget::svg::Handle::from_memory(
                                    bytes.clone(),
                                ))
                            } else {
                                LocalImageHandle::Raster(iced::widget::image::Handle::from_bytes(
                                    bytes.clone(),
                                ))
                            };
                            (k.clone(), handle)
                        })
                        .collect();
                    self.cursor.reset();
                    self.state = HtmlState::Ready {
                        items,
                        blocks,
                        title: converted.title.clone(),
                        #[cfg(feature = "image")]
                        local_images,
                    };
                }
                Task::none()
            }
            PreviewEvent::LoadError {
                generation,
                message,
            } if generation == ctx.generation => {
                if message != "Cancelled" {
                    self.state = HtmlState::Error(message);
                }
                Task::none()
            }
            PreviewEvent::ForceLoad => {
                self.state = HtmlState::Loading;
                load_document_task(ctx, true)
            }
            PreviewEvent::TextCursorPress { line, col, extend } => {
                let lens: Vec<usize> = self.blocks().iter().map(|s| s.chars().count()).collect();
                self.cursor
                    .press(line, col, extend, lens.len(), |i| lens.get(i).copied().unwrap_or(0));
                Task::none()
            }
            PreviewEvent::TextCursorDrag { line, col } => {
                let lens: Vec<usize> = self.blocks().iter().map(|s| s.chars().count()).collect();
                self.cursor
                    .drag(line, col, lens.len(), |i| lens.get(i).copied().unwrap_or(0));
                Task::none()
            }
            PreviewEvent::CursorDragEnd => {
                self.cursor.drag_end();
                Task::none()
            }
            PreviewEvent::Scrolled(vp) => {
                self.scroll_y = vp.absolute_offset().y;
                self.viewport_height = vp.bounds().height;
                self.content_height = vp.content_bounds().height;
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn scroll_by(&mut self, _ctx: &PreviewContext, delta_y: f32) -> Task<PreviewEvent> {
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };
        let max_scroll = (self.content_height - vp_h).max(0.0);
        let new_y = if max_scroll > 0.0 {
            (self.scroll_y + delta_y).clamp(0.0, max_scroll)
        } else {
            (self.scroll_y + delta_y).max(0.0)
        };
        self.scroll_y = new_y;
        operation::scroll_to(
            Id::from(self.scroll_id.clone()),
            AbsoluteOffset { x: 0.0, y: new_y },
        )
    }

    fn handle_key(
        &mut self,
        _ctx: &PreviewContext,
        key: &Key,
        modifiers: Modifiers,
    ) -> (bool, Task<PreviewEvent>) {
        if self.blocks().is_empty() {
            return (false, Task::none());
        }
        let primary = primary_modifier();

        if modifiers.is_empty() {
            match key {
                Key::Named(Named::Escape) => {
                    if self.cursor.has_selection() {
                        self.cursor.clear_selection();
                        return (true, Task::none());
                    }
                    return (false, Task::none());
                }
                Key::Named(Named::ArrowLeft) => return (true, self.step_left(false)),
                Key::Named(Named::ArrowRight) => return (true, self.step_right(false)),
                Key::Named(Named::ArrowUp) => return (true, self.step_vertical(-1, false)),
                Key::Named(Named::ArrowDown) => return (true, self.step_vertical(1, false)),
                Key::Named(Named::PageUp) => return (true, self.step_vertical(-5, false)),
                Key::Named(Named::PageDown) => return (true, self.step_vertical(5, false)),
                Key::Named(Named::Home) => {
                    self.cursor.preferred_col = None;
                    let target = TextPos {
                        line: self.cursor.cursor.line,
                        col: 0,
                    };
                    return (true, self.move_cursor(target, false));
                }
                Key::Named(Named::End) => {
                    self.cursor.preferred_col = None;
                    let target = TextPos {
                        line: self.cursor.cursor.line,
                        col: self.block_len(self.cursor.cursor.line),
                    };
                    return (true, self.move_cursor(target, false));
                }
                _ => return (false, Task::none()),
            }
        }

        if modifiers == Modifiers::SHIFT {
            match key {
                Key::Named(Named::ArrowLeft) => return (true, self.step_left(true)),
                Key::Named(Named::ArrowRight) => return (true, self.step_right(true)),
                Key::Named(Named::ArrowUp) => return (true, self.step_vertical(-1, true)),
                Key::Named(Named::ArrowDown) => return (true, self.step_vertical(1, true)),
                Key::Named(Named::PageUp) => return (true, self.step_vertical(-5, true)),
                Key::Named(Named::PageDown) => return (true, self.step_vertical(5, true)),
                Key::Named(Named::Home) => {
                    self.cursor.preferred_col = None;
                    let target = TextPos {
                        line: self.cursor.cursor.line,
                        col: 0,
                    };
                    return (true, self.move_cursor(target, true));
                }
                Key::Named(Named::End) => {
                    self.cursor.preferred_col = None;
                    let target = TextPos {
                        line: self.cursor.cursor.line,
                        col: self.block_len(self.cursor.cursor.line),
                    };
                    return (true, self.move_cursor(target, true));
                }
                _ => return (false, Task::none()),
            }
        }

        if modifiers == primary || modifiers == Modifiers::CTRL {
            match key {
                Key::Named(Named::Home) => {
                    self.cursor.preferred_col = None;
                    return (true, self.move_cursor(TextPos::default(), false));
                }
                Key::Named(Named::End) => {
                    self.cursor.preferred_col = None;
                    let last = self.blocks().len().saturating_sub(1);
                    let target = TextPos {
                        line: last,
                        col: self.block_len(last),
                    };
                    return (true, self.move_cursor(target, false));
                }
                Key::Named(Named::ArrowLeft) => return (true, self.step_word_left(false)),
                Key::Named(Named::ArrowRight) => return (true, self.step_word_right(false)),
                Key::Character(c) if c.eq_ignore_ascii_case("a") && modifiers == primary => {
                    let lens: Vec<usize> = self.blocks().iter().map(|s| s.chars().count()).collect();
                    self.cursor
                        .select_all(lens.len(), |i| lens.get(i).copied().unwrap_or(0));
                    return (true, Task::none());
                }
                Key::Character(c) if c.eq_ignore_ascii_case("c") && modifiers == primary => {
                    if let Some(selected) = self
                        .cursor
                        .selected_text(self.blocks().len(), |i| self.blocks()[i].as_str())
                    {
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
                    return (true, self.move_cursor(TextPos::default(), true));
                }
                Key::Named(Named::End) => {
                    self.cursor.preferred_col = None;
                    let last = self.blocks().len().saturating_sub(1);
                    let target = TextPos {
                        line: last,
                        col: self.block_len(last),
                    };
                    return (true, self.move_cursor(target, true));
                }
                Key::Named(Named::ArrowLeft) => return (true, self.step_word_left(true)),
                Key::Named(Named::ArrowRight) => return (true, self.step_word_right(true)),
                _ => return (false, Task::none()),
            }
        }

        (false, Task::none())
    }

    fn view(&self, palette: AppPalette, _font: &sought_config::FontSpec) -> Element<'_, PreviewEvent> {
        match &self.state {
            HtmlState::Loading => container(
                text("Loading HTML...")
                    .size(13)
                    .color(to_color(palette.muted_fg)),
            )
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into(),
            HtmlState::Progress { loaded, total } => {
                let msg = match total {
                    Some(t) => format!(
                        "Loading HTML... {} / {}",
                        format_size(*loaded),
                        format_size(*t)
                    ),
                    None => format!("Loading HTML... {}", format_size(*loaded)),
                };
                container(text(msg).size(13).color(to_color(palette.muted_fg)))
                    .center_x(Length::Fill)
                    .center_y(Length::Fill)
                    .into()
            }
            HtmlState::TooLarge {
                file_size,
                limit_bytes,
            } => {
                let msg = format!(
                    "This HTML file is {} (auto-load limit is {}).",
                    format_size(*file_size),
                    format_size(*limit_bytes)
                );
                column![
                    container(text(msg).size(13).color(to_color(palette.view_fg))).padding(12),
                    container(Space::new().width(Length::Fill).height(1))
                        .style(divider_style(palette)),
                ]
                .into()
            }
            HtmlState::Error(err) => container(
                text(err).size(13).color(to_color(palette.danger_fg)),
            )
            .padding(12)
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
            HtmlState::Ready {
                items,
                blocks,
                #[cfg(feature = "image")]
                local_images,
                ..
            } => {
                let md_theme = if palette.is_dark {
                    iced::Theme::Dark
                } else {
                    iced::Theme::Light
                };
                let style = markdown::Style::from_palette(md_theme.palette());
                let settings = markdown::Settings::with_text_size(14, style);
                let viewer = SelectableMarkdownViewer {
                    palette,
                    cursor: &self.cursor,
                    block_lens: blocks.iter().map(|s| s.chars().count()).collect(),
                    next_idx: Cell::new(0),
                    #[cfg(feature = "image")]
                    local_images: Some(local_images),
                };
                let content = markdown::view_with(items, settings, &viewer);
                scrollable(container(content).padding(Padding::from([12, 16])).width(Length::Fill))
                    .id(self.scroll_id.clone())
                    .on_scroll(PreviewEvent::Scrolled)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into()
            }
        }
    }

    fn status_text(&self) -> String {
        let mut parts = Vec::new();
        if let HtmlState::Ready { title: Some(t), .. } = &self.state {
            parts.push(t.clone());
        }
        if self.bytes_len > 0 {
            parts.push(format_size(self.bytes_len));
        }
        parts.push("Safe HTML (no scripts / remote media)".to_string());
        if !self.blocks().is_empty() {
            parts.push(format!(
                "Blk {}, Col {}",
                self.cursor.cursor.line + 1,
                self.cursor.cursor.col + 1
            ));
            if self.cursor.has_selection() {
                let sel = self.cursor.selected_char_count(|i| self.block_len(i));
                parts.push(format!("Sel {sel} chars"));
            }
        }
        parts.join("  |  ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sought_fs::{EntryKind, MockFs};

    #[test]
    fn html_conversion_strips_scripts_neutralizes_unsafe_links_and_inlines_local_media() {
        let fs = MockFs::new(true);
        fs.add_file("/site/logo.png", vec![0x89, 0x50, 0x4E, 0x47]);
        fs.add_file("/site/part.html", b"<p>Included frame</p>".to_vec());

        let html = r#"
            <html>
              <head><title>Demo Page</title><style>body { color: red; }</style></head>
              <body>
                <h1>Hello</h1>
                <script>alert("secret_js_token")</script>
                <p>Safe <a href="https://example.com">link</a> and
                   <a href="javascript:alert(1)">bad</a> and
                   <a href="file:///etc/passwd">local</a>.</p>
                <img src="logo.png" alt="Logo">
                <img src="https://evil.example/track.png" alt="Remote">
                <iframe src="part.html"></iframe>
              </body>
            </html>
        "#;

        assert_eq!(extract_html_title(html).as_deref(), Some("Demo Page"));

        let mut visited = HashSet::new();
        visited.insert(PathBuf::from("/site/index.html"));
        let mut images = HashMap::new();
        let md = convert_html_safely(
            &fs,
            Path::new("/site"),
            html,
            0,
            &mut visited,
            Some(&mut images),
        );

        assert!(md.contains("Hello"));
        assert!(!md.contains("secret_js_token"));
        assert!(!md.contains("color: red"));
        assert!(md.contains("[link](https://example.com)"));
        assert!(!md.contains("javascript:"));
        assert!(!md.contains("file:///etc/passwd"));
        assert!(md.contains("Included frame"));
        assert!(images.contains_key("local-img:logo.png"));
        assert!(!images.contains_key("local-img:https://evil.example/track.png"));
        assert!(md.contains("[Image: Remote]"));
    }

    #[test]
    fn html_module_search_ignores_scripts_and_finds_body_text() {
        let fs = MockFs::new(true);
        fs.add_file(
            "/index.html",
            b"<html><script>var hidden_needle = 1;</script><body><p>Visible needle here</p></body></html>"
                .to_vec(),
        );
        let entry = FileEntry {
            name: "index".to_string(),
            ext: "html".to_string(),
            path: PathBuf::from("/index.html"),
            kind: EntryKind::File,
            size_bytes: Some(90),
            size_text: "90 B".to_string(),
            date_text: String::new(),
            attr_text: String::new(),
            modified: None,
            mime_type: Some("text/html".to_string()),
        };
        let module = HtmlModule;
        let cancel = AtomicBool::new(false);

        let res = module
            .search_text(&fs, &entry, &SearchQuery::new("hidden_needle"), &cancel)
            .unwrap();
        assert_eq!(
            res,
            SearchOutcome::Matches {
                matches: vec![],
                truncated: false
            }
        );

        let res = module
            .search_text(&fs, &entry, &SearchQuery::new("visible needle"), &cancel)
            .unwrap();
        match res {
            SearchOutcome::Matches { matches, .. } => assert_eq!(matches.len(), 1),
            SearchOutcome::Unsupported => panic!("expected HTML to be searchable"),
        }
    }
}
