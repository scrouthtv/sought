use crate::cursor::{
    byte_idx_to_char_idx, compute_styled_overlays, primary_modifier, SelectableSpansWidget,
    StyledRun, TextCursorState, TextPos, Utf8ChunkDecoder,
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
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::text::{self as adv_text, Paragraph as _, Text as AdvText};
use iced::advanced::widget::{self, Widget};
use iced::advanced::{Clipboard, Shell};
use iced::alignment::{Horizontal, Vertical};
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::mouse;
use iced::widget::operation::{self, AbsoluteOffset};
use iced::widget::{column, container, row, scrollable, text, Id, Space};
use iced::{
    Background, Border, Element, Event, Font, Length, Padding, Point, Rectangle, Shadow, Size, Task,
};
use sought_config::{PreviewConfig, PreviewViewerState};
use sought_fs::{format_size, FileEntry};
use sought_theme::{AppPalette, Rgb, SyntaxPalette};
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use two_face::re_exports::syntect::parsing::{
    ParseState, Scope, ScopeStack, ScopeStackOp, SyntaxReference, SyntaxSet,
};

const LINE_HEIGHT: f32 = 18.0;
const CODE_PAD_X: f32 = 10.0;
const CODE_PAD_Y: f32 = 6.0;
const CODE_GUTTER_GAP: f32 = 6.0;
const CODE_PARAGRAPH_CACHE_CAP: usize = 192;
const MULTI_CLICK_WINDOW: Duration = Duration::from_millis(400);
const MULTI_CLICK_MAX_DIST_SQ: f32 = 36.0;
const MAX_DISPLAY_LINE_CHARS: usize = 2048;
/// Cap incremental syntax highlighting at 4 MiB so giant generated/log files never exhaust RAM;
/// users can switch to O(1)-RAM windowed Text mode with one click.
const CODE_MAX_HIGHLIGHT_BYTES: u64 = 4 * 1024 * 1024;
const MONO_CHAR_WIDTH_RATIO: f32 = 0.6;
const CONTENT_H_PADDING: f32 = 20.0;
/// Lines highlighted synchronously in the initial paint (~5 ms) while the rest of the file's
/// raw lines are already indexed for an exact, non-jumping scrollbar from frame 1.
const INITIAL_LEX_LINES: usize = 800;
/// Lines highlighted per background batch on `WorkerLane::SlowIo`.
const LEX_BATCH_LINES: usize = 1500;
/// Total RAM budget for the in-memory LRU syntax-highlighting cache.
const CODE_HIGHLIGHT_CACHE_TOTAL_BYTES: usize = 24 * 1024 * 1024;
/// Maximum single-file size admitted to the in-memory syntax-highlighting cache.
const CODE_HIGHLIGHT_CACHE_MAX_ENTRY_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct CodeCacheKey {
    path: std::path::PathBuf,
    size_bytes: u64,
    modified: Option<std::time::SystemTime>,
}

impl CodeCacheKey {
    fn from_ctx(ctx: &PreviewContext) -> Option<Self> {
        let size_bytes = ctx.size_bytes?;
        Some(Self {
            path: ctx.path.clone(),
            size_bytes,
            modified: ctx.modified,
        })
    }
}

#[derive(Clone)]
struct CachedCodeDoc {
    syntax_name: String,
    bytes_loaded: u64,
    total_size: Option<u64>,
    eof: bool,
    plain_lines: Arc<Vec<String>>,
    line_char_lens: Arc<Vec<usize>>,
    max_line_chars: usize,
    lines: Arc<Vec<Vec<HighlightedSpan>>>,
    approx_bytes: usize,
    last_used: u64,
}

fn estimate_code_doc_bytes(
    plain_lines: &[String],
    line_char_lens: &[usize],
    lines: &[Vec<HighlightedSpan>],
) -> usize {
    let text_bytes: usize = plain_lines
        .iter()
        .map(|s| std::mem::size_of::<String>() + s.capacity())
        .sum();
    let lens_bytes = std::mem::size_of_val(line_char_lens);
    let spans_bytes: usize = lines
        .iter()
        .map(|v| std::mem::size_of::<Vec<HighlightedSpan>>() + v.capacity() * std::mem::size_of::<HighlightedSpan>())
        .sum();
    text_bytes + lens_bytes + spans_bytes
}

#[derive(Default)]
struct CodeHighlightCache {
    entries: HashMap<CodeCacheKey, CachedCodeDoc>,
    total_bytes: usize,
    clock: u64,
}

impl CodeHighlightCache {
    fn get(&mut self, key: &CodeCacheKey) -> Option<CachedCodeDoc> {
        self.clock = self.clock.wrapping_add(1);
        let tick = self.clock;
        let entry = self.entries.get_mut(key)?;
        entry.last_used = tick;
        Some(entry.clone())
    }

    fn insert(&mut self, key: CodeCacheKey, mut doc: CachedCodeDoc) {
        if doc.approx_bytes > CODE_HIGHLIGHT_CACHE_MAX_ENTRY_BYTES {
            return;
        }
        if let Some(old) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(old.approx_bytes);
        }
        while self.total_bytes + doc.approx_bytes > CODE_HIGHLIGHT_CACHE_TOTAL_BYTES
            && let Some(evict_key) = self
                .entries
                .iter()
                .min_by_key(|(_, v)| v.last_used)
                .map(|(k, _)| k.clone())
        {
            if let Some(evicted) = self.entries.remove(&evict_key) {
                self.total_bytes = self.total_bytes.saturating_sub(evicted.approx_bytes);
            }
        }
        self.clock = self.clock.wrapping_add(1);
        doc.last_used = self.clock;
        self.total_bytes += doc.approx_bytes;
        self.entries.insert(key, doc);
    }
}

static CODE_HIGHLIGHT_CACHE: OnceLock<Mutex<CodeHighlightCache>> = OnceLock::new();

fn code_highlight_cache() -> &'static Mutex<CodeHighlightCache> {
    CODE_HIGHLIGHT_CACHE.get_or_init(|| Mutex::new(CodeHighlightCache::default()))
}

static SYNTAX_SET: OnceLock<SyntaxSet> = OnceLock::new();
static SYNTAX_WARMUP_STARTED: AtomicBool = AtomicBool::new(false);

fn syntax_set() -> &'static SyntaxSet {
    SYNTAX_SET.get_or_init(two_face::syntax::extra_newlines)
}

fn warm_syntax_set_async() {
    if SYNTAX_SET.get().is_none()
        && !SYNTAX_WARMUP_STARTED.swap(true, Ordering::AcqRel)
    {
        let _ = sought_fs::spawn_worker(sought_fs::WorkerLane::SlowIo, || {
            let _ = syntax_set();
        });
    }
}

/// Fast, zero-allocation check used by `CodeModule::matches` on the UI thread so
/// browsing directories in `Ctrl+Q` Quick View NEVER triggers `two_face::syntax::extra_newlines()`
/// decompression on the main thread. Once `SYNTAX_SET` finishes warming up on the background
/// worker lane, it is queried directly in O(1) for 100% coverage of all bundled syntaxes.
fn is_known_code_file(path: &Path, ext: &str, mime: Option<&str>) -> bool {
    if let Some(ss) = SYNTAX_SET.get() {
        return detect_syntax_in(ss, path, ext, mime).is_some();
    }
    warm_syntax_set_async();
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
                | "csh"
                | "tcsh"
                | "nu"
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
                | "adoc"
                | "asciidoc"
                | "org"
                | "typ"
                | "typst"
                | "tex"
                | "ltx"
                | "cls"
                | "dtx"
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
                | "cue"
                | "kdl"
                | "proto"
                | "graphql"
                | "gql"
                | "vue"
                | "svelte"
                | "astro"
                | "cmake"
                | "gradle"
                | "groovy"
                | "bzl"
                | "bazel"
                | "star"
                | "ninja"
                | "vim"
                | "el"
                | "lisp"
                | "clj"
                | "cljs"
                | "cljc"
                | "edn"
                | "rkt"
                | "scm"
                | "v"
                | "sv"
                | "vhd"
                | "vhdl"
                | "asm"
                | "s"
                | "dockerfile"
                | "makefile"
                | "mk"
                | "just"
                | "awk"
                | "sed"
                | "jq"
                | "tcl"
                | "graphqls"
                | "ron"
                | "wgsl"
                | "glsl"
                | "vert"
                | "frag"
                | "hlsl"
                | "sol"
                | "prisma"
                | "gleam"
                | "odin"
                | "elm"
                | "purs"
                | "d"
                | "cr"
                | "pas"
                | "f"
                | "f90"
                | "f95"
                | "for"
                | "ada"
                | "adb"
                | "ads"
                | "wat"
                | "wast"
                | "wit"
                | "csv"
                | "tsv"
                | "log"
                | "service"
                | "desktop"
                | "spec"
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
    pub(crate) fn color(self, p: SyntaxPalette) -> Rgb {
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
/// A compact syntax-highlighted span referencing a byte range within the sanitized display line
/// (`plain_lines[line_idx]`), eliminating per-token heap `String` allocations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HighlightedSpan {
    /// Start byte offset within the sanitized display line.
    pub start: u32,
    /// Exclusive end byte offset within the sanitized display line.
    pub end: u32,
    pub role: SyntaxRole,
    pub bold: bool,
    pub italic: bool,
}

impl HighlightedSpan {
    /// Safely slice this span's text out of `line`, returning `""` if out of bounds or not on
    /// valid UTF-8 char boundaries.
    #[inline]
    pub fn slice<'a>(&self, line: &'a str) -> &'a str {
        let s = (self.start as usize).min(line.len());
        let e = (self.end as usize).min(line.len());
        if s >= e {
            return "";
        }
        line.get(s..e).unwrap_or("")
    }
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
    detect_syntax_in(syntax_set(), path, ext, mime)
}

/// Resolve a syntax grammar from a Markdown code-fence info string (e.g. `"rust"`, `"rs"`,
/// `"python"`, `"js,ignore"`, `"shell"`), returning `None` for plain text or unknown tokens.
pub(crate) fn detect_syntax_by_token(info: &str) -> Option<&'static SyntaxReference> {
    let token = info
        .split(|c: char| c.is_whitespace() || c == ',')
        .next()?
        .trim();
    if token.is_empty() {
        return None;
    }
    let ss = syntax_set();
    let plain_name = ss.find_syntax_plain_text().name.as_str();
    let lower = token.to_ascii_lowercase();
    let alias = match lower.as_str() {
        "jsx" => Some("js"),
        "tsx" => Some("ts"),
        "shell" | "zsh" | "ksh" => Some("bash"),
        "yml" => Some("yaml"),
        "py3" => Some("python"),
        _ => None,
    };
    ss.find_syntax_by_token(token)
        .or_else(|| ss.find_syntax_by_token(&lower))
        .or_else(|| alias.and_then(|a| ss.find_syntax_by_token(a)))
        .filter(|s| s.name != plain_name)
}

/// Highlight a sequence of pre-split code block lines using the shared `two-face`/`syntect`
/// lexer, preserving multi-line state (comments, raw strings) across lines.
/// Returns semantic [`HighlightedSpan`]s so dark/light theme switches re-color instantaneously.
pub(crate) fn highlight_code_snippet(
    language: &str,
    lines: &[&str],
) -> Option<Vec<Vec<HighlightedSpan>>> {
    let syntax = detect_syntax_by_token(language)?;
    let mut lexer = LexerState::new(syntax);
    let mut out = Vec::with_capacity(lines.len());
    for line in lines {
        let char_count = line.chars().count();
        out.push(lexer.highlight_sanitized_line(line, char_count));
    }
    Some(out)
}

fn detect_syntax_in(
    ss: &'static SyntaxSet,
    path: &Path,
    ext: &str,
    mime: Option<&str>,
) -> Option<&'static SyntaxReference> {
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
    #[cfg(test)]
    utf8: Utf8ChunkDecoder,
    #[cfg(test)]
    partial_raw: String,
    #[cfg(test)]
    pending_cr: bool,
    scratch_line: String,
}

impl LexerState {
    fn new(syntax: &'static SyntaxReference) -> Self {
        Self {
            parse: ParseState::new(syntax),
            scopes: ScopeStack::new(),
            syntax_name: syntax.name.clone(),
            #[cfg(test)]
            utf8: Utf8ChunkDecoder::default(),
            #[cfg(test)]
            partial_raw: String::new(),
            #[cfg(test)]
            pending_cr: false,
            scratch_line: String::with_capacity(256),
        }
    }

    /// Highlight an already-sanitized single display line (≤ `MAX_DISPLAY_LINE_CHARS`).
    fn highlight_sanitized_line(&mut self, sanitized: &str, char_count: usize) -> Vec<HighlightedSpan> {
        if char_count >= MAX_DISPLAY_LINE_CHARS {
            let end = u32::try_from(sanitized.len()).unwrap_or(u32::MAX);
            return if end == 0 {
                Vec::new()
            } else {
                vec![HighlightedSpan {
                    start: 0,
                    end,
                    role: SyntaxRole::Plain,
                    bold: false,
                    italic: false,
                }]
            };
        }
        let ss = syntax_set();
        self.scratch_line.clear();
        self.scratch_line.push_str(sanitized);
        let max_len = self.scratch_line.len();
        self.scratch_line.push('\n');
        let ops = self
            .parse
            .parse_line(&self.scratch_line, ss)
            .unwrap_or_default();
        self.scratch_line.pop();

        let line_ref = &self.scratch_line;
        let mut spans: Vec<HighlightedSpan> = Vec::new();
        let mut cursor = 0usize;
        for (byte_idx, op) in ops {
            let mut clamped = byte_idx.min(max_len);
            while clamped > cursor && !line_ref.is_char_boundary(clamped) {
                clamped -= 1;
            }
            if clamped > cursor {
                push_span(&mut spans, cursor, clamped, &self.scopes);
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
            push_span(&mut spans, cursor, max_len, &self.scopes);
        }
        spans
    }

    #[cfg(test)]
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
                    let plain = std::mem::take(&mut cur);
                    let end = u32::try_from(plain.len()).unwrap_or(u32::MAX);
                    out.push((
                        vec![HighlightedSpan {
                            start: 0,
                            end,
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
                let end = u32::try_from(cur.len()).unwrap_or(u32::MAX);
                out.push((
                    vec![HighlightedSpan {
                        start: 0,
                        end,
                        role: SyntaxRole::Plain,
                        bold: false,
                        italic: false,
                    }],
                    cur,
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
            let mut clamped = byte_idx.min(max_len);
            while clamped > cursor && !sanitized.is_char_boundary(clamped) {
                clamped -= 1;
            }
            if clamped > cursor {
                push_span(&mut spans, cursor, clamped, &self.scopes);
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
            push_span(&mut spans, cursor, max_len, &self.scopes);
        }

        vec![(spans, sanitized.clone(), char_count)]
    }

    #[cfg(test)]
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

fn push_span(spans: &mut Vec<HighlightedSpan>, start: usize, end: usize, scopes: &ScopeStack) {
    if start >= end {
        return;
    }
    let Ok(start_u32) = u32::try_from(start) else {
        return;
    };
    let Ok(end_u32) = u32::try_from(end) else {
        return;
    };
    let (role, bold, italic) = classify_scope(scopes);
    if let Some(last) = spans.last_mut()
        && last.end == start_u32
        && last.role == role
        && last.bold == bold
        && last.italic == italic
    {
        last.end = end_u32;
        return;
    }
    spans.push(HighlightedSpan {
        start: start_u32,
        end: end_u32,
        role,
        bold,
        italic,
    });
}

/// Fast single-pass UTF-8 line splitter + sanitizer (runs in ~3 ms for 4 MiB) so the Code
/// viewer has the exact total line count and non-jumping scrollbar from frame 1, decoupled
/// from incremental background syntax lexing (inspired by VS Code's decoupled tokenization).
fn split_sanitized_lines(buf: &[u8], cancel: &AtomicBool) -> Result<(Vec<String>, Vec<usize>), ()> {
    let mut decoder = Utf8ChunkDecoder::default();
    let mut decoded = String::with_capacity(buf.len());
    decoder.decode(buf, true, &mut decoded);

    let mut plain_lines = Vec::new();
    let mut char_lens = Vec::new();
    let mut cur = String::new();
    let mut cur_chars = 0usize;
    let mut pending_cr = false;
    let mut lines_since_check = 0usize;

    let flush = |cur: &mut String,
                 cur_chars: &mut usize,
                 plain_lines: &mut Vec<String>,
                 char_lens: &mut Vec<usize>| {
        plain_lines.push(std::mem::take(cur));
        char_lens.push(*cur_chars);
        *cur_chars = 0;
    };

    for c in decoded.chars() {
        if pending_cr {
            pending_cr = false;
            if c == '\n' {
                flush(&mut cur, &mut cur_chars, &mut plain_lines, &mut char_lens);
                lines_since_check += 1;
                if lines_since_check >= 256 {
                    lines_since_check = 0;
                    if cancel.load(Ordering::Acquire) {
                        return Err(());
                    }
                }
                continue;
            }
            cur.push('·');
            cur_chars += 1;
            if cur_chars >= MAX_DISPLAY_LINE_CHARS {
                flush(&mut cur, &mut cur_chars, &mut plain_lines, &mut char_lens);
            }
        }
        match c {
            '\n' => {
                flush(&mut cur, &mut cur_chars, &mut plain_lines, &mut char_lens);
                lines_since_check += 1;
                if lines_since_check >= 256 {
                    lines_since_check = 0;
                    if cancel.load(Ordering::Acquire) {
                        return Err(());
                    }
                }
            }
            '\r' => pending_cr = true,
            '\t' => {
                cur.push_str("    ");
                cur_chars += 4;
                if cur_chars >= MAX_DISPLAY_LINE_CHARS {
                    flush(&mut cur, &mut cur_chars, &mut plain_lines, &mut char_lens);
                }
            }
            ch if is_unsafe_display_char(ch) => {
                cur.push('·');
                cur_chars += 1;
                if cur_chars >= MAX_DISPLAY_LINE_CHARS {
                    flush(&mut cur, &mut cur_chars, &mut plain_lines, &mut char_lens);
                }
            }
            other => {
                cur.push(other);
                cur_chars += 1;
                if cur_chars >= MAX_DISPLAY_LINE_CHARS {
                    flush(&mut cur, &mut cur_chars, &mut plain_lines, &mut char_lens);
                }
            }
        }
    }
    if pending_cr {
        cur.push('·');
        cur_chars += 1;
    }
    if !cur.is_empty() {
        flush(&mut cur, &mut cur_chars, &mut plain_lines, &mut char_lens);
    }
    Ok((plain_lines, char_lens))
}

enum CodeChunkPayload {
    Initial {
        bytes_len: u64,
        total_size: Option<u64>,
        eof: bool,
        syntax_name: String,
        lines: Vec<Vec<HighlightedSpan>>,
        plain_lines: Arc<Vec<String>>,
        char_lens: Arc<Vec<usize>>,
        lexer: Option<LexerState>,
    },
    LexBatch {
        start_line: usize,
        lines: Vec<Vec<HighlightedSpan>>,
        lexer: Option<LexerState>,
    },
    Failed {
        message: String,
    },
}

fn load_code_initial_task(ctx: &PreviewContext) -> Task<PreviewEvent> {
    let fs = Arc::clone(&ctx.fs);
    let path = ctx.path.clone();
    let ext = ctx
        .path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_string();
    let mime = ctx.mime.clone();
    let generation = ctx.generation;
    let cancel = Arc::clone(&ctx.cancel);
    run_preview_worker(generation, move || {
        if cancel.load(Ordering::Acquire) {
            return PreviewEvent::Opaque {
                generation,
                payload: Arc::new(Mutex::new(Some(CodeChunkPayload::Failed {
                    message: "Cancelled".to_string(),
                }))),
            };
        }

        let (buf, total_size, eof, _seekable) = match read_chunk_sync(
            fs.as_ref(),
            &path,
            0,
            CODE_MAX_HIGHLIGHT_BYTES as usize,
            &cancel,
        ) {
            Ok(res) => res,
            Err(message) => {
                return PreviewEvent::Opaque {
                    generation,
                    payload: Arc::new(Mutex::new(Some(CodeChunkPayload::Failed { message }))),
                };
            }
        };
        let bytes_len = buf.len() as u64;

        let Ok((plain_lines, char_lens)) = split_sanitized_lines(&buf, &cancel) else {
            return PreviewEvent::Opaque {
                generation,
                payload: Arc::new(Mutex::new(Some(CodeChunkPayload::Failed {
                    message: "Cancelled".to_string(),
                }))),
            };
        };

        let syntax = detect_syntax(&path, &ext, mime.as_deref())
            .unwrap_or_else(|| syntax_set().find_syntax_plain_text());
        let mut lexer = LexerState::new(syntax);
        let syntax_name = lexer.syntax_name.clone();

        let lex_end = plain_lines.len().min(INITIAL_LEX_LINES);
        let mut lines = Vec::with_capacity(lex_end);
        for i in 0..lex_end {
            if i.is_multiple_of(32) && cancel.load(Ordering::Acquire) {
                return PreviewEvent::Opaque {
                    generation,
                    payload: Arc::new(Mutex::new(Some(CodeChunkPayload::Failed {
                        message: "Cancelled".to_string(),
                    }))),
                };
            }
            lines.push(lexer.highlight_sanitized_line(&plain_lines[i], char_lens[i]));
        }

        let keep_lexer = (lex_end < plain_lines.len()).then_some(lexer);
        PreviewEvent::Opaque {
            generation,
            payload: Arc::new(Mutex::new(Some(CodeChunkPayload::Initial {
                bytes_len,
                total_size,
                eof,
                syntax_name,
                lines,
                plain_lines: Arc::new(plain_lines),
                char_lens: Arc::new(char_lens),
                lexer: keep_lexer,
            }))),
        }
    })
}

fn lex_next_batch_task(
    ctx: &PreviewContext,
    plain_lines: Arc<Vec<String>>,
    char_lens: Arc<Vec<usize>>,
    start_line: usize,
    mut lexer: LexerState,
) -> Task<PreviewEvent> {
    let generation = ctx.generation;
    let cancel = Arc::clone(&ctx.cancel);
    run_preview_worker(generation, move || {
        let end_line = (start_line + LEX_BATCH_LINES).min(plain_lines.len());
        let mut lines = Vec::with_capacity(end_line.saturating_sub(start_line));
        for i in start_line..end_line {
            if (i - start_line).is_multiple_of(32) && cancel.load(Ordering::Acquire) {
                return PreviewEvent::Opaque {
                    generation,
                    payload: Arc::new(Mutex::new(Some(CodeChunkPayload::Failed {
                        message: "Cancelled".to_string(),
                    }))),
                };
            }
            lines.push(lexer.highlight_sanitized_line(&plain_lines[i], char_lens[i]));
        }
        let keep_lexer = (end_line < plain_lines.len()).then_some(lexer);
        PreviewEvent::Opaque {
            generation,
            payload: Arc::new(Mutex::new(Some(CodeChunkPayload::LexBatch {
                start_line,
                lines,
                lexer: keep_lexer,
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
    lines: Arc<Vec<Vec<HighlightedSpan>>>,
    plain_lines: Arc<Vec<String>>,
    line_char_lens: Arc<Vec<usize>>,
    max_line_chars: usize,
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
    pending_restore: Option<PreviewViewerState>,
    cache_hit: bool,
}

impl CodeInstance {
    fn apply_saved_state(&mut self, generation: u64, state: PreviewViewerState) -> Task<PreviewEvent> {
        let count = self.plain_lines.len();
        let lens = &self.line_char_lens;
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
        self.scroll_x = if self.word_wrap {
            0.0
        } else {
            state.scroll_x_px.max(0) as f32
        };
        self.scroll_y = state.scroll_y_px.max(0) as f32;
        crate::stream::deferred_scroll_to(&self.scroll_id, generation, self.scroll_x, self.scroll_y)
    }

    fn store_in_cache(&self, ctx: &PreviewContext) {
        if self.cache_hit || self.lines.len() < self.plain_lines.len() {
            return;
        }
        let Some(key) = CodeCacheKey::from_ctx(ctx) else {
            return;
        };
        let approx_bytes =
            estimate_code_doc_bytes(&self.plain_lines, &self.line_char_lens, &self.lines);
        if approx_bytes > CODE_HIGHLIGHT_CACHE_MAX_ENTRY_BYTES {
            return;
        }
        let doc = CachedCodeDoc {
            syntax_name: self.syntax_name.clone(),
            bytes_loaded: self.bytes_loaded,
            total_size: self.total_size,
            eof: self.eof,
            plain_lines: Arc::clone(&self.plain_lines),
            line_char_lens: Arc::clone(&self.line_char_lens),
            max_line_chars: self.max_line_chars,
            lines: Arc::clone(&self.lines),
            approx_bytes,
            last_used: 0,
        };
        if let Ok(mut cache) = code_highlight_cache().lock() {
            cache.insert(key, doc);
        }
    }

    fn schedule_next_lex_batch(&mut self, ctx: &PreviewContext) -> Task<PreviewEvent> {
        let start = self.lines.len();
        if start >= self.plain_lines.len() {
            self.lexer = None;
            self.store_in_cache(ctx);
            return Task::none();
        }
        let Some(lexer) = self.lexer.take() else {
            return Task::none();
        };
        self.loading = true;
        lex_next_batch_task(
            ctx,
            Arc::clone(&self.plain_lines),
            Arc::clone(&self.line_char_lens),
            start,
            lexer,
        )
    }

    fn line_number_width(&self) -> f32 {
        let digits = self.plain_lines.len().max(1).ilog10() as usize + 1;
        let chars = digits.max(2);
        chars as f32 * 8.0 + 14.0
    }

    fn line_char_len(&self, idx: usize) -> usize {
        self.line_char_lens.get(idx).copied().unwrap_or(0)
    }

    fn ensure_cursor_visible(&mut self, _ctx: &PreviewContext) -> Task<PreviewEvent> {
        let count = self.plain_lines.len();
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
        operation::scroll_to(
            Id::from(self.scroll_id.clone()),
            AbsoluteOffset { x: new_x, y: new_y },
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

    fn highlight_capped(&self) -> bool {
        !self.eof && self.bytes_loaded >= CODE_MAX_HIGHLIGHT_BYTES
    }
}

impl PreviewInstance for CodeInstance {
    fn start(&mut self, ctx: &PreviewContext) -> Task<PreviewEvent> {
        self.scroll_id = ctx.scroll_id.clone();
        self.word_wrap = ctx.config.code_word_wrap;
        self.error = None;
        self.content_height = 0.0;
        self.cursor.reset();
        self.lexer = None;
        self.pending_restore = None;
        self.cache_hit = false;

        if let Some(key) = CodeCacheKey::from_ctx(ctx)
            && let Ok(mut cache) = code_highlight_cache().lock()
            && let Some(cached) = cache.get(&key)
        {
            self.bytes_loaded = cached.bytes_loaded;
            self.total_size = cached.total_size;
            self.eof = cached.eof;
            self.loading = false;
            self.syntax_name = cached.syntax_name;
            self.plain_lines = cached.plain_lines;
            self.line_char_lens = cached.line_char_lens;
            self.max_line_chars = cached.max_line_chars;
            self.lines = cached.lines;
            self.cache_hit = true;
            return Task::none();
        }

        self.bytes_loaded = 0;
        self.eof = false;
        self.loading = true;
        self.lines = Arc::new(Vec::new());
        self.plain_lines = Arc::new(Vec::new());
        self.line_char_lens = Arc::new(Vec::new());
        self.max_line_chars = 0;
        self.syntax_name.clear();
        load_code_initial_task(ctx)
    }

    fn save_state(&self) -> Option<PreviewViewerState> {
        if self.plain_lines.is_empty() && !self.cache_hit {
            return None;
        }
        let (anchor_line, anchor_col) = self
            .cursor
            .anchor
            .map(|a| (Some(a.line), Some(a.col)))
            .unwrap_or((None, None));
        Some(PreviewViewerState {
            scroll_x_px: self.scroll_x.round() as i32,
            scroll_y_px: self.scroll_y.round() as i32,
            cursor_line: Some(self.cursor.cursor.line),
            cursor_col: Some(self.cursor.cursor.col),
            anchor_line,
            anchor_col,
            ..Default::default()
        })
    }

    fn restore_state(
        &mut self,
        ctx: &PreviewContext,
        state: PreviewViewerState,
    ) -> Task<PreviewEvent> {
        if !self.plain_lines.is_empty() {
            self.apply_saved_state(ctx.generation, state)
        } else {
            self.pending_restore = Some(state);
            Task::none()
        }
    }

    fn apply_config(&mut self, config: &PreviewConfig) {
        self.word_wrap = config.code_word_wrap;
    }

    fn export_config(&self, config: &mut PreviewConfig) -> bool {
        if config.code_word_wrap != self.word_wrap {
            config.code_word_wrap = self.word_wrap;
            true
        } else {
            false
        }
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
                        CodeChunkPayload::Initial {
                            bytes_len,
                            total_size,
                            eof,
                            syntax_name,
                            lines,
                            plain_lines,
                            char_lens,
                            lexer,
                        } => {
                            self.bytes_loaded = bytes_len;
                            self.total_size = total_size;
                            self.eof = eof;
                            self.syntax_name = syntax_name;
                            self.max_line_chars = char_lens.iter().copied().max().unwrap_or(0);
                            self.lines = Arc::new(lines);
                            self.plain_lines = plain_lines;
                            self.line_char_lens = char_lens;
                            self.cursor.reset();
                            self.lexer = lexer;
                            let restore_task = self
                                .pending_restore
                                .take()
                                .map(|st| self.apply_saved_state(generation, st))
                                .unwrap_or_else(Task::none);
                            let lex_task = self.schedule_next_lex_batch(ctx);
                            return Task::batch([restore_task, lex_task]);
                        }
                        CodeChunkPayload::LexBatch {
                            start_line,
                            lines,
                            lexer,
                        } => {
                            if start_line == self.lines.len() {
                                Arc::make_mut(&mut self.lines).extend(lines);
                            }
                            self.lexer = lexer;
                            return self.schedule_next_lex_batch(ctx);
                        }
                        CodeChunkPayload::Failed { message } => {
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
            PreviewEvent::LoadMore => Task::none(),
            PreviewEvent::ToggleWordWrap => self.toggle_word_wrap(),
            PreviewEvent::Scrolled(vp) => {
                self.scroll_x = vp.absolute_offset().x;
                self.scroll_y = vp.absolute_offset().y;
                self.viewport_width = vp.bounds().width;
                self.viewport_height = vp.bounds().height;
                self.content_width = vp.content_bounds().width;
                self.content_height = vp.content_bounds().height;
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn scroll_by(&mut self, _ctx: &PreviewContext, delta_y: f32) -> Task<PreviewEvent> {
        let total_lines = self.plain_lines.len();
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
        operation::scroll_to(
            Id::from(self.scroll_id.clone()),
            AbsoluteOffset { x, y: new_y },
        )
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
        let count = self.plain_lines.len();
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

    fn view(&self, palette: AppPalette, fonts: crate::PreviewFonts<'_>) -> Element<'_, PreviewEvent> {
        let font_spec = fonts.code;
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
        let total_lines = self.plain_lines.len();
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
        let code_min_w = (vp_w - CONTENT_H_PADDING - gutter_w - CODE_GUTTER_GAP).max(1.0);
        let content_el: Element<'_, PreviewEvent> = if !self.word_wrap {
            VirtualCodeViewport {
                inst: self,
                base_font,
                font_size,
                gutter_size,
                gutter_w,
                line_height: line_h,
                code_min_w,
                palette,
                syntax_palette,
            }
            .into()
        } else {
            let cpr = chars_per_row(code_min_w, font_size);
            let (first, last, top_space, bottom_space) =
                wrapped_visible_range(total_lines, self.scroll_y, vp_h, line_h, cpr, |idx| {
                    self.line_char_len(idx)
                });

            let mut list = column![].width(Length::Fill).padding(Padding::from([6, 10]));
            if top_space > 0.0 {
                list = list.push(Space::new().height(top_space));
            }

            for idx in first..last {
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

                let plain = &self.plain_lines[idx];
                let runs: Vec<StyledRun> = if let Some(line_spans) = self.lines.get(idx) {
                    line_spans
                        .iter()
                        .filter_map(|s| {
                            let text = s.slice(plain);
                            if text.is_empty() {
                                return None;
                            }
                            let mut font = base_font;
                            if s.bold {
                                font.weight = iced::font::Weight::Bold;
                            }
                            if s.italic {
                                font.style = iced::font::Style::Italic;
                            }
                            Some(StyledRun {
                                text: text.to_string(),
                                font,
                                size: font_size,
                                color: to_color(s.role.color(syntax_palette)),
                                link: None,
                            })
                        })
                        .collect()
                } else {
                    vec![StyledRun {
                        text: plain.clone(),
                        font: base_font,
                        size: font_size,
                        color: to_color(palette.view_fg),
                        link: None,
                    }]
                };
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
                    text::Wrapping::WordOrGlyph,
                    palette,
                    cursor_col,
                    sel_range,
                    is_current,
                    self.cursor.dragging,
                    self.cursor.modifiers,
                )
                .min_width(code_min_w)
                .into();

                let line_row = row![gutter, code_el].align_y(Vertical::Top).spacing(6);
                let line_el = container(line_row)
                    .width(Length::Fill)
                    .align_y(Vertical::Top);
                list = list.push(line_el);
            }

            if bottom_space > 0.0 {
                list = list.push(Space::new().height(bottom_space));
            }
            list.into()
        };

        let body = scrollable(content_el)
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
        } else if self.loading && self.lines.len() < self.plain_lines.len() {
            bar_row = bar_row.push(
                text("Highlighting…")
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
            Some(total) => format!("{} ({} lines)", format_size(total), self.plain_lines.len()),
            None => format!("{loaded} ({} lines)", self.plain_lines.len()),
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

fn hash_code_line(plain: &str, palette: AppPalette) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    plain.hash(&mut h);
    (palette.view_fg.r, palette.view_fg.g, palette.view_fg.b).hash(&mut h);
    (palette.view_bg.r, palette.view_bg.g, palette.view_bg.b).hash(&mut h);
    (palette.accent.r, palette.accent.g, palette.accent.b).hash(&mut h);
    h.finish()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct CodeLineCacheKey {
    line_idx: usize,
    content_hash: u64,
    highlighted: bool,
    font_size_bits: u32,
    line_height_bits: u32,
    font: Font,
}

type CodeLineOverlayKey = (Option<(usize, usize)>, Option<usize>);

struct CachedCodeLine {
    code_paragraph: <iced::Renderer as adv_text::Renderer>::Paragraph,
    gutter_paragraph: adv_text::paragraph::Plain<<iced::Renderer as adv_text::Renderer>::Paragraph>,
    styled_runs: Vec<StyledRun>,
    min_code_width: f32,
    gutter_width: f32,
    gutter_height: f32,
    last_used: u64,
    overlay_key: Option<CodeLineOverlayKey>,
    sel_rects: Vec<Rectangle>,
    caret_offset: Option<Point>,
}

#[derive(Default)]
struct CodeLineCache {
    entries: HashMap<CodeLineCacheKey, CachedCodeLine>,
    clock: u64,
    max_seen_code_width: f32,
    measured_font: Option<(Font, u32)>,
}

impl CodeLineCache {
    #[allow(clippy::too_many_arguments)]
    fn get_or_shape_mut(
        &mut self,
        line_idx: usize,
        spans: Option<&[HighlightedSpan]>,
        plain: &str,
        base_font: Font,
        font_size: f32,
        gutter_size: f32,
        line_height: f32,
        palette: AppPalette,
        syntax_palette: SyntaxPalette,
    ) -> &mut CachedCodeLine {
        let font_key = (base_font, font_size.to_bits());
        if self.measured_font != Some(font_key) {
            self.measured_font = Some(font_key);
            self.max_seen_code_width = 0.0;
        }
        let key = CodeLineCacheKey {
            line_idx,
            content_hash: hash_code_line(plain, palette),
            highlighted: spans.is_some(),
            font_size_bits: font_size.to_bits(),
            line_height_bits: line_height.to_bits(),
            font: base_font,
        };
        self.clock = self.clock.wrapping_add(1);
        let tick = self.clock;
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_used = tick;
            return self.entries.get_mut(&key).expect("just verified key");
        }

        let styled_runs: Vec<StyledRun> = match spans {
            Some(line_spans) if !line_spans.is_empty() => line_spans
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
                        text: s.slice(plain).to_string(),
                        font,
                        size: font_size,
                        color: to_color(s.role.color(syntax_palette)),
                        link: None,
                    }
                })
                .collect(),
            None if !plain.is_empty() => vec![StyledRun {
                text: plain.to_string(),
                font: base_font,
                size: font_size,
                color: to_color(palette.view_fg),
                link: None,
            }],
            _ => Vec::new(),
        };
        let adv_spans: Vec<adv_text::Span<'_, (), Font>> = if styled_runs.is_empty() {
            vec![adv_text::Span::new(" ")
                .font(base_font)
                .size(font_size)
                .color(to_color(palette.view_fg))]
        } else {
            styled_runs
                .iter()
                .map(|r| {
                    adv_text::Span::new(r.text.as_str())
                        .font(r.font)
                        .size(r.size)
                        .color(r.color)
                })
                .collect()
        };
        let shaping = if plain.is_ascii() {
            adv_text::Shaping::Basic
        } else {
            adv_text::Shaping::Auto
        };
        let code_paragraph =
            <iced::Renderer as adv_text::Renderer>::Paragraph::with_spans::<()>(AdvText {
                content: &adv_spans,
                bounds: Size::new(f32::INFINITY, line_height),
                size: font_size.into(),
                line_height: adv_text::LineHeight::Absolute(line_height.into()),
                font: base_font,
                align_x: adv_text::Alignment::Default,
                align_y: Vertical::Top,
                shaping,
                wrapping: text::Wrapping::None,
            });
        let min_code_width = code_paragraph.min_bounds().width;
        if min_code_width > self.max_seen_code_width {
            self.max_seen_code_width = min_code_width;
        }

        let gutter_str = format!("{}", line_idx + 1);
        let mut gutter_paragraph = adv_text::paragraph::Plain::default();
        gutter_paragraph.update(AdvText {
            content: gutter_str.as_str(),
            bounds: Size::new(f32::INFINITY, line_height),
            size: gutter_size.into(),
            line_height: adv_text::LineHeight::Relative(1.2),
            font: base_font,
            align_x: adv_text::Alignment::Default,
            align_y: Vertical::Top,
            shaping: adv_text::Shaping::Basic,
            wrapping: text::Wrapping::None,
        });
        let gutter_bounds = gutter_paragraph.min_bounds();

        if self.entries.len() >= CODE_PARAGRAPH_CACHE_CAP
            && let Some((&evict_key, _)) = self.entries.iter().min_by_key(|(_, e)| e.last_used)
        {
            self.entries.remove(&evict_key);
        }
        self.entries.insert(
            key,
            CachedCodeLine {
                code_paragraph,
                gutter_paragraph,
                styled_runs,
                min_code_width,
                gutter_width: gutter_bounds.width,
                gutter_height: gutter_bounds.height,
                last_used: tick,
                overlay_key: None,
                sel_rects: Vec::new(),
                caret_offset: None,
            },
        );
        self.entries.get_mut(&key).expect("just inserted key")
    }
}

fn ensure_cached_code_overlays(
    entry: &mut CachedCodeLine,
    plain: &str,
    base_font: Font,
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
    let bounds = Size::new(f32::INFINITY, line_height);
    compute_styled_overlays(
        &entry.styled_runs,
        plain,
        base_font,
        font_size,
        iced::Color::WHITE,
        line_height,
        text::Wrapping::None,
        bounds,
        sel_range,
        cursor_col,
        entry.min_code_width,
        &mut entry.sel_rects,
        &mut entry.caret_offset,
    );
}

/// Single-widget virtualized syntax-highlighted code viewport for unwrapped mode.
///
/// Keeps a keyed LRU cache of shaped rich `Paragraph`s + line-number gutters so scrolling
/// shapes only newly revealed lines instead of thrashing Iced's positional `column![]` tree.
struct VirtualCodeViewport<'a> {
    inst: &'a CodeInstance,
    base_font: Font,
    font_size: f32,
    gutter_size: f32,
    gutter_w: f32,
    line_height: f32,
    code_min_w: f32,
    palette: AppPalette,
    syntax_palette: SyntaxPalette,
}

#[derive(Default)]
struct VirtualCodeViewportState {
    cache: RefCell<CodeLineCache>,
    last_click: Option<(Instant, Point, u8)>,
}

impl VirtualCodeViewport<'_> {
    fn hit_test_pos(
        &self,
        cache: &mut CodeLineCache,
        bounds: Rectangle,
        pos: Point,
    ) -> Option<(usize, usize)> {
        let total = self.inst.plain_lines.len();
        if total == 0 {
            return None;
        }
        let rel_y = pos.y - bounds.y - CODE_PAD_Y;
        let line_idx = if rel_y <= 0.0 {
            0
        } else {
            ((rel_y / self.line_height).floor() as usize).min(total - 1)
        };
        let plain = self
            .inst
            .plain_lines
            .get(line_idx)
            .map(String::as_str)
            .unwrap_or("");
        let char_len = self.inst.line_char_len(line_idx);
        if plain.is_empty() {
            return Some((line_idx, 0));
        }
        let code_x = bounds.x + CODE_PAD_X + self.gutter_w + CODE_GUTTER_GAP;
        let local_x = pos.x - code_x;
        if local_x <= 0.0 {
            return Some((line_idx, 0));
        }
        let spans = self.inst.lines.get(line_idx).map(Vec::as_slice);
        let entry = cache.get_or_shape_mut(
            line_idx,
            spans,
            plain,
            self.base_font,
            self.font_size,
            self.gutter_size,
            self.line_height,
            self.palette,
            self.syntax_palette,
        );
        if local_x >= entry.min_code_width {
            return Some((line_idx, char_len));
        }
        let local = Point::new(
            local_x,
            (pos.y - (bounds.y + CODE_PAD_Y + line_idx as f32 * self.line_height))
                .clamp(0.0, self.line_height),
        );
        let col = match entry.code_paragraph.hit_test(local) {
            Some(hit) => byte_idx_to_char_idx(plain, hit.cursor()),
            None => char_len,
        };
        Some((line_idx, col))
    }
}

impl Widget<PreviewEvent, iced::Theme, iced::Renderer> for VirtualCodeViewport<'_> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<VirtualCodeViewportState>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(VirtualCodeViewportState::default())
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
        let state = tree.state.downcast_ref::<VirtualCodeViewportState>();
        let cache = state.cache.borrow();
        let total_lines = self.inst.plain_lines.len();
        let char_w = self.font_size * MONO_CHAR_WIDTH_RATIO;
        let est_code_w = self.inst.max_line_chars as f32 * char_w + 16.0;
        let code_w = est_code_w
            .max(cache.max_seen_code_width)
            .max(self.code_min_w);
        let width = CODE_PAD_X * 2.0 + self.gutter_w + CODE_GUTTER_GAP + code_w;
        let height =
            (total_lines as f32 * self.line_height).max(self.line_height) + CODE_PAD_Y * 2.0;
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
        let state = tree.state.downcast_mut::<VirtualCodeViewportState>();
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
        if let Some(pos) = cursor.position_over(*viewport)
            && layout.bounds().contains(pos)
        {
            let code_x = layout.bounds().x + CODE_PAD_X + self.gutter_w + CODE_GUTTER_GAP;
            if pos.x >= code_x {
                return mouse::Interaction::Text;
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
        if !bounds.intersects(viewport) {
            return;
        }
        let total_lines = self.inst.plain_lines.len();
        if total_lines == 0 {
            return;
        }
        let rel_top = (viewport.y - bounds.y - CODE_PAD_Y).max(0.0);
        let rel_bot = (viewport.y + viewport.height - bounds.y - CODE_PAD_Y).max(0.0);
        let first = (rel_top / self.line_height).floor() as usize;
        let last = ((rel_bot / self.line_height).ceil() as usize + 1).min(total_lines);
        if first >= last {
            return;
        }

        let state = tree.state.downcast_ref::<VirtualCodeViewportState>();
        let mut cache = state.cache.borrow_mut();
        use iced::advanced::Renderer as _;

        let fg = to_color(self.palette.view_fg);
        let gutter_fg = to_color(self.palette.muted_fg);
        let cur_bg = Background::Color(to_color(self.palette.accent).scale_alpha(0.08));
        let sel_bg = Background::Color(to_color(self.palette.selection_bg).scale_alpha(0.5));
        let caret_bg = Background::Color(to_color(self.palette.accent));
        let gutter_right = bounds.x + CODE_PAD_X + self.gutter_w - 8.0;
        let code_x = bounds.x + CODE_PAD_X + self.gutter_w + CODE_GUTTER_GAP;
        let code_w = (bounds.x + bounds.width - CODE_PAD_X - code_x).max(1.0);

        for idx in first..last {
            let row_y = bounds.y + CODE_PAD_Y + idx as f32 * self.line_height;
            let spans = self.inst.lines.get(idx).map(Vec::as_slice);
            let plain = self
                .inst
                .plain_lines
                .get(idx)
                .map(String::as_str)
                .unwrap_or("");
            let char_len = self.inst.line_char_len(idx);
            let is_current = idx == self.inst.cursor.cursor.line;
            let cursor_col = is_current.then_some(self.inst.cursor.cursor.col);
            let sel_range = self.inst.cursor.selection_char_range_for_line(idx, char_len);

            if is_current {
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(
                            Point::new(code_x, row_y),
                            Size::new(code_w, self.line_height),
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
                spans,
                plain,
                self.base_font,
                self.font_size,
                self.gutter_size,
                self.line_height,
                self.palette,
                self.syntax_palette,
            );
            if sel_range.is_some() || cursor_col.is_some() {
                ensure_cached_code_overlays(
                    entry,
                    plain,
                    self.base_font,
                    self.font_size,
                    self.line_height,
                    sel_range,
                    cursor_col,
                );
            }

            let gutter_y = row_y + ((self.line_height - entry.gutter_height) * 0.5).max(0.0);
            let gutter_x = gutter_right - entry.gutter_width;
            adv_text::Renderer::fill_paragraph(
                renderer,
                entry.gutter_paragraph.raw(),
                Point::new(gutter_x, gutter_y),
                gutter_fg,
                *viewport,
            );

            if sel_range.is_some() {
                for rect in &entry.sel_rects {
                    renderer.fill_quad(
                        Quad {
                            bounds: Rectangle::new(
                                Point::new(code_x + rect.x, row_y + rect.y),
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
                &entry.code_paragraph,
                Point::new(code_x, row_y),
                fg,
                *viewport,
            );

            if cursor_col.is_some()
                && let Some(offset) = entry.caret_offset
            {
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(
                            Point::new(code_x + offset.x, row_y + offset.y),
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

impl<'a> From<VirtualCodeViewport<'a>> for Element<'a, PreviewEvent> {
    fn from(widget: VirtualCodeViewport<'a>) -> Self {
        Element::new(widget)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_syntax_and_fast_matcher_agree_on_common_files() {
        assert!(is_known_code_file(Path::new("/a/main.rs"), "rs", None));
        assert!(is_known_code_file(Path::new("/a/paper.typ"), "typ", None));
        assert!(is_known_code_file(Path::new("/a/Makefile"), "", None));
        assert!(!is_known_code_file(Path::new("/a/notes.txt"), "txt", Some("text/plain")));
        assert!(!is_known_code_file(Path::new("/a/plainfile"), "", None));

        assert!(detect_syntax(Path::new("/a/main.rs"), "rs", None).is_some());
        assert!(detect_syntax(Path::new("/a/paper.typ"), "typ", None).is_some());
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
        let payload = "let s = \"a\x1Eb\rc\u{2029}d — 🚀\";\t\n";
        let mut lexer = LexerState::new(syntax);
        let out = lexer
            .push_bytes_cancellable(payload.as_bytes(), true, &AtomicBool::new(false))
            .unwrap();
        assert_eq!(out.len(), 1);
        let (spans, plain, _) = &out[0];
        let joined: String = spans.iter().map(|s| s.slice(plain)).collect();
        assert_eq!(&joined, plain);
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
        let out = lexer
            .push_bytes_cancellable(md.as_bytes(), true, &AtomicBool::new(false))
            .unwrap();

        assert!(out[0].0
            .iter()
            .any(|s| s.role == SyntaxRole::Keyword && s.bold));
        let line2_plain = &out[2].1;
        assert!(out[2].0.iter().any(|s| s.bold && s.slice(line2_plain).contains("bold")));
        assert!(out[2].0.iter().any(|s| s.italic && s.slice(line2_plain).contains("italic")));
        assert!(out[2].0
            .iter()
            .any(|s| s.role == SyntaxRole::String && s.slice(line2_plain).contains("code")));
        assert!(out[2].0
            .iter()
            .any(|s| s.role == SyntaxRole::Function && s.slice(line2_plain).contains("https://example.com")));
        assert!(out[3].0.iter().any(|s| s.role == SyntaxRole::Comment));
        assert!(out[4].0.iter().any(|s| s.role == SyntaxRole::Operator));
    }

    #[test]
    fn code_highlight_cache_hits_and_evicts() {
        let mut cache = CodeHighlightCache::default();
        let key1 = CodeCacheKey {
            path: std::path::PathBuf::from("/a.rs"),
            size_bytes: 10,
            modified: None,
        };
        let key2 = CodeCacheKey {
            path: std::path::PathBuf::from("/a.rs"),
            size_bytes: 11,
            modified: None,
        };
        let doc = CachedCodeDoc {
            syntax_name: "Rust".to_string(),
            bytes_loaded: 10,
            total_size: Some(10),
            eof: true,
            plain_lines: Arc::new(vec!["fn main(){}".to_string()]),
            line_char_lens: Arc::new(vec![11]),
            max_line_chars: 11,
            lines: Arc::new(vec![vec![HighlightedSpan {
                start: 0,
                end: 2,
                role: SyntaxRole::Keyword,
                bold: false,
                italic: false,
            }]]),
            approx_bytes: 128,
            last_used: 0,
        };
        cache.insert(key1.clone(), doc.clone());
        assert!(cache.get(&key1).is_some());
        assert!(cache.get(&key2).is_none()); // invalidated when size changes

        // Oversized entries exceeding per-entry cap are not cached.
        let huge = CachedCodeDoc {
            approx_bytes: CODE_HIGHLIGHT_CACHE_MAX_ENTRY_BYTES + 1,
            ..doc
        };
        cache.insert(key2.clone(), huge);
        assert!(cache.get(&key2).is_none());
    }

    #[test]
    fn detect_syntax_by_token_and_highlight_snippet() {
        assert!(detect_syntax_by_token("rust").is_some());
        assert!(detect_syntax_by_token("rs").is_some());
        assert!(detect_syntax_by_token("js,ignore").is_some());
        assert!(detect_syntax_by_token("TOML").is_some());
        assert!(detect_syntax_by_token("").is_none());
        assert!(detect_syntax_by_token("not_a_real_language_xyz").is_none());

        let lines = ["/* multi-line", "   comment */", "let x = \"hi\";"];
        let highlighted = highlight_code_snippet("rust", &lines).expect("rust highlights");
        assert_eq!(highlighted.len(), 3);
        assert!(highlighted[0].iter().any(|s| s.role == SyntaxRole::Comment));
        assert!(highlighted[1].iter().any(|s| s.role == SyntaxRole::Comment));
        assert!(highlighted[2].iter().any(|s| s.role == SyntaxRole::Keyword));
        assert!(highlighted[2].iter().any(|s| s.role == SyntaxRole::String));
    }
}
