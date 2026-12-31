use crate::cursor::{
    primary_modifier, SelectableSpansWidget, StyledRun, TextCursorState, TextPos, Utf8ChunkDecoder,
};
use crate::registry::{
    PreviewContext, PreviewEvent, PreviewInstance, PreviewModule, SearchOutcome, SearchQuery,
};
use crate::stream::{read_chunk_sync, run_preview_worker, search_utf8_stream};
use crate::styles::{divider_style, to_color};
use crate::viewers::text::{
    chars_per_row, is_unsafe_display_char, text_scrollable_direction, wrap_toggle_button,
    wrapped_visible_range,
};
use iced::alignment::{Horizontal, Vertical};
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::widget::operation::{self, AbsoluteOffset};
use iced::widget::{column, container, row, scrollable, text, Id, Space};
use iced::{Element, Font, Length, Padding, Task};
use sought_fs::{format_size, FileEntry};
use sought_theme::{AppPalette, Rgb, SyntaxPalette};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use two_face::re_exports::syntect::parsing::{
    ParseState, Scope, ScopeStack, ScopeStackOp, SyntaxReference, SyntaxSet,
};

const LINE_HEIGHT: f32 = 18.0;
const OVERSCAN_LINES: usize = 20;
const MAX_DISPLAY_LINE_CHARS: usize = 2048;
/// Cap incremental syntax highlighting at 4 MiB so giant generated/log files never exhaust RAM;
/// users can switch to O(1)-RAM windowed Text mode with one click.
const CODE_MAX_HIGHLIGHT_BYTES: u64 = 4 * 1024 * 1024;
const MONO_CHAR_WIDTH_RATIO: f32 = 0.6;
const CONTENT_H_PADDING: f32 = 20.0;
/// Smaller initial chunk (32 KiB) so large code files render their first ~800 lines in
/// milliseconds instead of waiting for a full 256 KiB upfront `fancy-regex` lexing pass.
const INITIAL_CODE_CHUNK_BYTES: usize = 32 * 1024;
const STREAM_CODE_CHUNK_CAP_BYTES: usize = 128 * 1024;

static SYNTAX_SET: OnceLock<SyntaxSet> = OnceLock::new();

fn syntax_set() -> &'static SyntaxSet {
    SYNTAX_SET.get_or_init(two_face::syntax::extra_newlines)
}

/// Fast, zero-allocation static check used by `CodeModule::matches` on the UI thread so
/// browsing directories in `Ctrl+Q` Quick View NEVER triggers `two_face::syntax::extra_newlines()`
/// decompression on the main thread.
fn is_known_code_file(path: &Path, ext: &str, mime: Option<&str>) -> bool {
    if !ext.is_empty() {
        let lower = ext.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "rs" | "toml"
                | "ts"
                | "tsx"
                | "mts"
                | "cts"
                | "js"
                | "jsx"
                | "mjs"
                | "cjs"
                | "py"
                | "pyi"
                | "pyw"
                | "go"
                | "c"
                | "h"
                | "cc"
                | "cpp"
                | "cxx"
                | "hh"
                | "hpp"
                | "hxx"
                | "m"
                | "mm"
                | "java"
                | "kt"
                | "kts"
                | "cs"
                | "fs"
                | "fsx"
                | "rb"
                | "rake"
                | "gemspec"
                | "php"
                | "sh"
                | "bash"
                | "zsh"
                | "fish"
                | "ksh"
                | "ps1"
                | "psm1"
                | "bat"
                | "cmd"
                | "yaml"
                | "yml"
                | "json"
                | "jsonc"
                | "json5"
                | "xml"
                | "xsl"
                | "xslt"
                | "plist"
                | "html"
                | "htm"
                | "xhtml"
                | "css"
                | "scss"
                | "sass"
                | "less"
                | "sql"
                | "lua"
                | "zig"
                | "nim"
                | "swift"
                | "dart"
                | "ex"
                | "exs"
                | "erl"
                | "hrl"
                | "hs"
                | "lhs"
                | "ml"
                | "mli"
                | "scala"
                | "sbt"
                | "r"
                | "jl"
                | "pl"
                | "pm"
                | "md"
                | "markdown"
                | "mdown"
                | "mkd"
                | "rst"
                | "tex"
                | "sty"
                | "bib"
                | "diff"
                | "patch"
                | "ini"
                | "cfg"
                | "conf"
                | "properties"
                | "env"
                | "nix"
                | "tf"
                | "tfvars"
                | "hcl"
                | "proto"
                | "graphql"
                | "gql"
                | "vue"
                | "svelte"
                | "astro"
                | "cmake"
                | "gradle"
                | "groovy"
                | "vim"
                | "el"
                | "lisp"
                | "clj"
                | "cljs"
                | "cljc"
                | "edn"
                | "v"
                | "sv"
                | "vhd"
                | "vhdl"
                | "asm"
                | "s"
                | "dockerfile"
                | "makefile"
                | "mk"
                | "awk"
                | "sed"
                | "graphqls"
                | "ron"
                | "wgsl"
                | "glsl"
                | "vert"
                | "frag"
                | "hlsl"
                | "sol"
                | "prisma"
                | "lock"
        ) {
            return true;
        }
    }

    if let Some(name) = path.file_name().and_then(|n| n.to_str())
        && matches!(
            name,
            "Makefile"
                | "GNUmakefile"
                | "makefile"
                | "Dockerfile"
                | "Containerfile"
                | "CMakeLists.txt"
                | "Justfile"
                | "justfile"
                | "Rakefile"
                | "Gemfile"
                | "Podfile"
                | "Vagrantfile"
                | "BUILD"
                | "WORKSPACE"
                | ".bashrc"
                | ".zshrc"
                | ".profile"
                | ".gitignore"
                | ".gitattributes"
                | ".editorconfig"
                | "Cargo.lock"
                | "flake.lock"
        )
    {
        return true;
    }

    if let Some(raw) = mime {
        let clean = raw.split(';').next().unwrap_or(raw).trim().to_ascii_lowercase();
        if matches!(
            clean.as_str(),
            "text/x-rust"
                | "text/rust"
                | "text/x-python"
                | "application/x-python"
                | "application/json"
                | "text/json"
                | "application/toml"
                | "text/x-toml"
                | "application/x-yaml"
                | "text/yaml"
                | "text/x-yaml"
                | "text/javascript"
                | "application/javascript"
                | "text/typescript"
                | "application/typescript"
                | "text/x-shellscript"
                | "application/x-sh"
                | "text/x-c"
                | "text/x-csrc"
                | "text/x-c++"
                | "text/x-c++src"
                | "text/x-go"
                | "text/html"
                | "text/css"
                | "application/xml"
                | "text/xml"
                | "application/sql"
                | "text/x-sql"
                | "text/x-makefile"
                | "text/x-diff"
        ) {
            return true;
        }
    }

    false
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

/// Pre-parsed TextMate scope prefixes for zero-allocation `Scope::is_prefix_of` classification.
struct ScopeMatchers {
    comment: Scope,
    invalid: Scope,
    string: Scope,
    markup_inline_raw: Scope,
    markup_raw_inline: Scope,
    constant_numeric: Scope,
    constant: Scope,
    variable_language: Scope,
    keyword_operator: Scope,
    punctuation_accessor: Scope,
    keyword: Scope,
    storage_type: Scope,
    storage_modifier: Scope,
    entity_type: [Scope; 7],
    entity_fn: [Scope; 4],
    attr: [Scope; 4],
    markup_heading: [Scope; 2],
    markup_bold: Scope,
    markup_italic: Scope,
    markup_link: [Scope; 3],
    markup_quote: Scope,
    markup_list: [Scope; 5],
    markup_inserted: Scope,
    markup_deleted: Scope,
}

static SCOPE_MATCHERS: OnceLock<ScopeMatchers> = OnceLock::new();

fn scope_matchers() -> &'static ScopeMatchers {
    SCOPE_MATCHERS.get_or_init(|| {
        let s = |name: &str| Scope::new(name).expect("valid static scope");
        ScopeMatchers {
            comment: s("comment"),
            invalid: s("invalid"),
            string: s("string"),
            markup_inline_raw: s("markup.inline.raw"),
            markup_raw_inline: s("markup.raw.inline"),
            constant_numeric: s("constant.numeric"),
            constant: s("constant"),
            variable_language: s("variable.language"),
            keyword_operator: s("keyword.operator"),
            punctuation_accessor: s("punctuation.accessor"),
            keyword: s("keyword"),
            storage_type: s("storage.type"),
            storage_modifier: s("storage.modifier"),
            entity_type: [
                s("entity.name.type"),
                s("entity.name.struct"),
                s("entity.name.enum"),
                s("entity.name.trait"),
                s("entity.name.class"),
                s("support.type"),
                s("support.class"),
            ],
            entity_fn: [
                s("entity.name.function"),
                s("entity.name.method"),
                s("support.function"),
                s("meta.function-call"),
            ],
            attr: [
                s("meta.annotation"),
                s("entity.other.attribute-name"),
                s("meta.preprocessor"),
                s("entity.name.tag"),
            ],
            markup_heading: [s("markup.heading"), s("entity.name.section")],
            markup_bold: s("markup.bold"),
            markup_italic: s("markup.italic"),
            markup_link: [
                s("markup.underline.link"),
                s("meta.link"),
                s("string.other.link"),
            ],
            markup_quote: s("markup.quote"),
            markup_list: [
                s("markup.list"),
                s("punctuation.definition.list_item"),
                s("punctuation.definition.heading"),
                s("punctuation.definition.blockquote"),
                s("punctuation.definition.raw"),
            ],
            markup_inserted: s("markup.inserted"),
            markup_deleted: s("markup.deleted"),
        }
    })
}

/// A single styled text run within a highlighted line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightedSpan {
    pub text: String,
    pub role: SyntaxRole,
    pub bold: bool,
    pub italic: bool,
}

/// Map a TextMate scope stack to a semantic [`SyntaxRole`] plus font emphasis with zero heap
/// allocations per token (`Scope::is_prefix_of` operates directly on integer scope atoms).
fn classify_scope(stack: &ScopeStack) -> (SyntaxRole, bool, bool) {
    let m = scope_matchers();
    let mut role = SyntaxRole::Plain;
    let mut bold = false;
    let mut italic = false;

    for &sc in stack.as_slice() {
        if m.comment.is_prefix_of(sc) {
            role = SyntaxRole::Comment;
            italic = true;
        } else if m.invalid.is_prefix_of(sc) {
            role = SyntaxRole::Error;
            bold = true;
        } else if m.string.is_prefix_of(sc)
            || m.markup_inline_raw.is_prefix_of(sc)
            || m.markup_raw_inline.is_prefix_of(sc)
        {
            role = SyntaxRole::String;
        } else if m.constant_numeric.is_prefix_of(sc) {
            role = SyntaxRole::Number;
        } else if m.constant.is_prefix_of(sc) || m.variable_language.is_prefix_of(sc) {
            role = SyntaxRole::Constant;
        } else if m.keyword_operator.is_prefix_of(sc) || m.punctuation_accessor.is_prefix_of(sc) {
            role = SyntaxRole::Operator;
        } else if m.keyword.is_prefix_of(sc)
            || m.storage_type.is_prefix_of(sc)
            || m.storage_modifier.is_prefix_of(sc)
        {
            role = SyntaxRole::Keyword;
        } else if m.entity_type.iter().any(|p| p.is_prefix_of(sc)) {
            role = SyntaxRole::Type;
        } else if m.entity_fn.iter().any(|p| p.is_prefix_of(sc)) {
            role = SyntaxRole::Function;
        } else if m.attr.iter().any(|p| p.is_prefix_of(sc)) {
            role = SyntaxRole::Attribute;
        } else if m.markup_heading.iter().any(|p| p.is_prefix_of(sc)) {
            role = SyntaxRole::Keyword;
            bold = true;
        } else if m.markup_bold.is_prefix_of(sc) {
            role = SyntaxRole::Constant;
            bold = true;
        } else if m.markup_italic.is_prefix_of(sc) {
            role = SyntaxRole::Type;
            italic = true;
        } else if m.markup_link.iter().any(|p| p.is_prefix_of(sc)) {
            role = SyntaxRole::Function;
        } else if m.markup_quote.is_prefix_of(sc) {
            role = SyntaxRole::Comment;
            italic = true;
        } else if m.markup_list.iter().any(|p| p.is_prefix_of(sc)) {
            role = SyntaxRole::Operator;
        } else if m.markup_inserted.is_prefix_of(sc) {
            role = SyntaxRole::String;
        } else if m.markup_deleted.is_prefix_of(sc) {
            role = SyntaxRole::Error;
        }
    }

    (role, bold, italic)
}

/// Find a syntax definition for `path` / `ext` / `mime` (excluding Plain Text).
/// Call only on background worker threads (or tests) to avoid `SYNTAX_SET` init on the UI thread.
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
    utf8: Utf8ChunkDecoder,
    partial_raw: String,
    pending_cr: bool,
    scratch_line: String,
}

impl LexerState {
    fn new(syntax: &'static SyntaxReference) -> Self {
        Self {
            parse: ParseState::new(syntax),
            scopes: ScopeStack::new(),
            syntax_name: syntax.name.clone(),
            utf8: Utf8ChunkDecoder::default(),
            partial_raw: String::new(),
            pending_cr: false,
            scratch_line: String::with_capacity(256),
        }
    }

    /// Highlight one logical line (without trailing `\n`) and split long lines into safe chunks.
    fn highlight_line(&mut self, line: &str) -> Vec<(Vec<HighlightedSpan>, String, usize)> {
        self.scratch_line.clear();
        let mut char_count = 0usize;
        for c in line.chars() {
            match c {
                '\t' => {
                    self.scratch_line.push_str("    ");
                    char_count += 4;
                }
                c if is_unsafe_display_char(c) => {
                    self.scratch_line.push('·');
                    char_count += 1;
                }
                c => {
                    self.scratch_line.push(c);
                    char_count += 1;
                }
            }
        }

        if char_count > MAX_DISPLAY_LINE_CHARS {
            // Skip regex lexing for huge minified lines; wrap safely as plain text.
            let mut out = Vec::new();
            let mut cur = String::new();
            let mut count = 0usize;
            for ch in self.scratch_line.chars() {
                cur.push(ch);
                count += 1;
                if count >= MAX_DISPLAY_LINE_CHARS {
                    let text_chunk = std::mem::take(&mut cur);
                    let plain = text_chunk.clone();
                    out.push((
                        vec![HighlightedSpan {
                            text: text_chunk,
                            role: SyntaxRole::Plain,
                            bold: false,
                            italic: false,
                        }],
                        plain,
                        count,
                    ));
                    count = 0;
                }
            }
            if !cur.is_empty() {
                let plain = cur.clone();
                out.push((
                    vec![HighlightedSpan {
                        text: cur,
                        role: SyntaxRole::Plain,
                        bold: false,
                        italic: false,
                    }],
                    plain,
                    count,
                ));
            }
            return out;
        }

        let ss = syntax_set();
        let max_len = self.scratch_line.len();
        self.scratch_line.push('\n');
        let ops = self
            .parse
            .parse_line(&self.scratch_line, ss)
            .unwrap_or_default();
        self.scratch_line.pop();

        let sanitized = &self.scratch_line;
        let mut spans: Vec<HighlightedSpan> = Vec::new();
        let mut cursor = 0usize;

        for (byte_idx, op) in ops {
            let clamped = byte_idx.min(max_len);
            if clamped > cursor {
                let slice = &sanitized[cursor..clamped];
                push_span(&mut spans, slice, &self.scopes);
                cursor = clamped;
            }
            if matches!(
                op,
                ScopeStackOp::Push(_) | ScopeStackOp::Pop(_) | ScopeStackOp::Clear(_)
            ) {
                let _ = self.scopes.apply(&op);
            }
        }
        if cursor < max_len {
            push_span(&mut spans, &sanitized[cursor..max_len], &self.scopes);
        }

        vec![(spans, sanitized.clone(), char_count)]
    }

    fn push_bytes_cancellable(
        &mut self,
        chunk: &[u8],
        eof: bool,
        cancel: &AtomicBool,
    ) -> Result<Vec<(Vec<HighlightedSpan>, String, usize)>, ()> {
        let mut out = Vec::new();
        let mut decoded = String::with_capacity(chunk.len());
        self.utf8.decode(chunk, eof, &mut decoded);

        let mut lines_since_check = 0usize;
        for c in decoded.chars() {
            if self.pending_cr {
                self.pending_cr = false;
                if c == '\n' {
                    let line = std::mem::take(&mut self.partial_raw);
                    out.extend(self.highlight_line(&line));
                    lines_since_check += 1;
                    if lines_since_check >= 32 {
                        lines_since_check = 0;
                        if cancel.load(Ordering::Acquire) {
                            return Err(());
                        }
                    }
                    continue;
                }
                self.partial_raw.push('·');
            }

            match c {
                '\n' => {
                    let line = std::mem::take(&mut self.partial_raw);
                    out.extend(self.highlight_line(&line));
                    lines_since_check += 1;
                    if lines_since_check >= 32 {
                        lines_since_check = 0;
                        if cancel.load(Ordering::Acquire) {
                            return Err(());
                        }
                    }
                }
                '\r' => self.pending_cr = true,
                other => self.partial_raw.push(other),
            }
        }

        if eof && self.pending_cr {
            self.pending_cr = false;
            self.partial_raw.push('·');
        }
        if eof && !self.partial_raw.is_empty() {
            let line = std::mem::take(&mut self.partial_raw);
            out.extend(self.highlight_line(&line));
        }

        Ok(out)
    }

    #[cfg(test)]
    fn push_bytes(&mut self, chunk: &[u8], eof: bool) -> Vec<Vec<HighlightedSpan>> {
        let cancel = AtomicBool::new(false);
        self.push_bytes_cancellable(chunk, eof, &cancel)
            .unwrap_or_default()
            .into_iter()
            .map(|(spans, _, _)| spans)
            .collect()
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

enum CodeChunkPayload {
    Loaded {
        offset: u64,
        bytes_len: u64,
        total_size: Option<u64>,
        eof: bool,
        syntax_name: String,
        lines: Vec<Vec<HighlightedSpan>>,
        plain_lines: Vec<String>,
        char_lens: Vec<usize>,
        lexer: Option<LexerState>,
    },
    Failed {
        message: String,
        /// Return `LexerState` on read failure so retries never lose incremental parser state.
        lexer: Option<LexerState>,
    },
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
    let configured = (ctx.config.clamped_chunk_size_kb() as usize) * 1024;
    let chunk_bytes = if offset == 0 {
        configured.min(INITIAL_CODE_CHUNK_BYTES)
    } else {
        configured.min(STREAM_CODE_CHUNK_CAP_BYTES)
    };
    let generation = ctx.generation;
    let cancel = Arc::clone(&ctx.cancel);
    run_preview_worker(generation, move || {
        if cancel.load(Ordering::Acquire) {
            return PreviewEvent::Opaque {
                generation,
                payload: Arc::new(Mutex::new(Some(CodeChunkPayload::Failed {
                    message: "Cancelled".to_string(),
                    lexer: existing_lexer,
                }))),
            };
        }

        let (buf, total_size, eof, _seekable) =
            match read_chunk_sync(fs.as_ref(), &path, offset, chunk_bytes, &cancel) {
                Ok(res) => res,
                Err(message) => {
                    return PreviewEvent::Opaque {
                        generation,
                        payload: Arc::new(Mutex::new(Some(CodeChunkPayload::Failed {
                            message,
                            lexer: existing_lexer,
                        }))),
                    };
                }
            };
        let bytes_len = buf.len() as u64;

        if existing_lexer.is_none() {
            let syntax = detect_syntax(&path, &ext, mime.as_deref())
                .unwrap_or_else(|| syntax_set().find_syntax_plain_text());
            existing_lexer = Some(LexerState::new(syntax));
        }

        let (syntax_name, entries) = if let Some(lexer) = existing_lexer.as_mut() {
            match lexer.push_bytes_cancellable(&buf, eof, &cancel) {
                Ok(entries) => (lexer.syntax_name.clone(), entries),
                Err(()) => {
                    return PreviewEvent::Opaque {
                        generation,
                        payload: Arc::new(Mutex::new(Some(CodeChunkPayload::Failed {
                            message: "Cancelled".to_string(),
                            lexer: existing_lexer,
                        }))),
                    };
                }
            }
        } else {
            (String::new(), Vec::new())
        };

        let mut lines = Vec::with_capacity(entries.len());
        let mut plain_lines = Vec::with_capacity(entries.len());
        let mut char_lens = Vec::with_capacity(entries.len());
        for (spans, plain, clen) in entries {
            lines.push(spans);
            plain_lines.push(plain);
            char_lens.push(clen);
        }

        PreviewEvent::Opaque {
            generation,
            payload: Arc::new(Mutex::new(Some(CodeChunkPayload::Loaded {
                offset,
                bytes_len,
                total_size,
                eof,
                syntax_name,
                lines,
                plain_lines,
                char_lens,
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
        is_known_code_file(&entry.path, &entry.ext, mime)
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
        cancel: &AtomicBool,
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
    plain_lines: Vec<String>,
    line_char_lens: Vec<usize>,
    lexer: Option<LexerState>,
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
        self.line_char_lens.get(idx).copied().unwrap_or(0)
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
        let line_h = {
            let h = self.last_line_height.get();
            if h > 0.0 { h } else { LINE_HEIGHT }
        };
        let font_size = {
            let s = self.last_font_size.get();
            if s > 0.0 { s } else { 13.0 }
        };
        let top_pad = 6.0;
        let line_top = if self.word_wrap {
            let gutter_w = self.line_number_width();
            let cpr = chars_per_row(vp_w - CONTENT_H_PADDING - gutter_w - 6.0, font_size);
            let mut y = top_pad;
            for idx in 0..self.cursor.cursor.line {
                let len = self.line_char_len(idx);
                y += len.max(1).div_ceil(cpr.max(1)) as f32 * line_h;
            }
            y + (self.cursor.cursor.col / cpr.max(1)) as f32 * line_h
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
            let caret_x =
                10.0 + self.line_number_width() + 6.0 + self.cursor.cursor.col as f32 * char_w;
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

    fn highlight_capped(&self) -> bool {
        !self.eof && self.bytes_loaded >= CODE_MAX_HIGHLIGHT_BYTES
    }

    fn maybe_autofill_viewport(&mut self, ctx: &PreviewContext) -> Task<PreviewEvent> {
        if self.loading || self.eof || self.highlight_capped() {
            return Task::none();
        }
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };
        let line_h = {
            let h = self.last_line_height.get();
            if h > 0.0 { h } else { LINE_HEIGHT }
        };
        if (self.lines.len() as f32 * line_h) < vp_h * 1.5 {
            return self.start_chunk(ctx, self.bytes_loaded);
        }
        Task::none()
    }
}

impl PreviewInstance for CodeInstance {
    fn start(&mut self, ctx: &PreviewContext) -> Task<PreviewEvent> {
        self.scroll_id = ctx.scroll_id.clone();
        self.error = None;
        self.bytes_loaded = 0;
        self.eof = false;
        self.content_height = 0.0;
        self.lines.clear();
        self.plain_lines.clear();
        self.line_char_lens.clear();
        self.cursor.reset();
        self.lexer = None;
        self.syntax_name.clear();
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
                    .downcast_ref::<Mutex<Option<CodeChunkPayload>>>()
                    .and_then(|m| m.lock().ok().and_then(|mut g| g.take()));
                if let Some(res) = maybe {
                    match res {
                        CodeChunkPayload::Loaded {
                            offset,
                            bytes_len,
                            total_size,
                            eof,
                            syntax_name,
                            lines,
                            plain_lines,
                            char_lens,
                            lexer,
                        } => {
                            if offset == 0 {
                                self.lines.clear();
                                self.plain_lines.clear();
                                self.line_char_lens.clear();
                                self.cursor.reset();
                                self.bytes_loaded = 0;
                            }
                            self.bytes_loaded = offset + bytes_len;
                            self.total_size = total_size;
                            self.eof = eof;
                            self.syntax_name = syntax_name;
                            self.lines.extend(lines);
                            self.plain_lines.extend(plain_lines);
                            self.line_char_lens.extend(char_lens);
                            self.lexer = lexer;
                            return self.maybe_autofill_viewport(ctx);
                        }
                        CodeChunkPayload::Failed { message, lexer } => {
                            // Restore lexer state on transient error so retry stays accurate.
                            if lexer.is_some() {
                                self.lexer = lexer;
                            }
                            if message != "Cancelled" {
                                self.error = Some(message);
                            }
                        }
                    }
                }
                Task::none()
            }
            PreviewEvent::TextCursorPress { line, col, extend } => {
                let lens = &self.line_char_lens;
                self.cursor
                    .press(line, col, extend, lens.len(), |i| lens.get(i).copied().unwrap_or(0));
                Task::none()
            }
            PreviewEvent::TextCursorMultiClick { line, col, clicks } => {
                if let Some(line_text) = self.plain_lines.get(line) {
                    self.cursor.select_multi_click(
                        line,
                        col,
                        clicks,
                        self.plain_lines.len(),
                        line_text,
                    );
                }
                Task::none()
            }
            PreviewEvent::TextCursorDrag { line, col } => {
                let lens = &self.line_char_lens;
                self.cursor
                    .drag(line, col, lens.len(), |i| lens.get(i).copied().unwrap_or(0));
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
                if self.loading || self.eof || self.highlight_capped() {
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
                self.content_height = vp.content_bounds().height;
                let content_h = self.content_height;
                let near_bottom =
                    content_h > 0.0 && self.scroll_y + self.viewport_height >= content_h * 0.85;
                if near_bottom && !self.loading && !self.eof && !self.highlight_capped() {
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
        let line_h = {
            let h = self.last_line_height.get();
            if h > 0.0 { h } else { LINE_HEIGHT }
        };
        let estimated_h = total_lines as f32 * line_h + 12.0;
        let effective_h = self.content_height.max(estimated_h);
        let max_scroll = (effective_h - vp_h).max(0.0);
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
        let line_h = {
            let h = self.last_line_height.get();
            if h > 0.0 { h } else { LINE_HEIGHT }
        };
        let page_lines = ((vp_h / line_h).floor() as isize).saturating_sub(2).max(1);
        let count = self.lines.len();
        let lens = &self.line_char_lens;
        let len_at = |i: usize| lens.get(i).copied().unwrap_or(0);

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
                    let last = count.saturating_sub(1);
                    self.cursor.move_to(
                        TextPos {
                            line: last,
                            col: len_at(last),
                        },
                        false,
                        count,
                        len_at,
                    );
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::ArrowLeft) => {
                    let cur = self
                        .plain_lines
                        .get(self.cursor.cursor.line)
                        .map(|s| s.as_str())
                        .unwrap_or("");
                    self.cursor.step_word_left(false, count, cur, len_at);
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::ArrowRight) => {
                    let cur = self
                        .plain_lines
                        .get(self.cursor.cursor.line)
                        .map(|s| s.as_str())
                        .unwrap_or("");
                    self.cursor.step_word_right(false, count, cur, len_at);
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Character(c) if c.eq_ignore_ascii_case("a") && modifiers == primary => {
                    self.cursor.select_all(count, len_at);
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
                    self.cursor.move_to(TextPos::default(), true, count, len_at);
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::End) => {
                    self.cursor.preferred_col = None;
                    let last = count.saturating_sub(1);
                    self.cursor.move_to(
                        TextPos {
                            line: last,
                            col: len_at(last),
                        },
                        true,
                        count,
                        len_at,
                    );
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::ArrowLeft) => {
                    let cur = self
                        .plain_lines
                        .get(self.cursor.cursor.line)
                        .map(|s| s.as_str())
                        .unwrap_or("");
                    self.cursor.step_word_left(true, count, cur, len_at);
                    return (true, self.ensure_cursor_visible(ctx));
                }
                Key::Named(Named::ArrowRight) => {
                    let cur = self
                        .plain_lines
                        .get(self.cursor.cursor.line)
                        .map(|s| s.as_str())
                        .unwrap_or("");
                    self.cursor.step_word_right(true, count, cur, len_at);
                    return (true, self.ensure_cursor_visible(ctx));
                }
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

        let syntax_palette = SyntaxPalette::from_palette(palette);
        let total_lines = self.lines.len();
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

        let gutter_w = self.line_number_width();
        let code_min_w = (vp_w - CONTENT_H_PADDING - gutter_w - 6.0).max(1.0);
        let (first, last, top_space, bottom_space) = if self.word_wrap {
            let cpr = chars_per_row(code_min_w, font_size);
            wrapped_visible_range(total_lines, self.scroll_y, vp_h, line_h, cpr, |idx| {
                self.line_char_len(idx)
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
            .min_width(code_min_w)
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
        ]
        .align_y(Vertical::Center)
        .spacing(8);

        if self.highlight_capped() {
            bar_row = bar_row
                .push(
                    text("Syntax cap (4 MiB)")
                        .size(12)
                        .color(to_color(palette.muted_fg)),
                )
                .push(
                    iced::widget::button(text("View full file in Text").size(12))
                        .padding(Padding::from([2, 8]))
                        .style(crate::styles::control_button_style(palette))
                        .on_press(PreviewEvent::SwitchToText),
                );
        } else if self.loading && !self.eof {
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
    fn detect_syntax_and_fast_matcher_agree_on_common_files() {
        assert!(is_known_code_file(Path::new("/a/main.rs"), "rs", None));
        assert!(is_known_code_file(Path::new("/a/Makefile"), "", None));
        assert!(!is_known_code_file(Path::new("/a/notes.txt"), "txt", Some("text/plain")));
        assert!(!is_known_code_file(Path::new("/a/plainfile"), "", None));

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

        assert!(lines[0]
            .iter()
            .any(|s| s.role == SyntaxRole::Keyword && s.bold));
        assert!(lines[2].iter().any(|s| s.bold && s.text.contains("bold")));
        assert!(lines[2].iter().any(|s| s.italic && s.text.contains("italic")));
        assert!(lines[2]
            .iter()
            .any(|s| s.role == SyntaxRole::String && s.text.contains("code")));
        assert!(lines[2]
            .iter()
            .any(|s| s.role == SyntaxRole::Function && s.text.contains("https://example.com")));
        assert!(lines[3].iter().any(|s| s.role == SyntaxRole::Comment));
        assert!(lines[4].iter().any(|s| s.role == SyntaxRole::Operator));
    }
}
