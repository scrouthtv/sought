#![cfg(feature = "markdown")]

mod harness;
mod interactions;

const FIXTURES: &[&str] = &[
    "markdown_basic_syntax_test",
    "markdown_extended_syntax_test",
    "TEST",
];

#[test]
fn markdown_fixtures_visual_regression() {
    let mut failures = Vec::new();
    for stem in FIXTURES {
        if let Err(err) = harness::check_markdown_visual(stem) {
            failures.push(err);
        }
    }
    if !failures.is_empty() {
        panic!(
            "{} markdown visual fixture(s) failed:\n\n{}",
            failures.len(),
            failures.join("\n\n---\n\n")
        );
    }
}

#[cfg(feature = "code")]
#[test]
fn markdown_code_highlighting_visual_regression() {
    let md_path = harness::markdown_fixtures_dir().join("code.md");
    let md_bytes = std::fs::read(&md_path)
        .unwrap_or_else(|err| panic!("failed to read fixture '{}': {err}", md_path.display()));
    let (toolbar, mono, code, prose) = harness::test_font_specs();
    let fonts = sought_preview::PreviewFonts {
        toolbar: &toolbar,
        mono: &mono,
        code: &code,
        prose: &prose,
    };
    // `code.md` is 8,300+ lines; render a fixed-height viewport covering multiple languages
    // (jsx, shell, diff, bash) and language label pills while keeping golden PNGs compact.
    let size = iced::Size::new(harness::VIEWPORT_WIDTH, 1400.0);
    let mut failures = Vec::new();

    for (theme_name, palette) in [
        ("dark", sought_theme::AppPalette::default_dark()),
        ("light", sought_theme::AppPalette::default_light()),
    ] {
        let (mut instance, _ctx) = harness::load_markdown_instance(&md_bytes);
        instance.set_viewport_height(size.height);
        let (w, h, rgba) = harness::render_markdown_rgba(instance.as_ref(), palette, fonts, size);
        let label = format!("code-{theme_name}");
        let golden_path = harness::markdown_fixtures_dir().join(format!("{label}.png"));
        if let Err(err) = harness::check_rgba_matches(&label, &golden_path, w, h, &rgba) {
            failures.push(err);
        }
    }

    if !failures.is_empty() {
        panic!(
            "code.md visual regression failed:\n\n{}",
            failures.join("\n\n---\n\n")
        );
    }
}
