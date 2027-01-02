pub(crate) mod block_cache;
pub(crate) mod cursor;
pub mod pan_zoom;
pub mod previewer;
pub mod registry;
pub mod stream;
mod styles;
pub mod viewers;
pub(crate) mod virtual_scrollbar;

pub use previewer::{PreviewAction, PreviewHostMode, PreviewMessage, Previewer};
pub use registry::{
    default_registry, is_likely_binary, HexColumn, PreviewContext, PreviewEvent, PreviewFonts,
    PreviewInstance, PreviewModule, PreviewRegistry, SearchMatch, SearchOutcome, SearchQuery,
};

use iced::Font;
use sought_config::{FontSpec, MAX_FONT_SIZE, MIN_FONT_SIZE};
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

/// Intern a font family name once so `iced::Font::with_name` receives a `&'static str`
/// without leaking memory on repeated frames.
pub fn resolve_font(spec: &FontSpec, base: Font) -> Font {
    let Some(name) = spec.trimmed_family() else {
        return base;
    };
    static INTERNED: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let pool = INTERNED.get_or_init(|| Mutex::new(HashSet::new()));
    let static_name: &'static str = {
        let mut guard = pool.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(&existing) = guard.get(name) {
            existing
        } else {
            let leaked: &'static str = Box::leak(name.to_owned().into_boxed_str());
            guard.insert(leaked);
            leaked
        }
    };
    Font {
        family: iced::font::Family::Name(static_name),
        ..base
    }
}

/// Return a custom [`Font`] only when `spec` specifies a non-empty family name,
/// leaving `text.font` as `None` so `iced` falls back to `renderer.default_font()`.
pub fn resolve_optional_font(spec: &FontSpec) -> Option<Font> {
    spec.trimmed_family()?;
    Some(resolve_font(spec, Font::DEFAULT))
}

/// Scaled line height for monospace text/code/hex preview rows (18 px at default 13 px).
pub fn line_height_for_font_size(size: u16) -> f32 {
    (size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE) as f32 + 5.0).max(14.0)
}
