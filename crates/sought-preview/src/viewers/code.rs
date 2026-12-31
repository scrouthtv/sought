use crate::cursor::{
    is_word_char, primary_modifier, SelectableSpansWidget, StyledRun, TextCursorState, TextPos,
};
use crate::registry::{
    PreviewContext, PreviewEvent, PreviewInstance, PreviewModule, SearchOutcome, SearchQuery,
};
use crate::stream::{read_chunk_sync, run_on_worker, search_utf8_stream};
use crate::styles::{control_button_style, divider_style, to_color};
use crate::viewers::text::{
    chars_per_row, is_unsafe_display_char, text_scrollable_direction, wrap_toggle_button,
    wrapped_visible_range,
};
use iced::alignment::{Horizontal, Vertical};
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::widget::operation::{self, AbsoluteOffset};
use iced::widget::{button, column, container, row, scrollable, text, Id, Space};
use iced::{Element, Font, Length, Padding, Task};
use sought_fs::{format_size, FileEntry};
use sought_theme::{AppPalette, Rgb, SyntaxPalette};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};
use two_face::re_exports::syntect::parsing::{
    ParseState, ScopeStack, ScopeStackOp, SyntaxReference, SyntaxSet,
};

const LINE_HEIGHT: f32 = 18.0;
const OVERSCAN_LINES: usize = 20;
const MAX_DISPLAY_LINE_CHARS: usize = 2048;
const MONO_CHAR_WIDTH_RATIO: f32 = 0.6;
const CONTENT_H_PADDING: f32 = 20.0;

static SYNTAX_SET: OnceLock<SyntaxSet> = OnceLock::new();

fn syntax_set() -> &'static SyntaxSet {
    SYNTAX_SET.get_or_init(two_face::syntax::extra_newlines)
}

/// Semantic syntax role stored per span so theme switches re-color instantaneously
/// without re-lexing the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyntaxRole {
    Plain,
    Comment,
    Keyword,
    String,
    Number,
    Constant,
    Type,
    Function,
    Operator,
    Attribute,
    Error,
}

impl SyntaxRole {
    fn color(self, p: SyntaxPalette) -> Rgb {
        match self {
            Self::Plain => p.plain,
            Self::Comment => p.comment,
            Self::Keyword => p.keyword,
            Self::String => p.string,
            Self::Number => p.number,
            Self::Constant => p.constant,
            Self::Type => p.type_name,
            Self::Function => p.function,
            Self::Operator => p.operator,
            Self::Attribute => p.attribute,
            Self::Error => p.error,
        }
    }
}

/// A single styled text run within a highlighted line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightedSpan {
    pub text: String,
    pub role: SyntaxRole,
    pub bold: bool,
    pub italic: bool,
}

/// Map a TextMate scope stack to a semantic [`SyntaxRole`] plus font emphasis.
fn classify_scope(stack: &ScopeStack) -> (SyntaxRole, bool, bool) {
    let mut role = SyntaxRole::Plain;
    let mut bold = false;
    let mut italic = false;

    for scope in stack.as_slice() {
        let s = scope.build_string();
        let s = s.as_str();
        if starts_with_scope(s, "comment") {
            role = SyntaxRole::Comment;
            italic = true;
        } else if starts_with_scope(s, "invalid") {
            role = SyntaxRole::Error;
            bold = true;
        } else if starts_with_scope(s, "string")
            || starts_with_scope(s, "markup.inline.raw")
            || starts_with_scope(s, "markup.raw.inline")
        {
            role = SyntaxRole::String;
        } else if starts_with_scope(s, "constant.numeric") {
            role = SyntaxRole::Number;
        } else if starts_with_scope(s, "constant")
            || starts_with_scope(s, "variable.language")
        {
            role = SyntaxRole::Constant;
        } else if starts_with_scope(s, "keyword.operator")
            || starts_with_scope(s, "punctuation.accessor")
        {
            role = SyntaxRole::Operator;
        } else if starts_with_scope(s, "keyword")
            || starts_with_scope(s, "storage.type")
            || starts_with_scope(s, "storage.modifier")
        {
            role = SyntaxRole::Keyword;
        } else if starts_with_scope(s, "entity.name.type")
            || starts_with_scope(s, "entity.name.struct")
            || starts_with_scope(s, "entity.name.enum")
            || starts_with_scope(s, "entity.name.trait")
            || starts_with_scope(s, "entity.name.class")
            || starts_with_scope(s, "support.type")
            || starts_with_scope(s, "support.class")
        {
            role = SyntaxRole::Type;
        } else if starts_with_scope(s, "entity.name.function")
            || starts_with_scope(s, "entity.name.method")
            || starts_with_scope(s, "support.function")
            || starts_with_scope(s, "meta.function-call")
        {
            role = SyntaxRole::Function;
        } else if starts_with_scope(s, "meta.annotation")
            || starts_with_scope(s, "entity.other.attribute-name")
            || starts_with_scope(s, "meta.preprocessor")
            || starts_with_scope(s, "entity.name.tag")
        {
            role = SyntaxRole::Attribute;
        } else if starts_with_scope(s, "markup.heading")
            || starts_with_scope(s, "entity.name.section")
        {
            role = SyntaxRole::Keyword;
            bold = true;
        } else if starts_with_scope(s, "markup.bold") {
            role = SyntaxRole::Constant;
            bold = true;
        } else if starts_with_scope(s, "markup.italic") {
            role = SyntaxRole::Type;
            italic = true;
        } else if starts_with_scope(s, "markup.underline.link")
            || starts_with_scope(s, "meta.link")
            || starts_with_scope(s, "string.other.link")
        {
            role = SyntaxRole::Function;
        } else if starts_with_scope(s, "markup.quote") {
            role = SyntaxRole::Comment;
            italic = true;
        } else if starts_with_scope(s, "markup.list")
            || starts_with_scope(s, "punctuation.definition.list_item")
            || starts_with_scope(s, "punctuation.definition.heading")
            || starts_with_scope(s, "punctuation.definition.blockquote")
            || starts_with_scope(s, "punctuation.definition.raw")
        {
            role = SyntaxRole::Operator;
        } else if starts_with_scope(s, "markup.inserted") {
            role = SyntaxRole::String;
        } else if starts_with_scope(s, "markup.deleted") {
            role = SyntaxRole::Error;
        }
    }

    (role, bold, italic)
}

fn starts_with_scope(scope: &str, prefix: &str) -> bool {
    scope == prefix
        || (scope.len() > prefix.len()
            && scope.starts_with(prefix)
            && scope.as_bytes()[prefix.len()] == b'.')
}

/// Find a syntax definition for `path` / `ext` / `mime` (excluding Plain Text).
pub fn detect_syntax(path: &Path, ext: &str, mime: Option<&str>) -> Option<&'static SyntaxReference> {
    let ss = syntax_set();
    let plain_name = ss.find_syntax_plain_text().name.as_str();

    let candidate = if !ext.is_empty() {
        ss.find_syntax_by_extension(ext)
            .or_else(|| ss.find_syntax_by_extension(&ext.to_ascii_lowercase()))
    } else {
        None
    };

    let candidate = candidate.or_else(|| {
        let file_name = path.file_name()?.to_str()?;
        ss.find_syntax_by_extension(file_name)
    });

    let candidate = candidate.or_else(|| {
        let raw = mime?.split(';').next()?.trim().to_ascii_lowercase();
        let ext_hint = match raw.as_str() {
            "text/x-rust" | "text/rust" => Some("rs"),
            "text/x-python" | "application/x-python" => Some("py"),
            "application/json" | "text/json" => Some("json"),
            "application/toml" | "text/x-toml" => Some("toml"),
            "application/x-yaml" | "text/yaml" | "text/x-yaml" => Some("yaml"),
            "text/javascript" | "application/javascript" => Some("js"),
            "text/typescript" | "application/typescript" => Some("ts"),
            "text/x-shellscript" | "application/x-sh" => Some("sh"),
            "text/x-c" | "text/x-csrc" => Some("c"),
            "text/x-c++" | "text/x-c++src" => Some("cpp"),
            "text/x-go" => Some("go"),
            "text/html" => Some("html"),
            "text/css" => Some("css"),
            "application/xml" | "text/xml" => Some("xml"),
            "application/sql" | "text/x-sql" => Some("sql"),
            _ => None,
        }?;
        ss.find_syntax_by_extension(ext_hint)
    });

    candidate.filter(|s| s.name != plain_name)
}

/// Incremental, chunk-safe highlighter state passed across background chunk reads.
struct LexerState {
    parse: ParseState,
    scopes: ScopeStack,
    syntax_name: String,
    partial_raw: String,
    pending_cr: bool,
}

impl LexerState {
    fn new(syntax: &'static SyntaxReference) -> Self {
        Self {
            parse: ParseState::new(syntax),
            scopes: ScopeStack::new(),
            syntax_name: syntax.name.clone(),
            partial_raw: String::new(),
            pending_cr: false,
        }
    }

    /// Highlight one logical line (without trailing `\n`) and split long lines into safe chunks.
    fn highlight_line(&mut self, line: &str) -> Vec<Vec<HighlightedSpan>> {
        let mut sanitized = String::with_capacity(line.len());
        let mut char_count = 0usize;
        for c in line.chars() {
            match c {
                '\t' => {
                    sanitized.push_str("    ");
                    char_count += 4;
                }
                c if is_unsafe_display_char(c) => {
                    sanitized.push('·');
                    char_count += 1;
                }
                c => {
                    sanitized.push(c);
                    char_count += 1;
                }
            }
        }

        if char_count > MAX_DISPLAY_LINE_CHARS {
            // Skip regex lexing for huge minified lines; wrap safely as plain text.
            let mut out = Vec::new();
            let mut cur = String::new();
            let mut count = 0usize;
            for ch in sanitized.chars() {
                cur.push(ch);
                count += 1;
                if count >= MAX_DISPLAY_LINE_CHARS {
                    out.push(vec![HighlightedSpan {
                        text: std::mem::take(&mut cur),
                        role: SyntaxRole::Plain,
                        bold: false,
                        italic: false,
                    }]);
                    count = 0;
                }
            }
            if !cur.is_empty() {
                out.push(vec![HighlightedSpan {
                    text: cur,
                    role: SyntaxRole::Plain,
                    bold: false,
                    italic: false,
                }]);
            }
            return out;
        }

        let ss = syntax_set();
        let line_with_nl = format!("{sanitized}\n");
        let ops = self.parse.parse_line(&line_with_nl, ss).unwrap_or_default();

        let mut spans: Vec<HighlightedSpan> = Vec::new();
        let mut cursor = 0usize;
        let max_len = sanitized.len();

        for (byte_idx, op) in ops {
            let clamped = byte_idx.min(max_len);
            if clamped > cursor {
                let slice = &sanitized[cursor..clamped];
                push_span(&mut spans, slice, &self.scopes);
                cursor = clamped;
            }
            if matches!(op, ScopeStackOp::Push(_) | ScopeStackOp::Pop(_) | ScopeStackOp::Clear(_)) {
                let _ = self.scopes.apply(&op);
            }
        }
        if cursor < max_len {
            push_span(&mut spans, &sanitized[cursor..max_len], &self.scopes);
        }

        vec![spans]
    }

    fn push_bytes(&mut self, chunk: &[u8], eof: bool) -> Vec<Vec<HighlightedSpan>> {
        let mut out = Vec::new();
        let text = String::from_utf8_lossy(chunk);
        for c in text.chars() {
            if self.pending_cr {
                self.pending_cr = false;
                if c == '\n' {
                    let line = std::mem::take(&mut self.partial_raw);
                    out.extend(self.highlight_line(&line));
                    continue;
                }
                self.partial_raw.push('·');
            }

            match c {
                '\n' => {
                    let line = std::mem::take(&mut self.partial_raw);
                    out.extend(self.highlight_line(&line));
                }
                '\r' => self.pending_cr = true,
                other => self.partial_raw.push(other),
            }
        }

        if eof && !self.partial_raw.is_empty() {
            let line = std::mem::take(&mut self.partial_raw);
            out.extend(self.highlight_line(&line));
        }

        out
    }
}

fn push_span(spans: &mut Vec<HighlightedSpan>, text: &str, scopes: &ScopeStack) {
    if text.is_empty() {
        return;
    }
    let (role, bold, italic) = classify_scope(scopes);
    if let Some(last) = spans.last_mut()
        && last.role == role
        && last.bold == bold
        && last.italic == italic
    {
        last.text.push_str(text);
        return;
    }
    spans.push(HighlightedSpan {
        text: text.to_string(),
        role,
        bold,
        italic,
    });
}

struct HighlightChunkResult {
    offset: u64,
    bytes_len: u64,
    total_size: Option<u64>,
    eof: bool,
    syntax_name: String,
    lines: Vec<Vec<HighlightedSpan>>,
    lexer: Option<LexerState>,
}

fn read_and_highlight_task(
    ctx: &PreviewContext,
    offset: u64,
    mut existing_lexer: Option<LexerState>,
) -> Task<PreviewEvent> {
    let fs = Arc::clone(&ctx.fs);
    let path = ctx.path.clone();
    let ext = ctx
        .path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_string();
    let mime = ctx.mime.clone();
    let chunk_bytes = (ctx.config.clamped_chunk_size_kb() as usize) * 1024;
    let generation = ctx.generation;
    let cancel = Arc::clone(&ctx.cancel);
    run_on_worker(move || {
        if cancel.load(Ordering::Acquire) {
            return PreviewEvent::LoadError {
                generation,
                message: "Cancelled".to_string(),
            };
        }

        let (buf, total_size, eof, _seekable) =
            match read_chunk_sync(fs.as_ref(), &path, offset, chunk_bytes, &cancel) {
                Ok(res) => res,
                Err(message) => {
                    return PreviewEvent::LoadError {
                        generation,
                        message,
                    };
                }
            };
        let bytes_len = buf.len() as u64;

        if existing_lexer.is_none() {
            let syntax = detect_syntax(&path, &ext, mime.as_deref())
                .unwrap_or_else(|| syntax_set().find_syntax_plain_text());
            existing_lexer = Some(LexerState::new(syntax));
        }

        let (syntax_name, lines) = if let Some(lexer) = existing_lexer.as_mut() {
            (lexer.syntax_name.clone(), lexer.push_bytes(&buf, eof))
        } else {
            (String::new(), Vec::new())
        };

        PreviewEvent::Opaque {
            generation,
            payload: Arc::new(std::sync::Mutex::new(Some(HighlightChunkResult {
                offset,
                bytes_len,
                total_size,
                eof,
                syntax_name,
                lines,
                lexer: existing_lexer,
            }))),
        }
    })
}

/// Built-in syntax-highlighted code viewer powered by `two-face` / `syntect` (`fancy-regex`),
/// with virtualized rendering, line numbers, and theme-adaptive [`SyntaxPalette`] colors.
pub struct CodeModule;

impl PreviewModule for CodeModule {
    fn label(&self) -> &'static str {
        "Code"
    }

    fn priority(&self) -> u8 {
        50
    }

    fn accepted_mimes(&self) -> &'static [&'static str] {
        &["*/*"]
    }

    fn matches(&self, mime: Option<&str>, entry: &FileEntry) -> bool {
        detect_syntax(&entry.path, &entry.ext, mime).is_some()
    }

    fn create(&self) -> Box<dyn PreviewInstance> {
        Box::new(CodeInstance::default())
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

#[derive(Default)]
struct CodeInstance {
    bytes_loaded: u64,
    total_size: Option<u64>,
    eof: bool,
    loading: bool,
    error: Option<String>,
    syntax_name: String,
    lines: Vec<Vec<HighlightedSpan>>,
    lexer: Option<LexerState>,
    scroll_x: f32,
    scroll_y: f32,
    viewport_width: f32,
    viewport_height: f32,
    content_width: f32,
    word_wrap: bool,
    scroll_id: String,
    plain_lines: Vec<String>,
    cursor: TextCursorState,
}

impl CodeInstance {
    fn start_chunk(&mut self, ctx: &PreviewContext, offset: u64) -> Task<PreviewEvent> {
        self.loading = true;
        let lexer = if offset == 0 {
            None
        } else {
            self.lexer.take()
        };
        read_and_highlight_task(ctx, offset, lexer)
    }

    fn line_number_width(&self) -> f32 {
        let digits = self.lines.len().max(1).ilog10() as usize + 1;
        let chars = digits.max(2);
        chars as f32 * 8.0 + 14.0
    }

    fn line_char_len(&self, idx: usize) -> usize {
        self.plain_lines
            .get(idx)
            .map(|s| s.chars().count())
            .unwrap_or(0)
    }

    fn push_highlighted_lines(&mut self, new_lines: Vec<Vec<HighlightedSpan>>) {
        for spans in new_lines {
            let plain: String = spans.iter().map(|s| s.text.as_str()).collect();
            self.plain_lines.push(plain);
            self.lines.push(spans);
        }
    }

    fn ensure_cursor_visible(&mut self, ctx: &PreviewContext) -> Task<PreviewEvent> {
        let count = self.lines.len();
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
        let top_pad = 6.0;
        let line_top = if self.word_wrap {
            let gutter_w = self.line_number_width();
            let cpr = chars_per_row(vp_w - CONTENT_H_PADDING - gutter_w - 6.0, 13.0);
            let mut y = top_pad;
            for idx in 0..self.cursor.cursor.line {
                let len = self.line_char_len(idx);
                y += len.max(1).div_ceil(cpr.max(1)) as f32 * LINE_HEIGHT;
            }
            y + (self.cursor.cursor.col / cpr.max(1)) as f32 * LINE_HEIGHT
        } else {
            top_pad + self.cursor.cursor.line as f32 * LINE_HEIGHT
        };
        let line_bottom = line_top + LINE_HEIGHT;
        let mut new_y = self.scroll_y;
        if line_top < new_y {
            new_y = (line_top - top_pad).max(0.0);
        } else if line_bottom > new_y + vp_h {
            new_y = (line_bottom - vp_h + top_pad).max(0.0);
        }

        let mut new_x = if self.word_wrap { 0.0 } else { self.scroll_x };
        if !self.word_wrap {
            let char_w = 13.0 * MONO_CHAR_WIDTH_RATIO;
            let caret_x = 10.0 + self.line_number_width() + 6.0 + self.cursor.cursor.col as f32 * char_w;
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
        if self.cursor.cursor.line + 40 >= count && !self.loading && !self.eof {
            return Task::batch([scroll_task, self.start_chunk(ctx, self.bytes_loaded)]);
        }
        scroll_task
    }

    fn move_cursor(&mut self, ctx: &PreviewContext, target: TextPos, extend: bool) -> Task<PreviewEvent> {
        let count = self.lines.len();
        let lens: Vec<usize> = self.plain_lines.iter().map(|s| s.chars().count()).collect();
        self.cursor.move_to(target, extend, count, |i| lens.get(i).copied().unwrap_or(0));
        self.ensure_cursor_visible(ctx)
    }

    fn step_left(&mut self, ctx: &PreviewContext, extend: bool) -> Task<PreviewEvent> {
        self.cursor.preferred_col = None;
        if !extend && let Some((start, _)) = self.cursor.selection_range() {
            self.cursor.clear_selection();
            self.cursor.cursor = start;
            return self.ensure_cursor_visible(ctx);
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
                col: self.line_char_len(prev),
            }
        } else {
            self.cursor.cursor
        };
        self.move_cursor(ctx, next, extend)
    }

    fn step_right(&mut self, ctx: &PreviewContext, extend: bool) -> Task<PreviewEvent> {
        self.cursor.preferred_col = None;
        if !extend && let Some((_, end)) = self.cursor.selection_range() {
            self.cursor.clear_selection();
            self.cursor.cursor = end;
            return self.ensure_cursor_visible(ctx);
        }
        let count = self.lines.len();
        if count == 0 {
            return Task::none();
        }
        let line_len = self.line_char_len(self.cursor.cursor.line);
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
        self.move_cursor(ctx, next, extend)
    }

    fn step_word_left(&mut self, ctx: &PreviewContext, extend: bool) -> Task<PreviewEvent> {
        self.cursor.preferred_col = None;
        if self.cursor.cursor.col == 0 {
            return self.step_left(ctx, extend);
        }
        let chars: Vec<char> = self.plain_lines[self.cursor.cursor.line].chars().collect();
        let mut col = self.cursor.cursor.col.min(chars.len());
        while col > 0 && !is_word_char(chars[col - 1]) {
            col -= 1;
        }
        while col > 0 && is_word_char(chars[col - 1]) {
            col -= 1;
        }
        self.move_cursor(
            ctx,
            TextPos {
                line: self.cursor.cursor.line,
                col,
            },
            extend,
        )
    }

    fn step_word_right(&mut self, ctx: &PreviewContext, extend: bool) -> Task<PreviewEvent> {
        self.cursor.preferred_col = None;
        let line_len = self.line_char_len(self.cursor.cursor.line);
        if self.cursor.cursor.col >= line_len {
            return self.step_right(ctx, extend);
        }
        let chars: Vec<char> = self.plain_lines[self.cursor.cursor.line].chars().collect();
        let mut col = self.cursor.cursor.col.min(chars.len());
        while col < chars.len() && is_word_char(chars[col]) {
            col += 1;
        }
        while col < chars.len() && !is_word_char(chars[col]) {
            col += 1;
        }
        self.move_cursor(
            ctx,
            TextPos {
                line: self.cursor.cursor.line,
                col,
            },
            extend,
        )
    }

    fn step_vertical(&mut self, ctx: &PreviewContext, delta: isize, extend: bool) -> Task<PreviewEvent> {
        let count = self.lines.len();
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
        let target_col = desired_col.min(self.line_char_len(target_line));
        self.move_cursor(
            ctx,
            TextPos {
                line: target_line,
                col: target_col,
            },
            extend,
        )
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
}

impl PreviewInstance for CodeInstance {
    fn start(&mut self, ctx: &PreviewContext) -> Task<PreviewEvent> {
        self.scroll_id = ctx.scroll_id.clone();
        self.error = None;
        self.bytes_loaded = 0;
        self.eof = false;
        self.lines.clear();
        self.plain_lines.clear();
        self.cursor.reset();
        self.lexer = None;
        self.syntax_name.clear();
        self.start_chunk(ctx, 0)
    }

    fn set_modifiers(&mut self, modifiers: Modifiers) {
        self.cursor.modifiers = modifiers;
    }

    fn update(&mut self, ctx: &PreviewContext, event: PreviewEvent) -> Task<PreviewEvent> {
        match event {
            PreviewEvent::Opaque {
                generation,
                payload,
            } if generation == ctx.generation => {
                self.loading = false;
                let maybe = payload
                    .downcast_ref::<std::sync::Mutex<Option<HighlightChunkResult>>>()
                    .and_then(|m| m.lock().ok().and_then(|mut g| g.take()));
                if let Some(res) = maybe {
                    if res.offset == 0 {
                        self.lines.clear();
                        self.plain_lines.clear();
                        self.cursor.reset();
                        self.bytes_loaded = 0;
                    }
                    self.bytes_loaded = res.offset + res.bytes_len;
                    self.total_size = res.total_size;
                    self.eof = res.eof;
                    self.syntax_name = res.syntax_name;
                    self.push_highlighted_lines(res.lines);
                    self.lexer = res.lexer;
                }
                Task::none()
            }
            PreviewEvent::TextCursorPress { line, col, extend } => {
                let count = self.lines.len();
                let lens: Vec<usize> = self.plain_lines.iter().map(|s| s.chars().count()).collect();
                self.cursor
                    .press(line, col, extend, count, |i| lens.get(i).copied().unwrap_or(0));
                Task::none()
            }
            PreviewEvent::TextCursorDrag { line, col } => {
                let count = self.lines.len();
                let lens: Vec<usize> = self.plain_lines.iter().map(|s| s.chars().count()).collect();
                self.cursor
                    .drag(line, col, count, |i| lens.get(i).copied().unwrap_or(0));
                Task::none()
            }
            PreviewEvent::CursorDragEnd => {
                self.cursor.drag_end();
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
            PreviewEvent::Scrolled(vp) => {
                self.scroll_x = vp.absolute_offset().x;
                self.scroll_y = vp.absolute_offset().y;
                self.viewport_width = vp.bounds().width;
                self.viewport_height = vp.bounds().height;
                self.content_width = vp.content_bounds().width;
                let content_h = vp.content_bounds().height;
                let near_bottom =
                    content_h > 0.0 && self.scroll_y + self.viewport_height >= content_h * 0.85;
                if near_bottom && !self.loading && !self.eof {
                    return self.start_chunk(ctx, self.bytes_loaded);
                }
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn scroll_by(&mut self, ctx: &PreviewContext, delta_y: f32) -> Task<PreviewEvent> {
        let total_lines = self.lines.len();
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };
        let max_scroll = (total_lines as f32 * LINE_HEIGHT + 12.0 - vp_h).max(0.0);
        let new_y = (self.scroll_y + delta_y).clamp(0.0, max_scroll);
        self.scroll_y = new_y;
        let x = if self.word_wrap { 0.0 } else { self.scroll_x };
        let scroll_task = operation::scroll_to(
            Id::from(self.scroll_id.clone()),
            AbsoluteOffset { x, y: new_y },
        );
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
        let page_lines = ((vp_h / LINE_HEIGHT).floor() as isize).saturating_sub(2).max(1);

        if modifiers.is_empty() {
            match key {
                Key::Named(Named::Escape) => {
                    if self.cursor.has_selection() {
                        self.cursor.clear_selection();
                        return (true, Task::none());
                    }
                    return (false, Task::none());
                }
                Key::Named(Named::ArrowLeft) => return (true, self.step_left(ctx, false)),
                Key::Named(Named::ArrowRight) => return (true, self.step_right(ctx, false)),
                Key::Named(Named::ArrowUp) => return (true, self.step_vertical(ctx, -1, false)),
                Key::Named(Named::ArrowDown) => return (true, self.step_vertical(ctx, 1, false)),
                Key::Named(Named::PageUp) => {
                    return (true, self.step_vertical(ctx, -page_lines, false));
                }
                Key::Named(Named::PageDown) => {
                    return (true, self.step_vertical(ctx, page_lines, false));
                }
                Key::Named(Named::Home) => {
                    self.cursor.preferred_col = None;
                    let target = TextPos {
                        line: self.cursor.cursor.line,
                        col: 0,
                    };
                    return (true, self.move_cursor(ctx, target, false));
                }
                Key::Named(Named::End) => {
                    self.cursor.preferred_col = None;
                    let target = TextPos {
                        line: self.cursor.cursor.line,
                        col: self.line_char_len(self.cursor.cursor.line),
                    };
                    return (true, self.move_cursor(ctx, target, false));
                }
                Key::Character(c) if c.eq_ignore_ascii_case("w") => {
                    return (true, self.toggle_word_wrap());
                }
                _ => return (false, Task::none()),
            }
        }

        if modifiers == Modifiers::SHIFT {
            match key {
                Key::Named(Named::ArrowLeft) => return (true, self.step_left(ctx, true)),
                Key::Named(Named::ArrowRight) => return (true, self.step_right(ctx, true)),
                Key::Named(Named::ArrowUp) => return (true, self.step_vertical(ctx, -1, true)),
                Key::Named(Named::ArrowDown) => return (true, self.step_vertical(ctx, 1, true)),
                Key::Named(Named::PageUp) => {
                    return (true, self.step_vertical(ctx, -page_lines, true));
                }
                Key::Named(Named::PageDown) => {
                    return (true, self.step_vertical(ctx, page_lines, true));
                }
                Key::Named(Named::Home) => {
                    self.cursor.preferred_col = None;
                    let target = TextPos {
                        line: self.cursor.cursor.line,
                        col: 0,
                    };
                    return (true, self.move_cursor(ctx, target, true));
                }
                Key::Named(Named::End) => {
                    self.cursor.preferred_col = None;
                    let target = TextPos {
                        line: self.cursor.cursor.line,
                        col: self.line_char_len(self.cursor.cursor.line),
                    };
                    return (true, self.move_cursor(ctx, target, true));
                }
                _ => return (false, Task::none()),
            }
        }

        if modifiers == primary || modifiers == Modifiers::CTRL {
            match key {
                Key::Named(Named::Home) => {
                    self.cursor.preferred_col = None;
                    return (true, self.move_cursor(ctx, TextPos::default(), false));
                }
                Key::Named(Named::End) => {
                    self.cursor.preferred_col = None;
                    let last = self.lines.len().saturating_sub(1);
                    let target = TextPos {
                        line: last,
                        col: self.line_char_len(last),
                    };
                    return (true, self.move_cursor(ctx, target, false));
                }
                Key::Named(Named::ArrowLeft) => return (true, self.step_word_left(ctx, false)),
                Key::Named(Named::ArrowRight) => return (true, self.step_word_right(ctx, false)),
                Key::Character(c) if c.eq_ignore_ascii_case("a") && modifiers == primary => {
                    let count = self.lines.len();
                    let lens: Vec<usize> = self.plain_lines.iter().map(|s| s.chars().count()).collect();
                    self.cursor
                        .select_all(count, |i| lens.get(i).copied().unwrap_or(0));
                    return (true, Task::none());
                }
                Key::Character(c) if c.eq_ignore_ascii_case("c") && modifiers == primary => {
                    if let Some(selected) = self
                        .cursor
                        .selected_text(self.plain_lines.len(), |i| self.plain_lines[i].as_str())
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
                    return (true, self.move_cursor(ctx, TextPos::default(), true));
                }
                Key::Named(Named::End) => {
                    self.cursor.preferred_col = None;
                    let last = self.lines.len().saturating_sub(1);
                    let target = TextPos {
                        line: last,
                        col: self.line_char_len(last),
                    };
                    return (true, self.move_cursor(ctx, target, true));
                }
                Key::Named(Named::ArrowLeft) => return (true, self.step_word_left(ctx, true)),
                Key::Named(Named::ArrowRight) => return (true, self.step_word_right(ctx, true)),
                _ => return (false, Task::none()),
            }
        }

        (false, Task::none())
    }

    fn view(&self, palette: AppPalette, font_spec: &sought_config::FontSpec) -> Element<'_, PreviewEvent> {
        let base_font = crate::resolve_font(font_spec, Font::MONOSPACE);
        let font_size = font_spec.clamped_size() as f32;
        let gutter_size = (font_size - 1.0).max(8.0);
        let line_h = crate::line_height_for_font_size(font_spec.clamped_size());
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

        let syntax_palette = SyntaxPalette::from_palette(palette);
        let total_lines = self.lines.len();
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };

        let gutter_w = self.line_number_width();
        let (first, last, top_space, bottom_space) = if self.word_wrap {
            let vp_w = if self.viewport_width > 0.0 {
                self.viewport_width
            } else {
                800.0
            };
            let code_w = vp_w - CONTENT_H_PADDING - gutter_w - 6.0;
            let cpr = chars_per_row(code_w, font_size);
            wrapped_visible_range(total_lines, self.scroll_y, vp_h, line_h, cpr, |idx| {
                self.lines[idx].iter().map(|s| s.text.chars().count()).sum()
            })
        } else {
            let first = ((self.scroll_y / line_h).floor() as usize).saturating_sub(OVERSCAN_LINES);
            let visible_count = ((vp_h / line_h).ceil() as usize) + OVERSCAN_LINES * 2;
            let last = (first + visible_count).min(total_lines);
            let top_space = first as f32 * line_h;
            let bottom_space = (total_lines.saturating_sub(last)) as f32 * line_h;
            (first, last, top_space, bottom_space)
        };

        let mut list = column![]
            .width(if self.word_wrap {
                Length::Fill
            } else {
                Length::Shrink
            })
            .padding(Padding::from([6, 10]));
        if top_space > 0.0 {
            list = list.push(Space::new().height(top_space));
        }

        let wrapping = if self.word_wrap {
            text::Wrapping::WordOrGlyph
        } else {
            text::Wrapping::None
        };

        for (idx, line_spans) in self.lines.iter().enumerate().take(last).skip(first) {
            let gutter = container(
                text(format!("{}", idx + 1))
                    .font(base_font)
                    .size(gutter_size)
                    .color(to_color(palette.muted_fg))
                    .wrapping(text::Wrapping::None),
            )
            .width(gutter_w)
            .align_x(Horizontal::Right)
            .padding(Padding::from([0, 8]));

            let runs: Vec<StyledRun> = line_spans
                .iter()
                .map(|s| {
                    let mut font = base_font;
                    if s.bold {
                        font.weight = iced::font::Weight::Bold;
                    }
                    if s.italic {
                        font.style = iced::font::Style::Italic;
                    }
                    StyledRun {
                        text: s.text.clone(),
                        font,
                        size: font_size,
                        color: to_color(s.role.color(syntax_palette)),
                        link: None,
                    }
                })
                .collect();
            let line_len = self.line_char_len(idx);
            let is_current = idx == self.cursor.cursor.line;
            let cursor_col = is_current.then_some(self.cursor.cursor.col);
            let sel_range = self.cursor.selection_char_range_for_line(idx, line_len);
            let code_el: Element<'_, PreviewEvent> = SelectableSpansWidget::new(
                idx,
                runs,
                base_font,
                font_size,
                line_h,
                wrapping,
                palette,
                cursor_col,
                sel_range,
                is_current,
                self.cursor.dragging,
                self.cursor.modifiers,
            )
            .into();

            let row_align = if self.word_wrap {
                Vertical::Top
            } else {
                Vertical::Center
            };
            let line_row = row![gutter, code_el].align_y(row_align).spacing(6);
            let line_el = if self.word_wrap {
                container(line_row)
                    .width(Length::Fill)
                    .align_y(Vertical::Top)
            } else {
                container(line_row)
                    .height(line_h)
                    .align_y(Vertical::Center)
            };
            list = list.push(line_el);
        }

        if bottom_space > 0.0 {
            list = list.push(Space::new().height(bottom_space));
        }

        let body = scrollable(list)
            .id(self.scroll_id.clone())
            .direction(text_scrollable_direction(self.word_wrap))
            .on_scroll(PreviewEvent::Scrolled)
            .width(Length::Fill)
            .height(Length::Fill);

        let mut bar_row = row![
            text(self.status_text())
                .size(12)
                .color(to_color(palette.muted_fg)),
            Space::new().width(Length::Fill),
            wrap_toggle_button(palette, self.word_wrap),
        ]
        .align_y(Vertical::Center)
        .spacing(8);

        if !self.eof {
            let load_btn = button(
                text(if self.loading {
                    "Loading..."
                } else {
                    "Load more"
                })
                .size(12),
            )
            .padding(Padding::from([2, 8]))
            .style(control_button_style(palette))
            .on_press_maybe((!self.loading).then_some(PreviewEvent::LoadMore));
            bar_row = bar_row.push(load_btn);
        }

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
        let base = match self.total_size {
            Some(total) if !self.eof => format!("Loaded {loaded} / {}", format_size(total)),
            Some(total) => format!("{} ({} lines)", format_size(total), self.lines.len()),
            None => format!("{loaded} ({} lines)", self.lines.len()),
        };
        let base = if self.syntax_name.is_empty() {
            base
        } else {
            format!("{base} · {}", self.syntax_name)
        };
        let pos = format!(
            "Ln {}, Col {}",
            self.cursor.cursor.line + 1,
            self.cursor.cursor.col + 1
        );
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
    fn detect_syntax_matches_common_code_extensions_and_rejects_txt() {
        assert!(detect_syntax(Path::new("/a/main.rs"), "rs", None).is_some());
        assert!(detect_syntax(Path::new("/a/config.toml"), "toml", None).is_some());
        assert!(detect_syntax(Path::new("/a/app.ts"), "ts", None).is_some());
        assert!(detect_syntax(Path::new("/a/main.go"), "go", None).is_some());
        assert!(detect_syntax(Path::new("/a/notes.txt"), "txt", Some("text/plain")).is_none());
    }

    #[test]
    fn lexer_highlights_rust_and_preserves_multiline_comments_across_chunks() {
        let syntax = detect_syntax(Path::new("/a/lib.rs"), "rs", None).unwrap();
        let mut lexer = LexerState::new(syntax);

        let chunk1 = lexer.push_bytes(b"/* start comment\n", false);
        assert_eq!(chunk1.len(), 1);
        assert!(chunk1[0].iter().any(|s| s.role == SyntaxRole::Comment));

        let chunk2 = lexer.push_bytes(b"still comment */\nfn main() { let x = 42; }\n", true);
        assert_eq!(chunk2.len(), 2);
        assert!(chunk2[0].iter().any(|s| s.role == SyntaxRole::Comment));
        assert!(chunk2[1].iter().any(|s| s.role == SyntaxRole::Keyword));
        assert!(chunk2[1].iter().any(|s| s.role == SyntaxRole::Number));
    }

    #[test]
    fn lexer_sanitizes_control_and_bidi_chars_and_wraps_long_lines() {
        let syntax = detect_syntax(Path::new("/a/lib.rs"), "rs", None).unwrap();
        let mut lexer = LexerState::new(syntax);

        let payload = "let s = \"a\x1Eb\rc\u{2029}d\";\t\n";
        let lines = lexer.push_bytes(payload.as_bytes(), true);
        assert_eq!(lines.len(), 1);
        let joined: String = lines[0].iter().map(|s| s.text.as_str()).collect();
        assert!(!joined.chars().any(is_unsafe_display_char));
        assert!(joined.ends_with("    "));

        let long_line = vec![b'a'; MAX_DISPLAY_LINE_CHARS + 10];
        let wrapped = lexer.push_bytes(&long_line, true);
        assert_eq!(wrapped.len(), 2);
        assert!(wrapped
            .iter()
            .all(|l| l.iter().all(|s| s.role == SyntaxRole::Plain)));
    }

    #[test]
    fn lexer_highlights_markdown_markup_scopes() {
        let syntax = detect_syntax(Path::new("/a/README.md"), "md", None).unwrap();
        let mut lexer = LexerState::new(syntax);

        let md = "# Title\n\nSome **bold** and *italic* and `code` and [link](https://example.com)\n> quote\n- item\n";
        let lines = lexer.push_bytes(md.as_bytes(), true);

        // Heading
        assert!(lines[0]
            .iter()
            .any(|s| s.role == SyntaxRole::Keyword && s.bold));
        // Bold, italic, inline code, link
        assert!(lines[2].iter().any(|s| s.bold && s.text.contains("bold")));
        assert!(lines[2].iter().any(|s| s.italic && s.text.contains("italic")));
        assert!(lines[2]
            .iter()
            .any(|s| s.role == SyntaxRole::String && s.text.contains("code")));
        assert!(lines[2]
            .iter()
            .any(|s| s.role == SyntaxRole::Function && s.text.contains("https://example.com")));
        // Quote
        assert!(lines[3].iter().any(|s| s.role == SyntaxRole::Comment));
        // List marker
        assert!(lines[4].iter().any(|s| s.role == SyntaxRole::Operator));
    }
}
