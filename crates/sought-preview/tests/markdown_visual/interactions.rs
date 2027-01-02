use crate::harness::{
    find_staged_png, load_markdown_instance, test_font_specs, test_settings, wrap_with_background,
};
use iced::{mouse, Event, Point, Size};
use iced_test::simulator::Simulator;
use sought_preview::PreviewFonts;
use sought_theme::AppPalette;
use std::path::PathBuf;

#[test]
fn markdown_link_hover_renders_tooltip_overlay() {
    let md = b"Visit [Example Site](https://example.com/docs) for details.\n";
    let (toolbar, mono, code, prose) = test_font_specs();
    let fonts = PreviewFonts {
        toolbar: &toolbar,
        mono: &mono,
        code: &code,
        prose: &prose,
    };
    let palette = AppPalette::default_dark();
    let theme = iced::Theme::Dark;
    let size = Size::new(500.0, 120.0);

    let (instance, _ctx) = load_markdown_instance(md);
    let root = wrap_with_background(instance.view(palette, fonts), palette);
    let mut ui = Simulator::with_size(test_settings(), size, root);

    // Baseline frame with no hover.
    let base_snap = ui.snapshot(&theme).expect("baseline snapshot");
    let tmp_dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let base_path = tmp_dir.join("md-tooltip-base.png");
    let _ = base_snap.matches_image(&base_path);

    // Hover over "Example Site" (after "Visit " at ~x=80, y=22).
    let hover_pos = Point::new(85.0, 22.0);
    ui.point_at(hover_pos);
    let _ = ui.simulate([Event::Mouse(mouse::Event::CursorMoved {
        position: hover_pos,
    })]);
    let hover_snap = ui.snapshot(&theme).expect("hover snapshot");
    let hover_path = tmp_dir.join("md-tooltip-hover.png");
    let _ = hover_snap.matches_image(&hover_path);

    let base_png = find_staged_png(&tmp_dir, "md-tooltip-base-");
    let hover_png = find_staged_png(&tmp_dir, "md-tooltip-hover-");
    let base_img = image::open(&base_png).unwrap().to_rgba8();
    let hover_img = image::open(&hover_png).unwrap().to_rgba8();
    let _ = std::fs::remove_file(&base_png);
    let _ = std::fs::remove_file(&hover_png);

    let diff_count = base_img
        .as_raw()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(hover_img.as_raw().as_chunks::<4>().0.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        diff_count > 100,
        "Expected link hover tooltip overlay to change rendered pixels, got {diff_count} differing pixels"
    );
}
