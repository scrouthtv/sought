use crate::cursor::{
    primary_modifier, SelectableSpansWidget, StyledRun, TextCursorState, TextPos,
};
use crate::registry::{
    PreviewContext, PreviewEvent, PreviewInstance, PreviewModule, SearchOutcome, SearchQuery,
};
use crate::stream::{load_document_task, run_preview_worker, search_utf8_stream};
use crate::styles::{centered_message, to_color, too_large_view};
use iced::advanced::widget::{self as adv_widget, Operation};
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::widget::operation::{self, AbsoluteOffset};
use iced::widget::{column, container, markdown, row, scrollable, text, Id, Space};
use iced::{Color, Element, Font, Length, Padding, Rectangle, Task, Vector};
use sought_config::PreviewViewerState;
use sought_fs::{format_size, FileEntry};
use sought_theme::AppPalette;
use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex};

const MD_OVERSCAN_PX: f32 = 600.0;
/// Bypass height-estimated virtualization for documents up to this many top-level items so
/// normal READMEs/docs use exact native scrolling without spacer-height feedback jitter.
const MD_VIRTUALIZE_THRESHOLD: usize = 400;

/// Built-in Markdown viewer accepting `text/markdown`, `text/x-markdown`, and `.md`/`.markdown` files.
pub struct MarkdownModule;

impl PreviewModule for MarkdownModule {
    fn label(&self) -> &'static str {
        "Markdown"
    }

    fn priority(&self) -> u8 {
        70
    }

    fn accepted_mimes(&self) -> &'static [&'static str] {
        &["text/markdown", "text/x-markdown"]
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
            "md" | "markdown" | "mdown" | "mkd"
        )
    }

    fn create(&self) -> Box<dyn PreviewInstance> {
        Box::new(MarkdownInstance::default())
    }

    fn supports_search(&self, _mime: Option<&str>, _entry: &FileEntry) -> bool {
        true
    }

    fn search_text(
        &self,
        fs: &dyn sought_fs::FileSystem,
        entry: &FileEntry,
        query: &SearchQuery,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<SearchOutcome, String> {
        search_utf8_stream(fs, &entry.path, query, cancel)
    }
}

#[cfg(feature = "image")]
pub(crate) enum LocalImageHandle {
    Raster(iced::widget::image::Handle),
    Svg(iced::widget::svg::Handle),
}

/// Target location of a heading inside a parsed Markdown document for `#slug` navigation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct HeadingAnchor {
    pub(crate) block_idx: usize,
    pub(crate) est_y: f32,
}

/// Pre-parsed, worker-thread-built Markdown representation with precomputed block lengths and
/// per-top-level-item offsets/heights so `view()` can virtualize O(visible) items without
/// blocking the UI thread.
pub(crate) struct ParsedMarkdownDoc {
    pub(crate) items: Vec<markdown::Item>,
    pub(crate) blocks: Vec<String>,
    pub(crate) block_lens: Vec<usize>,
    pub(crate) item_start_block: Vec<usize>,
    pub(crate) item_est_height: Vec<f32>,
    pub(crate) heading_anchors: std::collections::HashMap<String, HeadingAnchor>,
    #[cfg(feature = "code")]
    pub(crate) code_highlights:
        std::collections::HashMap<usize, Vec<Vec<crate::viewers::code::HighlightedSpan>>>,
}

fn spans_to_plain(md_text: &markdown::Text, style: markdown::Style) -> String {
    md_text
        .spans(style)
        .iter()
        .map(|s| s.text.as_ref())
        .collect()
}

fn collect_blocks_for_slice(
    items: &[markdown::Item],
    style: markdown::Style,
    base_block_idx: usize,
    #[cfg(feature = "code")] code_highlights: &mut std::collections::HashMap<
        usize,
        Vec<Vec<crate::viewers::code::HighlightedSpan>>,
    >,
) -> Vec<String> {
    struct BlockCollector {
        blocks: RefCell<Vec<String>>,
        base_block_idx: usize,
        #[cfg(feature = "code")]
        code_highlights: RefCell<
            std::collections::HashMap<usize, Vec<Vec<crate::viewers::code::HighlightedSpan>>>,
        >,
    }

    impl<'a> markdown::Viewer<'a, PreviewEvent> for BlockCollector {
        fn on_link_click(url: markdown::Uri) -> PreviewEvent {
            PreviewEvent::OpenUrl(url.to_string())
        }

        fn heading(
            &self,
            settings: markdown::Settings,
            _level: &'a markdown::HeadingLevel,
            md_text: &'a markdown::Text,
            _index: usize,
        ) -> Element<'a, PreviewEvent> {
            self.blocks
                .borrow_mut()
                .push(spans_to_plain(md_text, settings.style));
            Space::new().into()
        }

        fn paragraph(
            &self,
            settings: markdown::Settings,
            md_text: &markdown::Text,
        ) -> Element<'a, PreviewEvent> {
            self.blocks
                .borrow_mut()
                .push(spans_to_plain(md_text, settings.style));
            Space::new().into()
        }

        fn code_block(
            &self,
            settings: markdown::Settings,
            language: Option<&'a str>,
            _code: &'a str,
            lines: &'a [markdown::Text],
        ) -> Element<'a, PreviewEvent> {
            let mut blocks = self.blocks.borrow_mut();
            let block_start = self.base_block_idx + blocks.len();
            let first_push = blocks.len();
            for line in lines {
                blocks.push(spans_to_plain(line, settings.style));
            }
            #[cfg(feature = "code")]
            if let Some(lang) = language {
                let line_refs: Vec<&str> = blocks[first_push..].iter().map(|s| s.as_str()).collect();
                if let Some(highlighted) =
                    crate::viewers::code::highlight_code_snippet(lang, &line_refs)
                {
                    self.code_highlights
                        .borrow_mut()
                        .insert(block_start, highlighted);
                }
            }
            #[cfg(not(feature = "code"))]
            let _ = (language, block_start, first_push);
            Space::new().into()
        }
    }

    let settings = markdown::Settings::with_text_size(14, style);
    let collector = BlockCollector {
        blocks: RefCell::new(Vec::new()),
        base_block_idx,
        #[cfg(feature = "code")]
        code_highlights: RefCell::new(std::collections::HashMap::new()),
    };
    let _ = markdown::view_with(items, settings, &collector);
    #[cfg(feature = "code")]
    code_highlights.extend(collector.code_highlights.into_inner());
    collector.blocks.into_inner()
}

fn estimate_item_height(item: &markdown::Item, item_blocks: &[String]) -> f32 {
    match item {
        markdown::Item::Heading(level, _) => {
            let base = match level {
                markdown::HeadingLevel::H1 => 42.0,
                markdown::HeadingLevel::H2 => 34.0,
                markdown::HeadingLevel::H3 => 30.0,
                _ => 26.0,
            };
            let chars: usize = item_blocks.iter().map(|b| b.chars().count()).sum();
            base * (chars.max(1).div_ceil(60) as f32) + 12.0
        }
        markdown::Item::CodeBlock { lines, .. } => (lines.len().max(1) as f32) * 20.0 + 28.0,
        markdown::Item::Image { .. } => 180.0,
        _ => {
            if item_blocks.is_empty() {
                24.0
            } else {
                let rows: usize = item_blocks
                    .iter()
                    .map(|b| b.chars().count().max(1).div_ceil(80))
                    .sum();
                rows as f32 * 22.0 + 12.0
            }
        }
    }
}

/// Preprocess raw Markdown before passing it to `iced::widget::markdown::parse`:
///
/// 1. Converts `<br>` / `<br/>` / `<br />` HTML break tags (outside code) into Markdown hard
///    line breaks (`  \n`), because `iced_widget::markdown` ignores `Event::Html`/`InlineHtml`.
/// 2. Converts CommonMark indented code blocks (both top-level and inside list items / blockquotes)
///    into fenced code blocks, because `iced_widget-0.14.2::markdown::parse` only handles
///    `CodeBlockKind::Fenced` and leaks indented code text into subsequent headings.
fn preprocess_markdown(source: &str) -> String {
    let raw_lines: Vec<&str> = source.split('\n').collect();
    let mut out: Vec<String> = Vec::with_capacity(raw_lines.len() + 8);
    let mut i = 0usize;
    let mut in_fence: Option<(char, usize)> = None;
    let mut prev_blank = true;
    // Active list-item content indentation (in columns) when inside a list item, if any.
    let mut active_list_indent: Option<usize> = None;

    while i < raw_lines.len() {
        let raw = raw_lines[i].strip_suffix('\r').unwrap_or(raw_lines[i]);

        // Inside an existing fenced code block: pass through verbatim until its closing fence.
        if let Some((fence_ch, fence_len)) = in_fence {
            out.push(raw.to_string());
            let trimmed = raw.trim_start();
            if is_closing_fence(trimmed, fence_ch, fence_len) {
                in_fence = None;
                prev_blank = false;
            }
            i += 1;
            continue;
        }

        // Split leading blockquote prefix (`> `), preserving it if present.
        let (bq_prefix, rest) = split_blockquote_prefix(raw);

        // Opening fenced code block?
        let trimmed_rest = rest.trim_start();
        if let Some((fence_ch, fence_len)) = parse_opening_fence(trimmed_rest) {
            in_fence = Some((fence_ch, fence_len));
            out.push(raw.to_string());
            prev_blank = false;
            i += 1;
            continue;
        }

        if rest.trim().is_empty() {
            out.push(raw.to_string());
            prev_blank = true;
            i += 1;
            continue;
        }

        // Determine the indentation threshold for an indented code block:
        // - Top-level (or inside blockquote without list): >= 4 columns after a blank line.
        // - Inside a list item: >= list_content_indent + 4 columns after a blank line.
        let lead_cols = leading_columns(rest);
        let effective_list_indent = if bq_prefix.is_empty() {
            active_list_indent
        } else {
            None
        };
        let code_indent_threshold = match effective_list_indent {
            Some(list_indent) => list_indent + 4,
            None => 4,
        };

        if prev_blank && lead_cols >= code_indent_threshold {
            let strip_cols = code_indent_threshold;
            let fence_indent = effective_list_indent.unwrap_or(0);
            let mut block_lines: Vec<String> = Vec::new();
            let mut j = i;
            let mut trailing_blanks = 0usize;

            while j < raw_lines.len() {
                let lraw = raw_lines[j].strip_suffix('\r').unwrap_or(raw_lines[j]);
                let (lbq, lrest) = split_blockquote_prefix(lraw);
                if lbq.trim_end() != bq_prefix.trim_end() {
                    break;
                }
                if lrest.trim().is_empty() {
                    block_lines.push(String::new());
                    trailing_blanks += 1;
                    j += 1;
                    continue;
                }
                if leading_columns(lrest) >= strip_cols {
                    block_lines.push(strip_columns(lrest, strip_cols).to_string());
                    trailing_blanks = 0;
                    j += 1;
                } else {
                    break;
                }
            }

            // Keep trailing blank lines outside the fence.
            let keep_len = block_lines.len().saturating_sub(trailing_blanks);
            let blanks = block_lines.len() - keep_len;
            block_lines.truncate(keep_len);

            let max_ticks = block_lines
                .iter()
                .map(|l| longest_backtick_run(l))
                .max()
                .unwrap_or(0);
            let fence = "`".repeat(max_ticks.max(2) + 1);
            let pad = " ".repeat(fence_indent);
            out.push(format!("{bq_prefix}{pad}{fence}"));
            for bl in &block_lines {
                if bl.is_empty() {
                    out.push(bq_prefix.trim_end().to_string());
                } else {
                    out.push(format!("{bq_prefix}{pad}{bl}"));
                }
            }
            out.push(format!("{bq_prefix}{pad}{fence}"));
            for _ in 0..blanks {
                out.push(bq_prefix.trim_end().to_string());
            }

            prev_blank = blanks > 0;
            i = j;
            continue;
        }

        // Block-level HTML (outside code blocks and not starting with `<br>` or an autolink):
        // emit a visible placeholder instead of letting `iced_widget::markdown` drop it silently.
        if prev_blank && bq_prefix.is_empty() && is_html_block_start(trimmed_rest) {
            let mut j = i;
            while j < raw_lines.len() {
                let lraw = raw_lines[j].strip_suffix('\r').unwrap_or(raw_lines[j]);
                if lraw.trim().is_empty() {
                    break;
                }
                j += 1;
            }
            out.push("*[HTML block omitted]*".to_string());
            prev_blank = false;
            i = j;
            continue;
        }

        // Update active list-item content indentation when seeing list markers or dedented lines.
        if bq_prefix.is_empty() {
            if let Some(content_indent) = parse_list_marker_indent(rest) {
                active_list_indent = Some(content_indent);
            } else if let Some(list_indent) = active_list_indent
                && lead_cols < list_indent
            {
                active_list_indent = None;
            }
        }

        out.push(format!("{bq_prefix}{}", replace_html_tags(rest)));
        prev_blank = false;
        i += 1;
    }

    out.join("\n")
}

fn split_blockquote_prefix(line: &str) -> (&str, &str) {
    let bytes = line.as_bytes();
    let mut pos = 0usize;
    loop {
        let mut p = pos;
        let mut spaces = 0usize;
        while p < bytes.len() && bytes[p] == b' ' && spaces < 3 {
            p += 1;
            spaces += 1;
        }
        if p < bytes.len() && bytes[p] == b'>' {
            p += 1;
            if p < bytes.len() && bytes[p] == b' ' {
                p += 1;
            }
            pos = p;
        } else {
            break;
        }
    }
    (&line[..pos], &line[pos..])
}

fn leading_columns(s: &str) -> usize {
    let mut cols = 0usize;
    for ch in s.chars() {
        match ch {
            ' ' => cols += 1,
            '\t' => cols += 4 - (cols % 4),
            _ => break,
        }
    }
    cols
}

fn strip_columns(s: &str, target: usize) -> &str {
    let mut cols = 0usize;
    let mut idx = 0usize;
    for ch in s.chars() {
        if cols >= target {
            break;
        }
        match ch {
            ' ' => {
                cols += 1;
                idx += ch.len_utf8();
            }
            '\t' => {
                let step = 4 - (cols % 4);
                cols += step;
                idx += ch.len_utf8();
            }
            _ => break,
        }
    }
    &s[idx..]
}

fn longest_backtick_run(s: &str) -> usize {
    let mut best = 0usize;
    let mut cur = 0usize;
    for b in s.bytes() {
        if b == b'`' {
            cur += 1;
            if cur > best {
                best = cur;
            }
        } else {
            cur = 0;
        }
    }
    best
}

fn parse_opening_fence(trimmed: &str) -> Option<(char, usize)> {
    let mut chars = trimmed.chars();
    let ch = chars.next()?;
    if ch != '`' && ch != '~' {
        return None;
    }
    let mut count = 1usize;
    for c in chars {
        if c == ch {
            count += 1;
        } else {
            break;
        }
    }
    if count >= 3 {
        Some((ch, count))
    } else {
        None
    }
}

fn is_closing_fence(trimmed: &str, fence_ch: char, min_len: usize) -> bool {
    let mut count = 0usize;
    for c in trimmed.chars() {
        if c == fence_ch {
            count += 1;
        } else if !c.is_whitespace() {
            return false;
        }
    }
    count >= min_len
}

fn parse_list_marker_indent(line: &str) -> Option<usize> {
    let lead = leading_columns(line);
    let trimmed = line.trim_start();
    // Unordered marker: `- `, `* `, `+ `
    let mut chars = trimmed.chars();
    let first = chars.next()?;
    if matches!(first, '-' | '*' | '+') {
        let rest = &trimmed[first.len_utf8()..];
        let ws = rest.chars().take_while(|c| *c == ' ' || *c == '\t').count();
        if ws >= 1 {
            return Some(lead + 1 + ws);
        }
    }
    // Ordered marker: `<digits>. ` or `<digits>) `
    let digit_len = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digit_len >= 1 && digit_len < trimmed.len() {
        let delim = trimmed.as_bytes()[digit_len];
        if delim == b'.' || delim == b')' {
            let rest = &trimmed[digit_len + 1..];
            let ws = rest.chars().take_while(|c| *c == ' ' || *c == '\t').count();
            if ws >= 1 {
                return Some(lead + digit_len + 1 + ws);
            }
        }
    }
    None
}

/// Returns `true` when `trimmed` opens a CommonMark HTML block (excluding `<br>` breaks
/// and `<scheme://...>` / `<user@host>` autolinks).
fn is_html_block_start(trimmed: &str) -> bool {
    if !trimmed.starts_with('<') || match_br_tag(trimmed).is_some() {
        return false;
    }
    if trimmed.starts_with("<!--") || trimmed.starts_with("<!DOCTYPE") || trimmed.starts_with("<!doctype") {
        return true;
    }
    let Some(tag_len) = match_html_tag(trimmed) else {
        return false;
    };
    // Only treat as a block-level HTML block when the tag is a known block container,
    // so inline HTML starting a paragraph (e.g. `<em>Hello</em> world`) stays inline.
    let inner = trimmed[1..tag_len - 1].trim().trim_start_matches('/').trim_end_matches('/');
    let name = inner
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        name.as_str(),
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "details"
            | "dialog"
            | "dd"
            | "div"
            | "dl"
            | "dt"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hr"
            | "iframe"
            | "li"
            | "main"
            | "nav"
            | "ol"
            | "p"
            | "pre"
            | "script"
            | "section"
            | "style"
            | "summary"
            | "table"
            | "tbody"
            | "td"
            | "tfoot"
            | "th"
            | "thead"
            | "tr"
            | "ul"
    )
}

/// Match a single HTML opening/closing/self-closing tag at the start of `s`,
/// excluding autolinks (`<https://...>`, `<user@example.com>`).
fn match_html_tag(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    if b.len() < 3 || b[0] != b'<' {
        return None;
    }
    let mut i = 1usize;
    if b[i] == b'/' {
        i += 1;
    }
    if i >= b.len() || !b[i].is_ascii_alphabetic() {
        return None;
    }
    let close = s[i..].find('>')?;
    let end = i + close;
    let inner = &s[i..end];
    // Skip URL and email autolinks.
    if inner.contains("://") || inner.contains('@') {
        return None;
    }
    Some(end + 1)
}

/// Replace HTML `<br>`, `<br/>`, `<br />` tags (outside inline backtick code spans) with
/// CommonMark hard line breaks (`  ` at end of line, or `  \n` mid-line), and replace other
/// inline HTML tags with a visible `*[HTML: \<tag>]*` placeholder so nothing is dropped silently.
fn replace_html_tags(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0usize;
    let mut in_code_ticks = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'`' {
            let mut ticks = 0usize;
            while i + ticks < bytes.len() && bytes[i + ticks] == b'`' {
                ticks += 1;
            }
            if in_code_ticks == 0 {
                in_code_ticks = ticks;
            } else if ticks == in_code_ticks {
                in_code_ticks = 0;
            }
            out.push_str(&line[i..i + ticks]);
            i += ticks;
            continue;
        }

        if in_code_ticks == 0 && bytes[i] == b'<' {
            if let Some(tag_len) = match_br_tag(&line[i..]) {
                let after = &line[i + tag_len..];
                if after.trim().is_empty() {
                    out.push_str("  ");
                } else {
                    out.push_str("  \n");
                }
                i += tag_len;
                continue;
            }
            if let Some(tag_len) = match_html_tag(&line[i..]) {
                let tag = &line[i..i + tag_len];
                let escaped = tag.replace('<', "\\<").replace('>', "\\>");
                // Avoid `*...*` delimiters inline so adjacent placeholders cannot accidentally
                // italicize the prose between an opening and closing tag (e.g. `<em>word</em>`).
                out.push_str(&format!("[HTML: {escaped}]"));
                i += tag_len;
                continue;
            }
        }

        let ch = line[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn match_br_tag(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    if b.len() < 4 || b[0] != b'<' {
        return None;
    }
    if !b[1].eq_ignore_ascii_case(&b'b') || !b[2].eq_ignore_ascii_case(&b'r') {
        return None;
    }
    let mut i = 3usize;
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    if i < b.len() && b[i] == b'/' {
        i += 1;
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
    }
    if i < b.len() && b[i] == b'>' {
        Some(i + 1)
    } else {
        None
    }
}

/// Compute a GitHub-compatible heading anchor slug (`github-slugger` rules):
/// lowercase, keep Unicode alphanumerics + `-` + `_`, convert spaces to `-`, and strip other
/// punctuation without collapsing consecutive hyphens.
fn github_slug(heading: &str) -> String {
    let mut out = String::with_capacity(heading.len());
    for ch in heading.trim().chars() {
        if ch == ' ' {
            out.push('-');
        } else if ch == '-' || ch == '_' {
            out.push(ch);
        } else if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
        }
    }
    out
}

/// Percent-decode a `#fragment` (e.g. `#my%20heading` or UTF-8 `%C3%A9`) for anchor lookup.
fn percent_decode_fragment(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| raw.to_string())
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Split a plain-text (non-code, non-link) [`StyledRun`] into prose and bare `http://`/`https://`
/// autolink runs using GFM trailing-punctuation and balanced-bracket rules.
fn autolink_plain_run(run: StyledRun, link_color: Color) -> Vec<StyledRun> {
    let text = &run.text;
    if !text.contains("://") {
        return vec![run];
    }

    let bytes = text.as_bytes();
    let mut out: Vec<StyledRun> = Vec::new();
    let mut cursor = 0usize;
    let mut scan = 0usize;

    while scan + 7 <= bytes.len() {
        let scheme_len = if bytes[scan..].len() >= 8
            && bytes[scan..scan + 8].eq_ignore_ascii_case(b"https://")
        {
            8
        } else if bytes[scan..scan + 7].eq_ignore_ascii_case(b"http://") {
            7
        } else {
            let ch = text[scan..].chars().next().unwrap();
            scan += ch.len_utf8();
            continue;
        };

        // Left boundary: start of run, whitespace, or opening punctuation.
        let left_ok = scan == 0
            || text[..scan].chars().next_back().is_some_and(|c| {
                c.is_whitespace() || matches!(c, '(' | '[' | '{' | '<' | '"' | '\'' | '*' | '_' | '~')
            });
        if !left_ok {
            scan += scheme_len;
            continue;
        }

        // Advance to end of URL token (stop on whitespace, control chars, or angle/quote delimiters).
        let mut end = scan + scheme_len;
        while end < bytes.len() {
            let ch = text[end..].chars().next().unwrap();
            if ch.is_whitespace() || ch.is_control() || matches!(ch, '<' | '>' | '"' | '\u{FFFD}') {
                break;
            }
            end += ch.len_utf8();
        }

        // Trim GFM-style trailing punctuation and unmatched closing brackets.
        let trimmed_end = trim_autolink_trailing(text, scan, end);
        let host_part = &text[scan + scheme_len..trimmed_end];
        let valid_host = !host_part.is_empty()
            && !host_part.starts_with(['.', '/'])
            && host_part.bytes().any(|b| b.is_ascii_alphanumeric());

        if !valid_host {
            scan = end.max(scan + scheme_len);
            continue;
        }

        if scan > cursor {
            out.push(StyledRun {
                text: text[cursor..scan].to_string(),
                font: run.font,
                size: run.size,
                color: run.color,
                link: None,
            });
        }
        let url = text[scan..trimmed_end].to_string();
        out.push(StyledRun {
            text: url.clone(),
            font: run.font,
            size: run.size,
            color: link_color,
            link: Some(url),
        });
        cursor = trimmed_end;
        scan = trimmed_end;
    }

    if out.is_empty() {
        return vec![run];
    }
    if cursor < text.len() {
        out.push(StyledRun {
            text: text[cursor..].to_string(),
            font: run.font,
            size: run.size,
            color: run.color,
            link: None,
        });
    }
    out
}

fn trim_autolink_trailing(text: &str, start: usize, mut end: usize) -> usize {
    loop {
        let slice = &text[start..end];
        let Some(last) = slice.chars().next_back() else {
            break;
        };
        let strip = match last {
            '.' | ',' | '!' | '?' | ':' | ';' | '\'' | '"' | '*' | '_' | '~' => true,
            ')' => slice.bytes().filter(|&b| b == b')').count() > slice.bytes().filter(|&b| b == b'(').count(),
            ']' => slice.bytes().filter(|&b| b == b']').count() > slice.bytes().filter(|&b| b == b'[').count(),
            '}' => slice.bytes().filter(|&b| b == b'}').count() > slice.bytes().filter(|&b| b == b'{').count(),
            _ => false,
        };
        if strip {
            end -= last.len_utf8();
        } else {
            break;
        }
    }
    end
}

fn heading_widget_id(scroll_id: &str, block_idx: usize) -> Id {
    Id::from(format!("{scroll_id}#h-{block_idx}"))
}

/// Widget-tree operation that locates a heading container's exact Y offset inside its scrollable
/// content, falling back to the precomputed estimated Y when the heading is virtualized out.
struct FindHeadingOffsetOp {
    scroll_id: Id,
    heading_id: Id,
    content_top_y: Option<f32>,
    heading_top_y: Option<f32>,
    fallback_y: f32,
}

impl Operation<f32> for FindHeadingOffsetOp {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<f32>)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        _bounds: Rectangle,
        content_bounds: Rectangle,
        _translation: Vector,
        _state: &mut dyn adv_widget::operation::Scrollable,
    ) {
        if id == Some(&self.scroll_id) {
            self.content_top_y = Some(content_bounds.y);
        }
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&self.heading_id) {
            self.heading_top_y = Some(bounds.y);
        }
    }

    fn finish(&self) -> adv_widget::operation::Outcome<f32> {
        let y = match (self.content_top_y, self.heading_top_y) {
            (Some(top), Some(hy)) => (hy - top - 8.0).max(0.0),
            _ => self.fallback_y,
        };
        adv_widget::operation::Outcome::Some(y)
    }
}

/// Parse Markdown source and build precomputed virtualization/cursor metadata off the UI thread.
pub(crate) fn parse_markdown_off_ui(source: &str) -> ParsedMarkdownDoc {
    let normalized = preprocess_markdown(source);
    let items: Vec<markdown::Item> = markdown::parse(&normalized).collect();
    let style = markdown::Style::from_palette(iced::Theme::Dark.palette());
    let mut blocks = Vec::new();
    let mut block_lens = Vec::new();
    let mut item_start_block = Vec::with_capacity(items.len());
    let mut item_est_height = Vec::with_capacity(items.len());
    let mut heading_anchors = std::collections::HashMap::new();
    let mut slug_counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut running_est_y = 0.0f32;
    #[cfg(feature = "code")]
    let mut code_highlights = std::collections::HashMap::new();

    for item in &items {
        let base_idx = blocks.len();
        item_start_block.push(base_idx);
        let sub = collect_blocks_for_slice(
            std::slice::from_ref(item),
            style,
            base_idx,
            #[cfg(feature = "code")]
            &mut code_highlights,
        );
        let est_h = estimate_item_height(item, &sub);
        if matches!(item, markdown::Item::Heading(_, _))
            && let Some(heading_text) = sub.first()
        {
            let base_slug = github_slug(heading_text);
            if !base_slug.is_empty() {
                let count = slug_counts.entry(base_slug.clone()).or_insert(0);
                let slug = if *count == 0 {
                    *count = 1;
                    base_slug
                } else {
                    let mut n = *count;
                    let mut candidate = format!("{base_slug}-{n}");
                    while heading_anchors.contains_key(&candidate) {
                        n += 1;
                        candidate = format!("{base_slug}-{n}");
                    }
                    *count = n + 1;
                    candidate
                };
                heading_anchors.insert(
                    slug,
                    HeadingAnchor {
                        block_idx: base_idx,
                        est_y: running_est_y,
                    },
                );
            }
        }
        item_est_height.push(est_h);
        running_est_y += est_h + 12.0;
        for b in sub {
            block_lens.push(b.chars().count());
            blocks.push(b);
        }
    }

    ParsedMarkdownDoc {
        items,
        blocks,
        block_lens,
        item_start_block,
        item_est_height,
        heading_anchors,
        #[cfg(feature = "code")]
        code_highlights,
    }
}

fn visible_item_range(
    est_heights: &[f32],
    scroll_rel_y: f32,
    vp_h: f32,
) -> (usize, usize, f32, f32) {
    if est_heights.is_empty() {
        return (0, 0, 0.0, 0.0);
    }
    if est_heights.len() <= MD_VIRTUALIZE_THRESHOLD {
        return (0, est_heights.len(), 0.0, 0.0);
    }
    let vp_eff = vp_h.max(400.0);
    let total_est_h: f32 = est_heights.iter().copied().sum();
    let virtual_scroll_y = scroll_rel_y.clamp(0.0, 1.0) * (total_est_h - vp_eff).max(0.0);
    let start_y = (virtual_scroll_y - MD_OVERSCAN_PX).max(0.0);
    let end_y = virtual_scroll_y + vp_eff + MD_OVERSCAN_PX;

    let mut y = 0.0f32;
    let mut first = 0usize;
    let mut first_y = 0.0f32;
    let mut found_first = false;
    let mut last = est_heights.len();
    let mut last_y = 0.0f32;
    let mut found_last = false;

    for (idx, &h) in est_heights.iter().enumerate() {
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
        first = est_heights.len().saturating_sub(1);
        first_y = (y - est_heights[first]).max(0.0);
        last = est_heights.len();
        last_y = y;
    } else if !found_last {
        last = est_heights.len();
        last_y = y;
    }

    let bottom_space = (y - last_y).max(0.0);
    (first, last, first_y, bottom_space)
}

pub(crate) struct SelectableMarkdownViewer<'b> {
    pub(crate) scroll_id: &'b str,
    pub(crate) palette: AppPalette,
    pub(crate) prose_font: Font,
    pub(crate) code_font: Font,
    pub(crate) cursor: &'b TextCursorState,
    pub(crate) block_lens: &'b [usize],
    pub(crate) next_idx: Cell<usize>,
    pub(crate) in_table: Cell<bool>,
    pub(crate) list_depth: Cell<usize>,
    #[cfg(feature = "code")]
    pub(crate) code_highlights: Option<
        &'b std::collections::HashMap<usize, Vec<Vec<crate::viewers::code::HighlightedSpan>>>,
    >,
    #[cfg(feature = "image")]
    pub(crate) local_images: Option<&'b std::collections::HashMap<String, LocalImageHandle>>,
}

impl<'b> SelectableMarkdownViewer<'b> {
    fn render_block<'a>(
        &self,
        md_text: &markdown::Text,
        settings: markdown::Settings,
        default_size: f32,
        default_font: Font,
        bold: bool,
        allow_autolink: bool,
    ) -> Element<'a, PreviewEvent> {
        let idx = self.next_idx.get();
        self.next_idx.set(idx + 1);
        let spans = md_text.spans(settings.style);
        let mut runs: Vec<StyledRun> = Vec::with_capacity(spans.len());
        let mut plain_chars = 0usize;
        for sp in spans.iter() {
            let mut font = sp.font.unwrap_or(default_font);
            if bold {
                font.weight = iced::font::Weight::Bold;
            }
            let size = sp.size.map(|p| p.0).unwrap_or(default_size);
            let color = sp.color.unwrap_or_else(|| to_color(self.palette.view_fg));
            let link = sp.link.as_ref().map(|u| u.to_string());
            plain_chars += sp.text.chars().count();
            let run = StyledRun {
                text: sp.text.as_ref().to_string(),
                font,
                size,
                color,
                link,
            };
            if allow_autolink && run.link.is_none() && sp.highlight.is_none() {
                runs.extend(autolink_plain_run(run, settings.style.link_color));
            } else {
                runs.push(run);
            }
        }
        let line_len = self.block_lens.get(idx).copied().unwrap_or(plain_chars);
        let is_current = idx == self.cursor.cursor.line;
        let cursor_col = is_current.then_some(self.cursor.cursor.col);
        let sel_range = self.cursor.selection_char_range_for_line(idx, line_len);
        let line_h = (default_size * 1.45).max(18.0);
        let mut widget = SelectableSpansWidget::new(
            idx,
            runs,
            default_font,
            default_size,
            line_h,
            text::Wrapping::WordOrGlyph,
            self.palette,
            cursor_col,
            sel_range,
            is_current,
            self.cursor.dragging,
            self.cursor.modifiers,
        );
        if self.in_table.get() {
            widget = widget.shrink_width(true).vertical_band_drag(false);
        }
        widget.into()
    }
}

impl<'a> markdown::Viewer<'a, PreviewEvent> for SelectableMarkdownViewer<'a> {
    fn on_link_click(url: markdown::Uri) -> PreviewEvent {
        PreviewEvent::OpenUrl(url.to_string())
    }

    fn image(
        &self,
        settings: markdown::Settings,
        url: &'a markdown::Uri,
        title: &'a str,
        alt: &markdown::Text,
    ) -> Element<'a, PreviewEvent> {
        #[cfg(feature = "image")]
        if let Some(images) = self.local_images
            && let Some(handle) = images.get(url.as_str())
        {
            return match handle {
                LocalImageHandle::Raster(h) => iced::widget::image(h.clone())
                    .content_fit(iced::ContentFit::Contain)
                    .width(Length::Shrink)
                    .height(Length::Shrink)
                    .into(),
                LocalImageHandle::Svg(h) => iced::widget::svg(h.clone())
                    .content_fit(iced::ContentFit::Contain)
                    .width(Length::Shrink)
                    .height(Length::Shrink)
                    .into(),
            };
        }
        let alt_plain = spans_to_plain(alt, settings.style);
        let label = if !alt_plain.trim().is_empty() {
            format!("[Image: {alt_plain}]")
        } else if !title.trim().is_empty() {
            format!("[Image: {title}]")
        } else {
            format!("[Image: {url}]")
        };
        container(
            text(label)
                .font(self.prose_font)
                .size(settings.text_size.0 * 0.9)
                .color(to_color(self.palette.muted_fg)),
        )
        .padding(Padding::from([4, 8]))
        .into()
    }

    fn heading(
        &self,
        settings: markdown::Settings,
        level: &'a markdown::HeadingLevel,
        md_text: &'a markdown::Text,
        _index: usize,
    ) -> Element<'a, PreviewEvent> {
        let block_idx = self.next_idx.get();
        let base = settings.text_size.0;
        let size = match level {
            markdown::HeadingLevel::H1 => base * 2.0,
            markdown::HeadingLevel::H2 => base * 1.6,
            markdown::HeadingLevel::H3 => base * 1.35,
            markdown::HeadingLevel::H4 => base * 1.15,
            _ => base * 1.05,
        };
        let inner = self.render_block(md_text, settings, size, self.prose_font, true, true);
        container(inner)
            .id(heading_widget_id(self.scroll_id, block_idx))
            .width(Length::Fill)
            .into()
    }

    fn paragraph(
        &self,
        settings: markdown::Settings,
        md_text: &markdown::Text,
    ) -> Element<'a, PreviewEvent> {
        self.render_block(
            md_text,
            settings,
            settings.text_size.0,
            self.prose_font,
            false,
            true,
        )
    }

    fn code_block(
        &self,
        settings: markdown::Settings,
        language: Option<&'a str>,
        _code: &'a str,
        lines: &'a [markdown::Text],
    ) -> Element<'a, PreviewEvent> {
        let block_start_idx = self.next_idx.get();
        let code_size = settings.text_size.0 * 0.92;
        #[cfg(feature = "code")]
        let line_h = (code_size * 1.45).max(18.0);
        #[cfg(feature = "code")]
        let highlighted = self
            .code_highlights
            .and_then(|map| map.get(&block_start_idx));
        #[cfg(feature = "code")]
        let syntax_palette = sought_theme::SyntaxPalette::from_palette(self.palette);

        let mut col = column![].spacing(1).width(Length::Fill);
        let lang_pill: Option<Element<'a, PreviewEvent>> = language
            .and_then(|raw| raw.split(|c: char| c.is_whitespace() || c == ',').next())
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(|lang_token| {
                let pill_bg = if self.palette.is_dark {
                    iced::Color::from_rgba(1.0, 1.0, 1.0, 0.08)
                } else {
                    iced::Color::from_rgba(0.0, 0.0, 0.0, 0.06)
                };
                let pill_fg = to_color(self.palette.muted_fg);
                container(
                    text(lang_token.to_string())
                        .font(self.code_font)
                        .size((settings.text_size.0 * 0.72).max(9.0))
                        .color(pill_fg),
                )
                .padding(Padding::from([1, 6]))
                .style(move |_| container::Style {
                    background: Some(iced::Background::Color(pill_bg)),
                    border: iced::Border {
                        radius: 8.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .into()
            });

        for (line_idx, line) in lines.iter().enumerate() {
            #[cfg(feature = "code")]
            if let Some(spans) = highlighted.and_then(|h| h.get(line_idx))
                && !spans.is_empty()
            {
                let idx = self.next_idx.get();
                self.next_idx.set(idx + 1);
                let plain = spans_to_plain(line, settings.style);
                let mut runs = Vec::with_capacity(spans.len());
                let mut plain_chars = 0usize;
                for sp in spans {
                    let slice = sp.slice(&plain);
                    if slice.is_empty() {
                        continue;
                    }
                    let mut font = self.code_font;
                    if sp.bold {
                        font.weight = iced::font::Weight::Bold;
                    }
                    if sp.italic {
                        font.style = iced::font::Style::Italic;
                    }
                    plain_chars += slice.chars().count();
                    runs.push(StyledRun {
                        text: slice.to_string(),
                        font,
                        size: code_size,
                        color: to_color(sp.role.color(syntax_palette)),
                        link: None,
                    });
                }
                if !runs.is_empty() {
                    let line_len = self.block_lens.get(idx).copied().unwrap_or(plain_chars);
                    let is_current = idx == self.cursor.cursor.line;
                    let cursor_col = is_current.then_some(self.cursor.cursor.col);
                    let sel_range = self.cursor.selection_char_range_for_line(idx, line_len);
                    let mut widget = SelectableSpansWidget::new(
                        idx,
                        runs,
                        self.code_font,
                        code_size,
                        line_h,
                        text::Wrapping::WordOrGlyph,
                        self.palette,
                        cursor_col,
                        sel_range,
                        is_current,
                        self.cursor.dragging,
                        self.cursor.modifiers,
                    );
                    if self.in_table.get() {
                        widget = widget.shrink_width(true).vertical_band_drag(false);
                    }
                    col = col.push(widget);
                    continue;
                }
                // Fall back to empty/plain line if every span sliced empty.
                let line_len = self.block_lens.get(idx).copied().unwrap_or(0);
                let is_current = idx == self.cursor.cursor.line;
                let cursor_col = is_current.then_some(self.cursor.cursor.col);
                let sel_range = self.cursor.selection_char_range_for_line(idx, line_len);
                col = col.push(SelectableSpansWidget::new(
                    idx,
                    Vec::new(),
                    self.code_font,
                    code_size,
                    line_h,
                    text::Wrapping::WordOrGlyph,
                    self.palette,
                    cursor_col,
                    sel_range,
                    is_current,
                    self.cursor.dragging,
                    self.cursor.modifiers,
                ));
                continue;
            }
            #[cfg(not(feature = "code"))]
            let _ = (line_idx, block_start_idx);
            col = col.push(self.render_block(line, settings, code_size, self.code_font, false, false));
        }
        let body: Element<'a, PreviewEvent> = if let Some(pill) = lang_pill {
            iced::widget::stack![
                col,
                container(pill)
                    .width(Length::Fill)
                    .align_x(iced::alignment::Horizontal::Right),
            ]
            .width(Length::Fill)
            .into()
        } else {
            col.into()
        };
        container(body)
            .width(Length::Fill)
            .padding(Padding::from([8, 12]))
            .style(iced::widget::container::rounded_box)
            .into()
    }

    fn unordered_list(
        &self,
        settings: markdown::Settings,
        bullets: &'a [markdown::Bullet],
    ) -> Element<'a, PreviewEvent> {
        let depth = self.list_depth.get();
        let marker = match depth {
            0 => "•",
            1 => "◦",
            2 => "–",
            _ => "▪",
        };
        self.list_depth.set(depth + 1);
        let el = column(bullets.iter().map(|bullet| {
            let prefix: Element<'a, PreviewEvent> = match bullet {
                markdown::Bullet::Point { .. } => text(marker)
                    .font(self.prose_font)
                    .size(settings.text_size)
                    .into(),
                markdown::Bullet::Task { done, .. } => {
                    container(iced::widget::checkbox(*done).size(settings.text_size))
                        .center_y(text::LineHeight::default().to_absolute(settings.text_size))
                        .into()
                }
            };
            let items = match bullet {
                markdown::Bullet::Point { items } | markdown::Bullet::Task { items, .. } => {
                    items.as_slice()
                }
            };
            row![
                prefix,
                markdown::view_with(
                    items,
                    markdown::Settings {
                        spacing: settings.spacing * 0.6,
                        ..settings
                    },
                    self,
                )
            ]
            .spacing(settings.spacing)
            .into()
        }))
        .spacing(settings.spacing * 0.75)
        .padding([0.0, settings.spacing.0])
        .into();
        self.list_depth.set(depth);
        el
    }

    fn ordered_list(
        &self,
        settings: markdown::Settings,
        start: u64,
        bullets: &'a [markdown::Bullet],
    ) -> Element<'a, PreviewEvent> {
        let depth = self.list_depth.get();
        self.list_depth.set(depth + 1);
        let el = markdown::ordered_list(self, settings, start, bullets);
        self.list_depth.set(depth);
        el
    }

    fn quote(
        &self,
        settings: markdown::Settings,
        contents: &'a [markdown::Item],
    ) -> Element<'a, PreviewEvent> {
        let bg = if self.palette.is_dark {
            iced::Color::from_rgba(1.0, 1.0, 1.0, 0.05)
        } else {
            iced::Color::from_rgba(0.0, 0.0, 0.0, 0.04)
        };
        let bar_color = to_color(self.palette.accent).scale_alpha(0.55);
        let inner = row![
            iced::widget::rule::vertical(3).style(move |_| iced::widget::rule::Style {
                color: bar_color,
                radius: 2.0.into(),
                fill_mode: iced::widget::rule::FillMode::Full,
                snap: true,
            }),
            markdown::items(self, settings, contents),
        ]
        .height(Length::Shrink)
        .spacing(settings.spacing.0);
        container(inner)
            .width(Length::Fill)
            .padding(Padding::from([6, 10]))
            .style(move |_| container::Style {
                background: Some(iced::Background::Color(bg)),
                border: iced::Border {
                    radius: 4.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            })
            .into()
    }

    fn table(
        &self,
        settings: markdown::Settings,
        columns: &'a [markdown::Column],
        rows: &'a [markdown::Row],
    ) -> Element<'a, PreviewEvent> {
        let prev = self.in_table.replace(true);
        let el = markdown::table(self, settings, columns, rows);
        self.in_table.set(prev);
        el
    }
}

/// Shared cursor, keyboard navigation, scrolling, and virtualized view controller used by both
/// [`MarkdownInstance`] and `HtmlInstance` (avoiding ~300 lines of duplicated logic).
#[derive(Default)]
pub(crate) struct MarkdownDocView {
    pub(crate) scroll_id: String,
    pub(crate) scroll_y: f32,
    pub(crate) scroll_rel_y: f32,
    pub(crate) viewport_height: f32,
    pub(crate) content_height: f32,
    pub(crate) cursor: TextCursorState,
    pub(crate) pending_restore: Option<PreviewViewerState>,
}

impl MarkdownDocView {
    pub(crate) fn reset(&mut self, scroll_id: String) {
        self.scroll_id = scroll_id;
        self.scroll_y = 0.0;
        self.scroll_rel_y = 0.0;
        self.content_height = 0.0;
        self.cursor.reset();
        self.pending_restore = None;
    }

    pub(crate) fn save_state(&self, has_doc: bool) -> Option<PreviewViewerState> {
        if !has_doc {
            return None;
        }
        let (anchor_line, anchor_col) = self
            .cursor
            .anchor
            .map(|a| (Some(a.line), Some(a.col)))
            .unwrap_or((None, None));
        Some(PreviewViewerState {
            scroll_y_px: self.scroll_y.round() as i32,
            scroll_rel_ppm: (self.scroll_rel_y.clamp(0.0, 1.0) * 1_000_000.0).round() as u32,
            cursor_line: Some(self.cursor.cursor.line),
            cursor_col: Some(self.cursor.cursor.col),
            anchor_line,
            anchor_col,
            ..Default::default()
        })
    }

    pub(crate) fn apply_saved_state(
        &mut self,
        doc: &ParsedMarkdownDoc,
        generation: u64,
        state: PreviewViewerState,
    ) -> Task<PreviewEvent> {
        let count = doc.blocks.len();
        let lens = &doc.block_lens;
        let len_at = |i: usize| lens.get(i).copied().unwrap_or(0);
        if let Some(line) = state.cursor_line {
            let col = state.cursor_col.unwrap_or(0);
            self.cursor.cursor = self.cursor.clamp_pos(TextPos { line, col }, count, len_at);
        }
        if let (Some(al), Some(ac)) = (state.anchor_line, state.anchor_col) {
            let anchor = self
                .cursor
                .clamp_pos(TextPos { line: al, col: ac }, count, len_at);
            self.cursor.anchor = (anchor != self.cursor.cursor).then_some(anchor);
        } else {
            self.cursor.anchor = None;
        }
        self.scroll_y = state.scroll_y_px.max(0) as f32;
        self.scroll_rel_y = (state.scroll_rel_ppm as f32 / 1_000_000.0).clamp(0.0, 1.0);
        crate::stream::deferred_scroll_to(&self.scroll_id, generation, 0.0, self.scroll_y)
    }

    pub(crate) fn scroll_to_anchor(
        &mut self,
        doc: &ParsedMarkdownDoc,
        raw_fragment: &str,
    ) -> Task<PreviewEvent> {
        let frag = raw_fragment.trim().trim_start_matches('#');
        if frag.is_empty() {
            return Task::none();
        }
        let decoded = percent_decode_fragment(frag);
        let lower = decoded.to_lowercase();
        let anchor = doc
            .heading_anchors
            .get(&lower)
            .or_else(|| doc.heading_anchors.get(&github_slug(&decoded)))
            .copied();
        let Some(anchor) = anchor else {
            return Task::none();
        };

        let count = doc.blocks.len();
        if count > 0 {
            let lens = &doc.block_lens;
            self.cursor.preferred_col = None;
            self.cursor.move_to(
                TextPos {
                    line: anchor.block_idx,
                    col: 0,
                },
                false,
                count,
                |i| lens.get(i).copied().unwrap_or(0),
            );
        }

        let scroll_id_str = self.scroll_id.clone();
        let op = FindHeadingOffsetOp {
            scroll_id: Id::from(scroll_id_str.clone()),
            heading_id: heading_widget_id(&scroll_id_str, anchor.block_idx),
            content_top_y: None,
            heading_top_y: None,
            fallback_y: anchor.est_y,
        };
        iced::advanced::widget::operate(op).then(move |y| {
            operation::scroll_to(
                Id::from(scroll_id_str.clone()),
                AbsoluteOffset { x: 0.0, y },
            )
        })
    }

    pub(crate) fn handle_cursor_event(
        &mut self,
        doc: Option<&ParsedMarkdownDoc>,
        event: &PreviewEvent,
    ) -> Task<PreviewEvent> {
        match event {
            PreviewEvent::OpenUrl(url) if url.trim().starts_with('#') => {
                if let Some(d) = doc {
                    return self.scroll_to_anchor(d, url);
                }
                Task::none()
            }
            PreviewEvent::TextCursorPress { line, col, extend } => {
                if let Some(d) = doc {
                    let lens = &d.block_lens;
                    self.cursor.press(*line, *col, *extend, lens.len(), |i| {
                        lens.get(i).copied().unwrap_or(0)
                    });
                }
                Task::none()
            }
            PreviewEvent::TextCursorMultiClick { line, col, clicks } => {
                if let Some(d) = doc
                    && let Some(block_text) = d.blocks.get(*line)
                {
                    self.cursor
                        .select_multi_click(*line, *col, *clicks, d.blocks.len(), block_text);
                }
                Task::none()
            }
            PreviewEvent::TextCursorDrag { line, col } => {
                if let Some(d) = doc {
                    let lens = &d.block_lens;
                    self.cursor.drag(*line, *col, lens.len(), |i| {
                        lens.get(i).copied().unwrap_or(0)
                    });
                }
                Task::none()
            }
            PreviewEvent::CursorDragEnd => {
                self.cursor.drag_end();
                Task::none()
            }
            PreviewEvent::Scrolled(vp) => {
                self.scroll_y = vp.absolute_offset().y;
                self.scroll_rel_y = vp.relative_offset().y;
                self.viewport_height = vp.bounds().height;
                self.content_height = vp.content_bounds().height;
                Task::none()
            }
            _ => Task::none(),
        }
    }

    pub(crate) fn scroll_by(&mut self, delta_y: f32) -> Task<PreviewEvent> {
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
        self.scroll_rel_y = if max_scroll > 0.0 {
            (new_y / max_scroll).clamp(0.0, 1.0)
        } else {
            0.0
        };
        operation::scroll_to(
            Id::from(self.scroll_id.clone()),
            AbsoluteOffset { x: 0.0, y: new_y },
        )
    }

    fn ensure_cursor_visible(&self, block_count: usize) -> Task<PreviewEvent> {
        if block_count == 0 || self.content_height <= 0.0 {
            return Task::none();
        }
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };
        let approx_y =
            (self.cursor.cursor.line as f32 / block_count.max(1) as f32) * self.content_height;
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

    pub(crate) fn handle_key(
        &mut self,
        doc: Option<&ParsedMarkdownDoc>,
        key: &Key,
        modifiers: Modifiers,
    ) -> (bool, Task<PreviewEvent>) {
        let Some(doc) = doc else {
            return (false, Task::none());
        };
        let count = doc.blocks.len();
        if count == 0 {
            return (false, Task::none());
        }
        let lens = &doc.block_lens;
        let len_fn = |i: usize| lens.get(i).copied().unwrap_or(0);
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
                Key::Named(Named::ArrowLeft) => {
                    self.cursor.step_left(false, count, len_fn);
                    return (true, self.ensure_cursor_visible(count));
                }
                Key::Named(Named::ArrowRight) => {
                    self.cursor.step_right(false, count, len_fn);
                    return (true, self.ensure_cursor_visible(count));
                }
                Key::Named(Named::ArrowUp) => {
                    self.cursor.step_vertical(-1, false, count, len_fn);
                    return (true, self.ensure_cursor_visible(count));
                }
                Key::Named(Named::ArrowDown) => {
                    self.cursor.step_vertical(1, false, count, len_fn);
                    return (true, self.ensure_cursor_visible(count));
                }
                Key::Named(Named::PageUp) => {
                    self.cursor.step_vertical(-5, false, count, len_fn);
                    return (true, self.ensure_cursor_visible(count));
                }
                Key::Named(Named::PageDown) => {
                    self.cursor.step_vertical(5, false, count, len_fn);
                    return (true, self.ensure_cursor_visible(count));
                }
                Key::Named(Named::Home) => {
                    self.cursor.preferred_col = None;
                    let line = self.cursor.cursor.line;
                    self.cursor
                        .move_to(TextPos { line, col: 0 }, false, count, len_fn);
                    return (true, self.ensure_cursor_visible(count));
                }
                Key::Named(Named::End) => {
                    self.cursor.preferred_col = None;
                    let line = self.cursor.cursor.line;
                    let col = len_fn(line);
                    self.cursor
                        .move_to(TextPos { line, col }, false, count, len_fn);
                    return (true, self.ensure_cursor_visible(count));
                }
                _ => return (false, Task::none()),
            }
        }

        if modifiers == Modifiers::SHIFT {
            match key {
                Key::Named(Named::ArrowLeft) => {
                    self.cursor.step_left(true, count, len_fn);
                    return (true, self.ensure_cursor_visible(count));
                }
                Key::Named(Named::ArrowRight) => {
                    self.cursor.step_right(true, count, len_fn);
                    return (true, self.ensure_cursor_visible(count));
                }
                Key::Named(Named::ArrowUp) => {
                    self.cursor.step_vertical(-1, true, count, len_fn);
                    return (true, self.ensure_cursor_visible(count));
                }
                Key::Named(Named::ArrowDown) => {
                    self.cursor.step_vertical(1, true, count, len_fn);
                    return (true, self.ensure_cursor_visible(count));
                }
                Key::Named(Named::PageUp) => {
                    self.cursor.step_vertical(-5, true, count, len_fn);
                    return (true, self.ensure_cursor_visible(count));
                }
                Key::Named(Named::PageDown) => {
                    self.cursor.step_vertical(5, true, count, len_fn);
                    return (true, self.ensure_cursor_visible(count));
                }
                Key::Named(Named::Home) => {
                    self.cursor.preferred_col = None;
                    let line = self.cursor.cursor.line;
                    self.cursor
                        .move_to(TextPos { line, col: 0 }, true, count, len_fn);
                    return (true, self.ensure_cursor_visible(count));
                }
                Key::Named(Named::End) => {
                    self.cursor.preferred_col = None;
                    let line = self.cursor.cursor.line;
                    let col = len_fn(line);
                    self.cursor
                        .move_to(TextPos { line, col }, true, count, len_fn);
                    return (true, self.ensure_cursor_visible(count));
                }
                _ => return (false, Task::none()),
            }
        }

        if modifiers == primary || modifiers == Modifiers::CTRL {
            match key {
                Key::Named(Named::Home) => {
                    self.cursor.preferred_col = None;
                    self.cursor
                        .move_to(TextPos::default(), false, count, len_fn);
                    return (true, self.ensure_cursor_visible(count));
                }
                Key::Named(Named::End) => {
                    self.cursor.preferred_col = None;
                    let last = count - 1;
                    self.cursor.move_to(
                        TextPos {
                            line: last,
                            col: len_fn(last),
                        },
                        false,
                        count,
                        len_fn,
                    );
                    return (true, self.ensure_cursor_visible(count));
                }
                Key::Named(Named::ArrowLeft) => {
                    let cur = doc
                        .blocks
                        .get(self.cursor.cursor.line)
                        .map(|s| s.as_str())
                        .unwrap_or("");
                    self.cursor.step_word_left(false, count, cur, len_fn);
                    return (true, self.ensure_cursor_visible(count));
                }
                Key::Named(Named::ArrowRight) => {
                    let cur = doc
                        .blocks
                        .get(self.cursor.cursor.line)
                        .map(|s| s.as_str())
                        .unwrap_or("");
                    self.cursor.step_word_right(false, count, cur, len_fn);
                    return (true, self.ensure_cursor_visible(count));
                }
                Key::Character(c) if c.eq_ignore_ascii_case("a") && modifiers == primary => {
                    self.cursor.select_all(count, len_fn);
                    return (true, Task::none());
                }
                Key::Character(c) if c.eq_ignore_ascii_case("c") && modifiers == primary => {
                    if let Some(selected) =
                        self.cursor.selected_text(count, |i| doc.blocks[i].as_str())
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
                    self.cursor.move_to(TextPos::default(), true, count, len_fn);
                    return (true, self.ensure_cursor_visible(count));
                }
                Key::Named(Named::End) => {
                    self.cursor.preferred_col = None;
                    let last = count - 1;
                    self.cursor.move_to(
                        TextPos {
                            line: last,
                            col: len_fn(last),
                        },
                        true,
                        count,
                        len_fn,
                    );
                    return (true, self.ensure_cursor_visible(count));
                }
                Key::Named(Named::ArrowLeft) => {
                    let cur = doc
                        .blocks
                        .get(self.cursor.cursor.line)
                        .map(|s| s.as_str())
                        .unwrap_or("");
                    self.cursor.step_word_left(true, count, cur, len_fn);
                    return (true, self.ensure_cursor_visible(count));
                }
                Key::Named(Named::ArrowRight) => {
                    let cur = doc
                        .blocks
                        .get(self.cursor.cursor.line)
                        .map(|s| s.as_str())
                        .unwrap_or("");
                    self.cursor.step_word_right(true, count, cur, len_fn);
                    return (true, self.ensure_cursor_visible(count));
                }
                _ => return (false, Task::none()),
            }
        }

        (false, Task::none())
    }

    pub(crate) fn markdown_style_for_fonts(
        palette: AppPalette,
        fonts: crate::PreviewFonts<'_>,
    ) -> (markdown::Style, Font, Font, f32) {
        let md_theme = if palette.is_dark {
            iced::Theme::Dark
        } else {
            iced::Theme::Light
        };
        let prose_font = crate::resolve_font(fonts.prose, Font::DEFAULT);
        let code_font = crate::resolve_font(fonts.code, Font::MONOSPACE);
        let text_size = (fonts.prose.clamped_size() as f32).max(10.0);
        let mut style = markdown::Style::from_palette(md_theme.palette());
        style.font = prose_font;
        style.inline_code_font = code_font;
        style.code_block_font = code_font;
        (style, prose_font, code_font, text_size)
    }

    pub(crate) fn view_doc<'a>(
        &'a self,
        doc: &'a ParsedMarkdownDoc,
        palette: AppPalette,
        fonts: crate::PreviewFonts<'_>,
        #[cfg(feature = "image")] local_images: Option<
            &'a std::collections::HashMap<String, LocalImageHandle>,
        >,
    ) -> Element<'a, PreviewEvent> {
        let (style, prose_font, code_font, text_size) =
            Self::markdown_style_for_fonts(palette, fonts);
        let settings = markdown::Settings::with_text_size(text_size, style);

        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };
        let (first, last, top_space, bottom_space) =
            visible_item_range(&doc.item_est_height, self.scroll_rel_y, vp_h);
        let start_block = doc.item_start_block.get(first).copied().unwrap_or(0);

        let viewer = SelectableMarkdownViewer {
            scroll_id: &self.scroll_id,
            palette,
            prose_font,
            code_font,
            cursor: &self.cursor,
            block_lens: &doc.block_lens,
            next_idx: Cell::new(start_block),
            in_table: Cell::new(false),
            list_depth: Cell::new(0),
            #[cfg(feature = "code")]
            code_highlights: Some(&doc.code_highlights),
            #[cfg(feature = "image")]
            local_images,
        };
        let visible_content = markdown::view_with(&doc.items[first..last], settings, &viewer);

        let mut list = column![].width(Length::Fill);
        if top_space > 0.0 {
            list = list.push(Space::new().height(top_space));
        }
        list = list.push(visible_content);
        if bottom_space > 0.0 {
            list = list.push(Space::new().height(bottom_space));
        }

        scrollable(container(list).padding(Padding::from([12, 16])).width(Length::Fill))
            .id(self.scroll_id.clone())
            .on_scroll(PreviewEvent::Scrolled)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    pub(crate) fn cursor_status(&self, doc: Option<&ParsedMarkdownDoc>) -> Option<String> {
        let doc = doc?;
        if doc.blocks.is_empty() {
            return None;
        }
        let pos = format!(
            "Blk {}, Col {}",
            self.cursor.cursor.line + 1,
            self.cursor.cursor.col + 1
        );
        if self.cursor.has_selection() {
            let sel = self
                .cursor
                .selected_char_count(|i| doc.block_lens.get(i).copied().unwrap_or(0));
            Some(format!("{pos}  |  Sel {sel} chars"))
        } else {
            Some(pos)
        }
    }
}

struct MarkdownParsedPayload(Mutex<Option<ParsedMarkdownDoc>>);

#[derive(Default)]
enum MarkdownState {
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
    Ready(ParsedMarkdownDoc),
    Error(String),
}

#[derive(Default)]
struct MarkdownInstance {
    state: MarkdownState,
    bytes_len: u64,
    doc_view: MarkdownDocView,
}

impl MarkdownInstance {
    fn doc(&self) -> Option<&ParsedMarkdownDoc> {
        match &self.state {
            MarkdownState::Ready(doc) => Some(doc),
            _ => None,
        }
    }
}

impl PreviewInstance for MarkdownInstance {
    fn start(&mut self, ctx: &PreviewContext) -> Task<PreviewEvent> {
        self.doc_view.reset(ctx.scroll_id.clone());
        self.state = MarkdownState::Loading;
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

    fn set_viewport_height(&mut self, height: f32) {
        self.doc_view.viewport_height = height.max(0.0);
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
            MarkdownState::Ready(d) => Some(d),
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
                self.state = MarkdownState::Progress {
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
                self.state = MarkdownState::TooLarge {
                    file_size,
                    limit_bytes,
                };
                Task::none()
            }
            PreviewEvent::DocumentLoaded { generation, bytes } if generation == ctx.generation => {
                self.bytes_len = bytes.len() as u64;
                self.state = MarkdownState::Parsing;
                let cancel = Arc::clone(&ctx.cancel);
                run_preview_worker(generation, move || {
                    if cancel.load(std::sync::atomic::Ordering::Acquire) {
                        return PreviewEvent::LoadError {
                            generation,
                            message: "Cancelled".to_string(),
                        };
                    }
                    let source = String::from_utf8_lossy(&bytes);
                    let doc = parse_markdown_off_ui(&source);
                    PreviewEvent::Opaque {
                        generation,
                        payload: Arc::new(MarkdownParsedPayload(Mutex::new(Some(doc)))),
                    }
                })
            }
            PreviewEvent::Opaque {
                generation,
                payload,
            } if generation == ctx.generation => {
                if let Some(parsed) = payload
                    .downcast_ref::<MarkdownParsedPayload>()
                    .and_then(|p| p.0.lock().ok().and_then(|mut g| g.take()))
                {
                    self.doc_view.cursor.reset();
                    let restore_task = self
                        .doc_view
                        .pending_restore
                        .take()
                        .map(|st| self.doc_view.apply_saved_state(&parsed, generation, st))
                        .unwrap_or_else(Task::none);
                    self.state = MarkdownState::Ready(parsed);
                    return restore_task;
                }
                Task::none()
            }
            PreviewEvent::LoadError {
                generation,
                message,
            } if generation == ctx.generation => {
                if message != "Cancelled" {
                    self.state = MarkdownState::Error(message);
                }
                Task::none()
            }
            PreviewEvent::ForceLoad => {
                self.state = MarkdownState::Loading;
                load_document_task(ctx, true)
            }
            other => {
                let doc = match &self.state {
                    MarkdownState::Ready(d) => Some(d),
                    _ => None,
                };
                self.doc_view.handle_cursor_event(doc, &other)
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
            MarkdownState::Ready(d) => Some(d),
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
            MarkdownState::Loading => centered_message("Loading markdown...", palette),
            MarkdownState::Parsing => centered_message("Parsing markdown...", palette),
            MarkdownState::Progress { loaded, total } => {
                let msg = match total {
                    Some(t) => format!(
                        "Loading markdown... {} / {}",
                        format_size(*loaded),
                        format_size(*t)
                    ),
                    None => format!("Loading markdown... {}", format_size(*loaded)),
                };
                centered_message(msg, palette)
            }
            MarkdownState::TooLarge {
                file_size,
                limit_bytes,
            } => too_large_view(*file_size, *limit_bytes, "markdown file", palette),
            MarkdownState::Error(err) => container(
                text(err)
                    .size(13)
                    .color(to_color(palette.danger_fg)),
            )
            .padding(12)
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
            MarkdownState::Ready(doc) => self.doc_view.view_doc(
                doc,
                palette,
                fonts,
                #[cfg(feature = "image")]
                None,
            ),
        }
    }

    fn status_text(&self) -> String {
        let base = if self.bytes_len > 0 {
            format_size(self.bytes_len)
        } else {
            String::new()
        };
        match self.doc_view.cursor_status(self.doc()) {
            Some(c) if !base.is_empty() => format!("{base}  |  {c}"),
            Some(c) => c,
            None => base,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_ctx() -> PreviewContext {
        let fs: Arc<dyn sought_fs::FileSystem> = Arc::new(sought_fs::MockFs::new(true));
        PreviewContext {
            fs,
            path: std::path::PathBuf::from("/README.md"),
            mime: Some("text/markdown".to_string()),
            size_bytes: Some(64),
            modified: None,
            config: sought_config::PreviewConfig::default(),
            generation: 1,
            cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            scroll_id: "md-test-scroll".to_string(),
        }
    }

    #[test]
    fn markdown_block_extraction_selection_and_escape() {
        let mut inst = MarkdownInstance::default();
        let ctx = test_ctx();
        let source = "# Heading\n\nParagraph with [link](https://example.com) text.\n\n- First item\n- Second item\n";
        let parsed = parse_markdown_off_ui(source);
        let _ = inst.update(
            &ctx,
            PreviewEvent::Opaque {
                generation: 1,
                payload: Arc::new(MarkdownParsedPayload(Mutex::new(Some(parsed)))),
            },
        );
        let doc = inst.doc().expect("ready");
        assert!(doc.blocks.len() >= 4);
        assert_eq!(doc.blocks[0], "Heading");
        assert_eq!(doc.block_lens[0], 7);

        let _ = inst.handle_key(&ctx, &Key::Named(Named::End), Modifiers::SHIFT);
        let doc = inst.doc().unwrap();
        assert_eq!(
            inst.doc_view
                .cursor
                .selected_text(doc.blocks.len(), |i| doc.blocks[i].as_str())
                .as_deref(),
            Some("Heading")
        );

        let (handled, _) = inst.handle_key(&ctx, &Key::Named(Named::Escape), Modifiers::empty());
        assert!(handled);
        assert!(!inst.doc_view.cursor.has_selection());
        let (handled, _) = inst.handle_key(&ctx, &Key::Named(Named::Escape), Modifiers::empty());
        assert!(!handled);
    }

    #[test]
    fn preprocess_fences_indented_code_block_inside_blockquote() {
        let src = "> Here's some example code:\n>\n>     return shell_exec(\"echo $input\");\n>\n> After code.\n";
        let out = preprocess_markdown(src);
        assert!(
            out.contains("> ```\n> return shell_exec(\"echo $input\");\n> ```"),
            "indented code inside blockquote should be fenced with blockquote prefix: {out:?}"
        );

        let doc = parse_markdown_off_ui(src);
        assert_eq!(
            doc.items.len(),
            1,
            "blockquote should remain a single Item::Quote, got {} items",
            doc.items.len()
        );
        match &doc.items[0] {
            markdown::Item::Quote(contents) => {
                let has_code = contents.iter().any(|it| {
                    matches!(it, markdown::Item::CodeBlock { lines, .. } if lines.len() == 1)
                });
                assert!(has_code, "expected 1-line Item::CodeBlock inside quote");
            }
            other => panic!("expected Item::Quote, got {other:?}"),
        }
    }

    #[test]
    fn preprocess_converts_br_tags_and_indented_code_blocks() {
        let src = "First<br>Second<br />Third\n`keep <br> inside code`\n\n    <html>\n      <head/>\n    </html>\n\n---\n";
        let out = preprocess_markdown(src);
        assert!(out.contains("First  \nSecond  \nThird"), "unexpected br output: {out:?}");
        assert!(out.contains("`keep <br> inside code`"), "code span should stay verbatim: {out:?}");
        assert!(out.contains("```\n<html>\n  <head/>\n</html>\n```"), "indented code should be fenced: {out:?}");

        let doc = parse_markdown_off_ui(src);
        let has_code_block = doc.items.iter().any(|it| matches!(it, markdown::Item::CodeBlock { lines, .. } if lines.len() == 3));
        assert!(has_code_block, "expected parsed 3-line Item::CodeBlock");
    }

    #[test]
    fn preprocess_replaces_omitted_html_with_placeholders_and_preserves_autolinks() {
        let src = "This <em>word</em> is html.\n<https://example.com> <user@example.com>\n\n<div>\n  <p>inside</p>\n</div>\n";
        let out = preprocess_markdown(src);
        assert!(out.contains("[HTML: \\<em\\>]word[HTML: \\</em\\>]"), "unexpected inline html placeholder: {out:?}");
        assert!(out.contains("<https://example.com> <user@example.com>"), "autolinks must stay intact: {out:?}");
        assert!(out.contains("*[HTML block omitted]*"), "expected block html placeholder: {out:?}");
        assert!(!out.contains("<div>"), "raw block html should be replaced: {out:?}");
    }

    #[test]
    fn mid_word_emphasis_preserves_font_weight_and_style() {
        let style = markdown::Style::from_palette(iced::Theme::Dark.palette());
        for (src, target, expected_weight, expected_style) in [
            ("Love**is**bold.", "is", iced::font::Weight::Bold, iced::font::Style::Normal),
            ("A*cat*meow.", "cat", iced::font::Weight::Normal, iced::font::Style::Italic),
            ("really***very***important", "very", iced::font::Weight::Bold, iced::font::Style::Italic),
        ] {
            let items: Vec<markdown::Item> = markdown::parse(src).collect();
            let found = items.iter().any(|item| match item {
                markdown::Item::Paragraph(t) => t.spans(style).iter().any(|s| {
                    s.text.as_ref() == target
                        && s.font.is_some_and(|f| {
                            f.weight == expected_weight && f.style == expected_style
                        })
                }),
                _ => false,
            });
            assert!(found, "expected styled mid-word span '{target}' in '{src}'");
        }
    }

    #[test]
    fn markdown_virtualization_bounds_large_document() {
        // Small/medium documents bypass virtualization for exact native scrolling.
        let small = parse_markdown_off_ui("# Title\n\nParagraph.\n");
        let (sf, sl, st, sb) = visible_item_range(&small.item_est_height, 0.5, 600.0);
        assert_eq!((sf, sl, st, sb), (0, small.items.len(), 0.0, 0.0));

        // Large documents virtualize cleanly at both top (0.0) and bottom (1.0).
        let mut big = String::new();
        for i in 0..500 {
            big.push_str(&format!("Paragraph number {i} with some sample content.\n\n"));
        }
        let doc = parse_markdown_off_ui(&big);
        assert_eq!(doc.items.len(), 500);
        let (first, last, top, bottom) = visible_item_range(&doc.item_est_height, 0.0, 600.0);
        assert_eq!(first, 0);
        assert!(last < 100, "expected virtualized slice, got 0..{last}");
        assert_eq!(top, 0.0);
        assert!(bottom > 0.0);

        let (bf, bl, bt, bb) = visible_item_range(&doc.item_est_height, 1.0, 600.0);
        assert!(bf > 400, "expected bottom slice near end, got {bf}..{bl}");
        assert_eq!(bl, 500);
        assert!(bt > 0.0);
        assert_eq!(bb, 0.0);
    }

    #[test]
    fn markdown_style_uses_prose_and_code_fonts() {
        let palette = AppPalette::default_dark();
        let toolbar = sought_config::FontSpec {
            family: Some("Toolbar Font".into()),
            size: 11,
        };
        let mono = sought_config::FontSpec {
            family: Some("Mono Font".into()),
            size: 12,
        };
        let code = sought_config::FontSpec {
            family: Some("Code Font".into()),
            size: 14,
        };
        let prose = sought_config::FontSpec {
            family: Some("Prose Font".into()),
            size: 17,
        };
        let (style, prose_font, code_font, text_size) = MarkdownDocView::markdown_style_for_fonts(
            palette,
            crate::PreviewFonts {
                toolbar: &toolbar,
                mono: &mono,
                code: &code,
                prose: &prose,
            },
        );
        assert_eq!(style.font, prose_font);
        assert_eq!(
            prose_font.family,
            iced::font::Family::Name("Prose Font")
        );
        assert_eq!(style.inline_code_font, code_font);
        assert_eq!(style.code_block_font, code_font);
        assert_eq!(code_font.family, iced::font::Family::Name("Code Font"));
        assert_eq!(text_size, 17.0);

        // Unset families fall back to Font::DEFAULT / Font::MONOSPACE.
        let default_spec = sought_config::FontSpec::with_size(13);
        let (def_style, def_prose, def_code, def_size) = MarkdownDocView::markdown_style_for_fonts(
            palette,
            crate::PreviewFonts {
                toolbar: &default_spec,
                mono: &default_spec,
                code: &default_spec,
                prose: &default_spec,
            },
        );
        assert_eq!(def_prose, Font::DEFAULT);
        assert_eq!(def_code, Font::MONOSPACE);
        assert_eq!(def_style.font, Font::DEFAULT);
        assert_eq!(def_style.inline_code_font, Font::MONOSPACE);
        assert_eq!(def_style.code_block_font, Font::MONOSPACE);
        assert_eq!(def_size, 13.0);
    }

    #[cfg(feature = "code")]
    #[test]
    fn markdown_highlights_fenced_code_blocks_including_nested() {
        let src = "\
# Demo

```rust
fn greet() {
    let msg = \"hi\";
}
```

- List item

  ```json
  {\"ok\": true}
  ```

```unknownlangxyz
plain text
```
";
        let doc = parse_markdown_off_ui(src);
        assert_eq!(
            doc.code_highlights.len(),
            2,
            "expected highlights for rust and json only, got keys {:?}",
            doc.code_highlights.keys().collect::<Vec<_>>()
        );
        // Rust block starts immediately after "# Demo" (block 0).
        let rust_hl = doc.code_highlights.get(&1).expect("rust highlight at block 1");
        assert_eq!(rust_hl.len(), 3);
        assert!(rust_hl[0]
            .iter()
            .any(|s| s.role == crate::viewers::code::SyntaxRole::Keyword));
        assert!(rust_hl[1]
            .iter()
            .any(|s| s.role == crate::viewers::code::SyntaxRole::String));
    }

    #[test]
    fn autolink_plain_run_detects_bare_urls_and_trims_punctuation() {
        let fg = Color::WHITE;
        let link_color = Color::from_rgb(0.2, 0.5, 1.0);
        let make = |s: &str| StyledRun {
            text: s.to_string(),
            font: Font::DEFAULT,
            size: 14.0,
            color: fg,
            link: None,
        };

        // Trailing punctuation is kept outside the link.
        let runs = autolink_plain_run(
            make("See https://example.com/docs., and http://localhost:8080/api!"),
            link_color,
        );
        let joined: String = runs.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(
            joined,
            "See https://example.com/docs., and http://localhost:8080/api!"
        );
        let links: Vec<&str> = runs.iter().filter_map(|r| r.link.as_deref()).collect();
        assert_eq!(
            links,
            vec!["https://example.com/docs", "http://localhost:8080/api"]
        );
        assert!(runs
            .iter()
            .filter(|r| r.link.is_some())
            .all(|r| r.color == link_color));

        // Balanced parentheses stay inside the URL; outer wrapper paren is stripped.
        let paren_runs = autolink_plain_run(
            make("(https://en.wikipedia.org/wiki/Rust_(programming_language))."),
            link_color,
        );
        let paren_links: Vec<&str> = paren_runs.iter().filter_map(|r| r.link.as_deref()).collect();
        assert_eq!(
            paren_links,
            vec!["https://en.wikipedia.org/wiki/Rust_(programming_language)"]
        );

        // Non-boundary prefix or empty host is ignored.
        let ignored = autolink_plain_run(make("foohttps://example.com and https://."), link_color);
        assert!(ignored.iter().all(|r| r.link.is_none()));
    }

    #[test]
    fn heading_slugs_and_anchor_navigation_work() {
        let src = "\
# Intro & Overview

Paragraph text.

## Café Menu

More text.

## Section

First body.

## Section

Second body.
";
        let doc = parse_markdown_off_ui(src);
        assert!(doc.heading_anchors.contains_key("intro--overview"));
        assert!(doc.heading_anchors.contains_key("café-menu"));
        assert!(doc.heading_anchors.contains_key("section"));
        assert!(doc.heading_anchors.contains_key("section-1"));
        let sec1_block = doc.heading_anchors["section-1"].block_idx;
        let cafe_block = doc.heading_anchors["café-menu"].block_idx;
        assert!(sec1_block > cafe_block);

        let mut inst = MarkdownInstance::default();
        let ctx = test_ctx();
        let _ = inst.update(
            &ctx,
            PreviewEvent::Opaque {
                generation: 1,
                payload: Arc::new(MarkdownParsedPayload(Mutex::new(Some(doc)))),
            },
        );

        // Clicking a duplicate-heading anchor moves cursor to that heading and clears selection.
        let _ = inst.handle_key(&ctx, &Key::Named(Named::End), Modifiers::SHIFT);
        assert!(inst.has_selection());
        let _ = inst.update(&ctx, PreviewEvent::OpenUrl("#section-1".to_string()));
        assert!(!inst.has_selection());
        assert_eq!(inst.doc_view.cursor.cursor.line, sec1_block);
        assert_eq!(inst.doc_view.cursor.cursor.col, 0);

        // Percent-encoded Unicode fragment resolves properly.
        let _ = inst.update(&ctx, PreviewEvent::OpenUrl("#caf%C3%A9-menu".to_string()));
        assert_eq!(inst.doc_view.cursor.cursor.line, cafe_block);

        // Unknown anchor is a safe no-op.
        let _ = inst.update(&ctx, PreviewEvent::OpenUrl("#nonexistent".to_string()));
        assert_eq!(inst.doc_view.cursor.cursor.line, cafe_block);
    }

    #[test]
    fn previewer_intercepts_fragment_links_and_forwards_external_urls() {
        let registry = Arc::new(crate::default_registry());
        let fs = sought_fs::MockFs::new(true);
        fs.add_file("/README.md", b"# Section\n\nBody\n".to_vec());
        let fs: Arc<dyn sought_fs::FileSystem> = Arc::new(fs);
        let entry = FileEntry {
            name: "README".into(),
            ext: "md".into(),
            path: std::path::PathBuf::from("/README.md"),
            kind: sought_fs::EntryKind::File,
            flags: sought_fs::EntryFlags::default(),
            size_bytes: Some(16),
            size_text: "16 B".into(),
            date_text: String::new(),
            attr_text: String::new(),
            modified: None,
            mime_type: Some("text/markdown".into()),
        };
        let (mut previewer, _) =
            crate::Previewer::open(registry, fs, entry, sought_config::PreviewConfig::default());

        // Fragment links stay inside the previewer (never emitted as PreviewAction::OpenUrl).
        let frag_action = previewer.update(crate::PreviewMessage::Event(
            PreviewEvent::OpenUrl("#section".to_string()),
        ));
        assert!(matches!(frag_action, crate::PreviewAction::Task(_)));

        // External links still bubble up to the host launcher.
        let ext_action = previewer.update(crate::PreviewMessage::Event(
            PreviewEvent::OpenUrl("https://example.com".to_string()),
        ));
        assert!(
            matches!(ext_action, crate::PreviewAction::OpenUrl(ref u) if u == "https://example.com")
        );
    }
}
