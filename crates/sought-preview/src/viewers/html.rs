use crate::registry::{
    PreviewContext, PreviewEvent, PreviewInstance, PreviewModule, SearchOutcome, SearchQuery,
};
use crate::stream::{load_document_task, run_preview_worker, search_in_str};
use crate::styles::{centered_message, to_color, too_large_view};
#[cfg(feature = "image")]
use crate::viewers::markdown::LocalImageHandle;
use crate::viewers::markdown::{parse_markdown_off_ui, MarkdownDocView, ParsedMarkdownDoc};
use crate::viewers::text::is_unsafe_display_char;
use iced::keyboard::{Key, Modifiers};
use iced::widget::{container, text};
use iced::{Element, Length, Task};
use sought_config::PreviewViewerState;
use sought_fs::{format_size, FileEntry, FileSystem};
use sought_theme::AppPalette;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const MAX_IFRAME_DEPTH: usize = 3;
const MAX_LOCAL_MEDIA_BYTES: u64 = 16 * 1024 * 1024;
const MAX_IFRAME_BYTES: u64 = 2 * 1024 * 1024;

static SENTINEL_COUNTER: AtomicU64 = AtomicU64::new(1);

// Keep `<head>` traversable solely so our `"title"` handler can extract `<title>` via html5ever
// (automatically ignoring HTML comments and decoding entities); all other head/active tags are stripped.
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
    "video",
    "audio",
    "source",
    "meta",
    "link",
    "base",
];

/// Built-in safe, non-interactive HTML previewer powered by `htmd` (`html5ever`)
/// rendered through the shared virtualized `MarkdownDocView`.
///
/// - **No JavaScript, forms, CSS, or remote network fetches.**
/// - **Local media & local `<iframe>`**: strictly relative paths confined inside the previewed
///   HTML file's parent directory via `Arc<dyn FileSystem>` (rejecting `file://`, absolute paths,
///   `..` escapes outside `base_dir`, and non-regular files such as FIFOs/devices).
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
        if cancel.load(Ordering::Acquire) {
            return Err("Cancelled".to_string());
        }
        let max_bytes = query.max_bytes.unwrap_or(16 * 1024 * 1024);
        let bytes = read_file_capped(fs, &entry.path, None, max_bytes)?;
        let html = String::from_utf8_lossy(&bytes);
        let base_dir = entry.path.parent().unwrap_or_else(|| Path::new("/"));
        let mut visited = HashSet::new();
        visited.insert(normalize_path(&entry.path));
        let (markdown, _title) = convert_html_safely(fs, base_dir, &html, 0, &mut visited, None);
        let mut matches = Vec::new();
        let truncated = search_in_str(&markdown, query, None, &mut matches);
        Ok(SearchOutcome::Matches { matches, truncated })
    }
}

fn is_safe_href(raw: &str) -> bool {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:"))
        && !trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn has_uri_scheme(raw: &str) -> bool {
    let t = raw.trim();
    if t.starts_with("//") {
        return true;
    }
    if let Some((scheme, _)) = t.split_once(':') {
        !scheme.is_empty()
            && scheme.as_bytes()[0].is_ascii_alphabetic()
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    } else {
        false
    }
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

/// Strictly resolve a relative local reference confined within `base_dir`.
/// Rejects URI schemes (`http:`, `https:`, `file:`, `data:`, etc.), protocol-relative URLs (`//`),
/// absolute paths, and `..` traversals that escape `base_dir`.
fn resolve_local_ref(base_dir: &Path, raw: &str) -> Option<PathBuf> {
    if has_uri_scheme(raw) {
        return None;
    }
    let clean = strip_query_and_fragment(raw);
    if clean.is_empty() || clean.starts_with('/') || clean.starts_with('\\') {
        return None;
    }
    let candidate = Path::new(clean);
    if candidate.is_absolute() {
        return None;
    }
    let base_norm = normalize_path(base_dir);
    let joined = normalize_path(&base_norm.join(candidate));
    if !joined.starts_with(&base_norm) || joined == base_norm {
        return None;
    }
    Some(joined)
}

fn read_file_capped(
    fs: &dyn FileSystem,
    path: &Path,
    contain_within: Option<&Path>,
    max_bytes: u64,
) -> Result<Vec<u8>, String> {
    // Reject FIFOs, sockets, device nodes, and symlink escapes on local filesystems so untrusted
    // HTML cannot hang a worker thread or read files outside the document's parent directory.
    if let Some(local) = fs.local_path(path) {
        let meta = std::fs::metadata(&local).map_err(|e| format!("Stat error: {e}"))?;
        if !meta.is_file() {
            return Err("Refusing to read non-regular file".to_string());
        }
        if let Some(base_local) = contain_within.and_then(|b| fs.local_path(b)) {
            let canon_base = std::fs::canonicalize(&base_local)
                .map_err(|e| format!("Canonicalize base error: {e}"))?;
            let canon_local = std::fs::canonicalize(&local)
                .map_err(|e| format!("Canonicalize path error: {e}"))?;
            if !canon_local.starts_with(&canon_base) {
                return Err("Refusing to follow symlink outside document directory".to_string());
            }
        }
    }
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

fn escape_md_inline(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        if matches!(c, '\\' | '[' | ']' | '(' | ')' | '`' | '<' | '>') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn escape_md_url(url: &str) -> String {
    url.trim()
        .replace('(', "%28")
        .replace(')', "%29")
        .replace('<', "%3C")
        .replace('>', "%3E")
}

fn unescape_md_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(&next) = chars.peek()
            && next.is_ascii_punctuation()
        {
            out.push(next);
            chars.next();
        } else {
            out.push(c);
        }
    }
    out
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
) -> (String, Option<String>) {
    // Per-conversion unique nonce + indexed side tables prevent untrusted HTML text or attribute
    // values from forging sentinels or injecting raw Markdown.
    let seq = SENTINEL_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nonce = format!("SOUGHTNONCE{seq:016X}X{:X}", html.len());
    let img_prefix = format!("{nonce}IMG");
    let iframe_prefix = format!("{nonce}IFR");

    let captured_title: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let img_entries: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let iframe_entries: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));

    let title_cb = Arc::clone(&captured_title);
    let img_entries_cb = Arc::clone(&img_entries);
    let iframe_entries_cb = Arc::clone(&iframe_entries);
    let img_prefix_cb = img_prefix.clone();
    let iframe_prefix_cb = iframe_prefix.clone();

    let converter = htmd::HtmlToMarkdown::builder()
        .skip_tags(SKIPPED_TAGS.to_vec())
        .add_handler(
            vec!["title"],
            move |handlers: &dyn htmd::element_handler::Handlers, el: &htmd::Element<'_>| {
                let walked = handlers.walk_children(el.node, el.context);
                let title = sanitize_markdown_text(&unescape_md_text(walked.content.trim()));
                if !title.is_empty()
                    && let Ok(mut slot) = title_cb.lock()
                    && slot.is_none()
                {
                    *slot = Some(title);
                }
                Some(String::new().into())
            },
        )
        .add_handler(
            vec!["a"],
            |handlers: &dyn htmd::element_handler::Handlers, el: &htmd::Element<'_>| {
                let href = get_attr(el, "href");
                let walked = handlers.walk_children(el.node, el.context);
                let text = walked.content.trim();
                if text.is_empty() {
                    return None;
                }
                if is_safe_href(&href) {
                    let safe_label = escape_md_inline(text);
                    let safe_url = escape_md_url(&href);
                    Some(format!("[{safe_label}]({safe_url})").into())
                } else {
                    // Neutralize javascript:, file:, data:, etc. to plain non-clickable text.
                    Some(escape_md_inline(text).into())
                }
            },
        )
        .add_handler(
            vec!["img"],
            move |_handlers: &dyn htmd::element_handler::Handlers, el: &htmd::Element<'_>| {
                let src = get_attr(el, "src");
                let alt = get_attr(el, "alt");
                let idx = if let Ok(mut list) = img_entries_cb.lock() {
                    let idx = list.len();
                    list.push((src, alt));
                    idx
                } else {
                    return Some(String::new().into());
                };
                Some(format!("{img_prefix_cb}{idx}END").into())
            },
        )
        .add_handler(
            vec!["iframe"],
            move |_handlers: &dyn htmd::element_handler::Handlers, el: &htmd::Element<'_>| {
                let src = get_attr(el, "src");
                if !src.trim().is_empty() && !has_uri_scheme(&src) {
                    let idx = if let Ok(mut list) = iframe_entries_cb.lock() {
                        let idx = list.len();
                        list.push(src);
                        idx
                    } else {
                        return Some(String::new().into());
                    };
                    Some(format!("\n\n{iframe_prefix_cb}{idx}END\n\n").into())
                } else {
                    Some(String::new().into())
                }
            },
        )
        .build();

    let raw_md = match converter.convert(html) {
        Ok(md) => md,
        Err(_) => {
            drop(converter);
            let title = captured_title.lock().ok().and_then(|mut g| g.take());
            // Never pass raw HTML straight into markdown::parse on conversion error.
            return (format!("```\n{}\n```", sanitize_markdown_text(html)), title);
        }
    };
    drop(converter);

    let title = captured_title.lock().ok().and_then(|mut g| g.take());
    let img_list = img_entries
        .lock()
        .map(|mut g| std::mem::take(&mut *g))
        .unwrap_or_default();
    let iframe_list = iframe_entries
        .lock()
        .map(|mut g| std::mem::take(&mut *g))
        .unwrap_or_default();

    // Post-process image placeholders via indexed side table.
    let mut md = String::with_capacity(raw_md.len());
    let mut rest = raw_md.as_str();
    while let Some(pos) = rest.find(&img_prefix) {
        md.push_str(&rest[..pos]);
        let after = &rest[pos + img_prefix.len()..];
        if let Some(end) = after.find("END")
            && let Ok(idx) = after[..end].parse::<usize>()
            && let Some((src, alt)) = img_list.get(idx)
        {
            if let Some(out_imgs) = images.as_deref_mut()
                && let Some(path) = resolve_local_ref(base_dir, src)
                && let Ok(bytes) = read_file_capped(fs, &path, Some(base_dir), MAX_LOCAL_MEDIA_BYTES)
            {
                let key = format!("local-img-{}", out_imgs.len());
                out_imgs.insert(key.clone(), bytes);
                let safe_alt = escape_md_inline(alt.trim());
                md.push_str(&format!("![{safe_alt}]({key})"));
            } else if !alt.trim().is_empty() {
                md.push_str(&format!("\\[Image: {}\\]", escape_md_inline(alt.trim())));
            } else if !src.trim().is_empty() {
                md.push_str(&format!("\\[Image: {}\\]", escape_md_inline(src.trim())));
            }
            rest = &after[end + 3..];
        } else {
            md.push_str(&img_prefix);
            rest = after;
        }
    }
    md.push_str(rest);

    // Post-process local iframe placeholders with strict containment, depth, and cycle guards.
    let mut final_md = String::with_capacity(md.len());
    let mut rest = md.as_str();
    while let Some(pos) = rest.find(&iframe_prefix) {
        final_md.push_str(&rest[..pos]);
        let after = &rest[pos + iframe_prefix.len()..];
        if let Some(end) = after.find("END")
            && let Ok(idx) = after[..end].parse::<usize>()
            && let Some(src) = iframe_list.get(idx)
        {
            let safe_src = escape_md_inline(src.trim());
            let replacement = if depth >= MAX_IFRAME_DEPTH {
                format!("> \\[Embedded frame omitted (max depth): {safe_src}\\]")
            } else if let Some(target_path) = resolve_local_ref(base_dir, src) {
                if visited.contains(&target_path) {
                    format!("> \\[Embedded frame cycle skipped: {safe_src}\\]")
                } else if let Ok(bytes) =
                    read_file_capped(fs, &target_path, Some(base_dir), MAX_IFRAME_BYTES)
                {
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
                        .0
                    } else {
                        format!("```\n{}\n```", sanitize_markdown_text(&inner_text))
                    };
                    format!("> **Embedded:** `{safe_src}`\n\n{rendered}")
                } else {
                    format!("> \\[Embedded frame not found: {safe_src}\\]")
                }
            } else {
                format!("> \\[Blocked external or out-of-scope frame: {safe_src}\\]")
            };
            final_md.push_str(&replacement);
            rest = &after[end + 3..];
        } else {
            final_md.push_str(&iframe_prefix);
            rest = after;
        }
    }
    final_md.push_str(rest);

    (sanitize_markdown_text(&final_md), title)
}

struct HtmlParsedPayload {
    doc: ParsedMarkdownDoc,
    title: Option<String>,
    #[cfg(feature = "image")]
    local_images: HashMap<String, LocalImageHandle>,
}

#[derive(Default)]
enum HtmlState {
    #[default]
    Loading,
    Progress {
        loaded: u64,
        total: Option<u64>,
    },
    Parsing,
    TooLarge {
        file_size: u64,
        limit_bytes: u64,
    },
    Ready {
        doc: Box<ParsedMarkdownDoc>,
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
    doc_view: MarkdownDocView,
}

impl HtmlInstance {
    fn doc(&self) -> Option<&ParsedMarkdownDoc> {
        match &self.state {
            HtmlState::Ready { doc, .. } => Some(doc.as_ref()),
            _ => None,
        }
    }
}

impl PreviewInstance for HtmlInstance {
    fn start(&mut self, ctx: &PreviewContext) -> Task<PreviewEvent> {
        self.doc_view.reset(ctx.scroll_id.clone());
        self.state = HtmlState::Loading;
        load_document_task(ctx, false)
    }

    fn set_modifiers(&mut self, modifiers: Modifiers) {
        self.doc_view.cursor.modifiers = modifiers;
    }

    fn has_selection(&self) -> bool {
        self.doc_view.cursor.has_selection()
    }

    fn clear_selection(&mut self) {
        self.doc_view.cursor.clear_selection();
    }

    fn save_state(&self) -> Option<PreviewViewerState> {
        self.doc_view.save_state(self.doc().is_some())
    }

    fn restore_state(
        &mut self,
        ctx: &PreviewContext,
        state: PreviewViewerState,
    ) -> Task<PreviewEvent> {
        let doc = match &self.state {
            HtmlState::Ready { doc, .. } => Some(doc.as_ref()),
            _ => None,
        };
        match doc {
            Some(d) => self.doc_view.apply_saved_state(d, ctx.generation, state),
            None => {
                self.doc_view.pending_restore = Some(state);
                Task::none()
            }
        }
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
                self.state = HtmlState::Parsing;
                let fs = Arc::clone(&ctx.fs);
                let doc_path = ctx.path.clone();
                let cancel = Arc::clone(&ctx.cancel);
                run_preview_worker(generation, move || {
                    if cancel.load(Ordering::Acquire) {
                        return PreviewEvent::LoadError {
                            generation,
                            message: "Cancelled".to_string(),
                        };
                    }
                    let html = String::from_utf8_lossy(&bytes);
                    let base_dir = doc_path.parent().unwrap_or_else(|| Path::new("/"));
                    let mut visited = HashSet::new();
                    visited.insert(normalize_path(&doc_path));
                    let mut raw_images = HashMap::new();
                    let (markdown, title) = convert_html_safely(
                        fs.as_ref(),
                        base_dir,
                        &html,
                        0,
                        &mut visited,
                        Some(&mut raw_images),
                    );
                    if cancel.load(Ordering::Acquire) {
                        return PreviewEvent::LoadError {
                            generation,
                            message: "Cancelled".to_string(),
                        };
                    }
                    let doc = parse_markdown_off_ui(&markdown);
                    #[cfg(feature = "image")]
                    let local_images: HashMap<String, LocalImageHandle> = raw_images
                        .into_iter()
                        .map(|(k, img_bytes)| {
                            let is_svg = img_bytes
                                .iter()
                                .take(512)
                                .copied()
                                .collect::<Vec<u8>>()
                                .windows(4)
                                .any(|w| w.eq_ignore_ascii_case(b"<svg"));
                            let handle = if is_svg {
                                LocalImageHandle::Svg(iced::widget::svg::Handle::from_memory(
                                    img_bytes,
                                ))
                            } else if let Ok(decoded) = image::load_from_memory(&img_bytes) {
                                let rgba = decoded.to_rgba8();
                                LocalImageHandle::Raster(iced::widget::image::Handle::from_rgba(
                                    rgba.width(),
                                    rgba.height(),
                                    rgba.into_raw(),
                                ))
                            } else {
                                LocalImageHandle::Raster(iced::widget::image::Handle::from_bytes(
                                    img_bytes,
                                ))
                            };
                            (k, handle)
                        })
                        .collect();

                    PreviewEvent::Opaque {
                        generation,
                        payload: Arc::new(Mutex::new(Some(HtmlParsedPayload {
                            doc,
                            title,
                            #[cfg(feature = "image")]
                            local_images,
                        }))),
                    }
                })
            }
            PreviewEvent::Opaque {
                generation,
                payload,
            } if generation == ctx.generation => {
                if let Some(parsed) = payload
                    .downcast_ref::<Mutex<Option<HtmlParsedPayload>>>()
                    .and_then(|m| m.lock().ok().and_then(|mut g| g.take()))
                {
                    self.doc_view.cursor.reset();
                    let restore_task = self
                        .doc_view
                        .pending_restore
                        .take()
                        .map(|st| self.doc_view.apply_saved_state(&parsed.doc, generation, st))
                        .unwrap_or_else(Task::none);
                    self.state = HtmlState::Ready {
                        doc: Box::new(parsed.doc),
                        title: parsed.title,
                        #[cfg(feature = "image")]
                        local_images: parsed.local_images,
                    };
                    return restore_task;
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
            other => {
                let doc = match &self.state {
                    HtmlState::Ready { doc, .. } => Some(doc.as_ref()),
                    _ => None,
                };
                self.doc_view.handle_cursor_event(doc, &other);
                Task::none()
            }
        }
    }

    fn scroll_by(&mut self, _ctx: &PreviewContext, delta_y: f32) -> Task<PreviewEvent> {
        self.doc_view.scroll_by(delta_y)
    }

    fn handle_key(
        &mut self,
        _ctx: &PreviewContext,
        key: &Key,
        modifiers: Modifiers,
    ) -> (bool, Task<PreviewEvent>) {
        let doc = match &self.state {
            HtmlState::Ready { doc, .. } => Some(doc.as_ref()),
            _ => None,
        };
        self.doc_view.handle_key(doc, key, modifiers)
    }

    fn view(
        &self,
        palette: AppPalette,
        fonts: crate::PreviewFonts<'_>,
    ) -> Element<'_, PreviewEvent> {
        match &self.state {
            HtmlState::Loading => centered_message("Loading HTML...", palette),
            HtmlState::Parsing => centered_message("Parsing HTML...", palette),
            HtmlState::Progress { loaded, total } => {
                let msg = match total {
                    Some(t) => format!(
                        "Loading HTML... {} / {}",
                        format_size(*loaded),
                        format_size(*t)
                    ),
                    None => format!("Loading HTML... {}", format_size(*loaded)),
                };
                centered_message(msg, palette)
            }
            HtmlState::TooLarge {
                file_size,
                limit_bytes,
            } => too_large_view(*file_size, *limit_bytes, "HTML file", palette),
            HtmlState::Error(err) => container(
                text(err)
                    .size(13)
                    .color(to_color(palette.danger_fg)),
            )
            .padding(12)
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
            HtmlState::Ready {
                doc,
                #[cfg(feature = "image")]
                local_images,
                ..
            } => self.doc_view.view_doc(
                doc,
                palette,
                fonts,
                #[cfg(feature = "image")]
                Some(local_images),
            ),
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
        if let Some(c) = self.doc_view.cursor_status(self.doc()) {
            parts.push(c);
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
        fs.add_file("/etc/passwd", b"root:x:0:0:secret".to_vec());
        fs.add_file("/secret.txt", b"TOP_SECRET_PARENT".to_vec());

        let html = r#"
            <html>
              <!-- <title>Commented Fake Title</title> -->
              <head><title>Demo &amp; Page</title><style>body { color: red; }</style></head>
              <body>
                <h1>Hello</h1>
                <script>alert("secret_js_token")</script>
                <p>Safe <a href="https://example.com">link</a> and
                   <a href="javascript:alert(1)">bad</a> and
                   <a href="file:///etc/passwd">local</a>.</p>
                <img src="logo.png" alt="Logo">
                <img src="https://evil.example/track.png" alt="Remote">
                <iframe src="part.html"></iframe>
                <iframe src="/etc/passwd"></iframe>
                <iframe src="file:///etc/passwd"></iframe>
                <iframe src="../secret.txt"></iframe>
                <p>Literal __SOUGHT_IFRAME__(/etc/passwd)__ text</p>
              </body>
            </html>
        "#;

        let mut visited = HashSet::new();
        visited.insert(PathBuf::from("/site/index.html"));
        let mut images = HashMap::new();
        let (md, title) = convert_html_safely(
            &fs,
            Path::new("/site"),
            html,
            0,
            &mut visited,
            Some(&mut images),
        );

        assert_eq!(title.as_deref(), Some("Demo & Page"));
        assert!(md.contains("Hello"));
        assert!(!md.contains("secret_js_token"));
        assert!(!md.contains("color: red"));
        assert!(md.contains("[link](https://example.com)"));
        assert!(!md.contains("javascript:"));
        assert!(!md.contains("file:///etc/passwd"));
        assert!(md.contains("Included frame"));
        assert_eq!(images.len(), 1);
        assert!(md.contains("Image: Remote"));
        // Out-of-scope iframes & raw sentinel injection must NEVER leak external files.
        assert!(!md.contains("root:x:0:0:secret"));
        assert!(!md.contains("TOP_SECRET_PARENT"));
    }

    #[test]
    fn resolve_local_ref_blocks_traversal_absolute_and_schemes() {
        let base = Path::new("/site/sub");
        assert_eq!(
            resolve_local_ref(base, "img/pic.png"),
            Some(PathBuf::from("/site/sub/img/pic.png"))
        );
        assert_eq!(resolve_local_ref(base, "../escape.html"), None);
        assert_eq!(resolve_local_ref(base, "/etc/passwd"), None);
        assert_eq!(resolve_local_ref(base, "file:///etc/passwd"), None);
        assert_eq!(resolve_local_ref(base, "https://example.com/a.png"), None);
        assert_eq!(resolve_local_ref(base, "//example.com/a.png"), None);
        assert_eq!(resolve_local_ref(base, "data:image/png;base64,AA=="), None);
    }

    #[test]
    fn html_iframe_local_images_do_not_collide_with_outer_images() {
        let fs = MockFs::new(true);
        fs.add_file("/site/outer.png", b"OUTER_PNG".to_vec());
        fs.add_file("/site/inner.png", b"INNER_PNG".to_vec());
        fs.add_file(
            "/site/child.html",
            b"<html><body><img src=\"inner.png\" alt=\"Inner\"></body></html>".to_vec(),
        );
        let html = r#"<html><body><img src="outer.png" alt="Outer"><iframe src="child.html"></iframe></body></html>"#;
        let mut visited = HashSet::new();
        visited.insert(PathBuf::from("/site/index.html"));
        let mut images = HashMap::new();
        let (md, _) = convert_html_safely(
            &fs,
            Path::new("/site"),
            html,
            0,
            &mut visited,
            Some(&mut images),
        );
        assert_eq!(images.len(), 2);
        assert_eq!(images.get("local-img-0").map(Vec::as_slice), Some(b"OUTER_PNG".as_slice()));
        assert_eq!(images.get("local-img-1").map(Vec::as_slice), Some(b"INNER_PNG".as_slice()));
        assert!(md.contains("![Outer](local-img-0)"));
        assert!(md.contains("![Inner](local-img-1)"));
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
            flags: sought_fs::EntryFlags::default(),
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
