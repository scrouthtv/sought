use iced::futures::StreamExt;
use iced::widget::container;
use iced::{mouse, Background, Element, Event, Font, Length, Point, Settings, Size, Task};
use iced_test::simulator::Simulator;
use sought_config::{FontSpec, PreviewConfig};
use sought_fs::{FileSystem, MockFs};
use sought_preview::viewers::markdown::MarkdownModule;
use sought_preview::{PreviewContext, PreviewEvent, PreviewFonts, PreviewInstance, PreviewModule};
use sought_theme::AppPalette;
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, OnceLock};

pub(crate) const VIEWPORT_WIDTH: f32 = 860.0;
const FONT_FILES: &[&str] = &[
    "DejaVuSans.ttf",
    "DejaVuSans-Bold.ttf",
    "DejaVuSans-Oblique.ttf",
    "DejaVuSans-BoldOblique.ttf",
    "DejaVuSansMono.ttf",
    "DejaVuSansMono-Bold.ttf",
    "DejaVuSansMono-Oblique.ttf",
    "DejaVuSansMono-BoldOblique.ttf",
];

pub(crate) fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

pub(crate) fn markdown_fixtures_dir() -> PathBuf {
    fixtures_dir().join("markdown")
}

fn load_test_fonts() -> Vec<Cow<'static, [u8]>> {
    static LOADED: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    let font_dir = fixtures_dir().join("fonts");
    let data = LOADED.get_or_init(|| {
        let mut out = Vec::with_capacity(FONT_FILES.len());
        for name in FONT_FILES {
            let path = font_dir.join(name);
            let bytes = std::fs::read(&path).unwrap_or_else(|err| {
                panic!(
                    "Missing deterministic test font '{}' ({err}).\n\
                     Run `python3 scripts/fetch-test-fonts.py` first.",
                    path.display()
                )
            });
            out.push(bytes);
        }
        out
    });
    data.iter().map(|v| Cow::Owned(v.clone())).collect()
}

pub(crate) fn test_settings() -> Settings {
    Settings {
        fonts: load_test_fonts(),
        default_font: Font::with_name("DejaVu Sans"),
        ..Settings::default()
    }
}

pub(crate) fn test_font_specs() -> (FontSpec, FontSpec, FontSpec, FontSpec) {
    let toolbar = FontSpec {
        family: Some("DejaVu Sans".to_string()),
        size: 13,
    };
    let mono = FontSpec {
        family: Some("DejaVu Sans Mono".to_string()),
        size: 13,
    };
    let code = FontSpec {
        family: Some("DejaVu Sans Mono".to_string()),
        size: 14,
    };
    let prose = FontSpec {
        family: Some("DejaVu Sans".to_string()),
        size: 14,
    };
    (toolbar, mono, code, prose)
}

fn drain_preview_tasks(
    instance: &mut dyn PreviewInstance,
    ctx: &PreviewContext,
    initial: Task<PreviewEvent>,
) {
    let mut queue = vec![initial];
    while let Some(task) = queue.pop() {
        let Some(mut stream) = iced_runtime::task::into_stream(task) else {
            continue;
        };
        let events: Vec<PreviewEvent> = iced::futures::executor::block_on(async {
            let mut out = Vec::new();
            while let Some(action) = stream.next().await {
                if let iced_runtime::Action::Output(ev) = action {
                    out.push(ev);
                }
            }
            out
        });
        for ev in events {
            queue.push(instance.update(ctx, ev));
        }
    }
}

pub(crate) fn load_markdown_instance(fixture_bytes: &[u8]) -> (Box<dyn PreviewInstance>, PreviewContext) {
    let fs = MockFs::new(true);
    let path = PathBuf::from("/fixture.md");
    fs.add_file(&path, fixture_bytes.to_vec());
    let fs_arc: Arc<dyn FileSystem> = Arc::new(fs);

    let ctx = PreviewContext {
        fs: fs_arc,
        path,
        mime: Some("text/markdown".to_string()),
        size_bytes: Some(fixture_bytes.len() as u64),
        modified: None,
        config: PreviewConfig::default(),
        generation: 1,
        cancel: Arc::new(AtomicBool::new(false)),
        scroll_id: "md-visual-test-scroll".to_string(),
    };

    let mut instance = MarkdownModule.create();
    let start_task = instance.start(&ctx);
    drain_preview_tasks(instance.as_mut(), &ctx, start_task);
    (instance, ctx)
}

pub(crate) fn wrap_with_background<'a>(
    inner: Element<'a, PreviewEvent>,
    palette: AppPalette,
) -> Element<'a, PreviewEvent> {
    let bg = iced::Color::from_rgb8(palette.view_bg.r, palette.view_bg.g, palette.view_bg.b);
    container(inner)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(bg)),
            ..Default::default()
        })
        .into()
}

pub(crate) fn find_staged_png(dir: &Path, prefix: &str) -> PathBuf {
    std::fs::read_dir(dir)
        .unwrap_or_else(|err| panic!("read temp capture dir '{}': {err}", dir.display()))
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().starts_with(prefix))
                .unwrap_or(false)
        })
        .unwrap_or_else(|| {
            panic!(
                "staged PNG with prefix '{prefix}' should exist in '{}'",
                dir.display()
            )
        })
}

fn measure_content_height(
    instance: &mut dyn PreviewInstance,
    palette: AppPalette,
    fonts: PreviewFonts<'_>,
) -> f32 {
    // Materialize every Markdown item (bypassing `MD_VIRTUALIZE_THRESHOLD`) before measuring.
    instance.set_viewport_height(100_000.0);
    let probe_height = 200.0;
    let root = wrap_with_background(instance.view(palette, fonts), palette);
    let mut ui = Simulator::with_size(
        test_settings(),
        Size::new(VIEWPORT_WIDTH, probe_height),
        root,
    );
    ui.point_at(Point::new(VIEWPORT_WIDTH * 0.5, probe_height * 0.5));
    let _ = ui.simulate([Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Lines { x: 0.0, y: -1.0 },
    })]);

    let measured = ui
        .into_messages()
        .find_map(|ev| match ev {
            PreviewEvent::Scrolled(vp) => Some(vp.content_bounds().height),
            _ => None,
        })
        .expect("Expected scrollable Viewport event to report markdown content height");

    assert!(
        measured > 0.0,
        "Measured markdown content height must be positive, got {measured}"
    );
    measured.ceil()
}

pub(crate) fn render_markdown_rgba(
    instance: &dyn PreviewInstance,
    palette: AppPalette,
    fonts: PreviewFonts<'_>,
    size: Size,
) -> (u32, u32, Vec<u8>) {
    let theme = if palette.is_dark {
        iced::Theme::Dark
    } else {
        iced::Theme::Light
    };
    let root = wrap_with_background(instance.view(palette, fonts), palette);
    let mut ui = Simulator::with_size(test_settings(), size, root);
    let snapshot = ui.snapshot(&theme).expect("render markdown snapshot");

    // Extract RGBA via iced_test's staging writer (which appends `-<renderer>.png`).
    let tmp_dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("md-visual-capture");
    std::fs::create_dir_all(&tmp_dir).expect("create temp capture dir");
    let unique = format!(
        "cap-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let tmp_base = tmp_dir.join(format!("{unique}.png"));
    snapshot
        .matches_image(&tmp_base)
        .expect("write staged snapshot PNG");

    let generated = find_staged_png(&tmp_dir, &format!("{unique}-"));
    let img = image::open(&generated)
        .expect("decode staged PNG")
        .to_rgba8();
    let _ = std::fs::remove_file(&generated);
    let (w, h) = img.dimensions();
    (w, h, img.into_raw())
}

fn save_rgba_png(path: &Path, width: u32, height: u32, rgba: &[u8]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create output dir");
    }
    image::save_buffer(path, rgba, width, height, image::ColorType::Rgba8)
        .unwrap_or_else(|err| panic!("failed to write '{}': {err}", path.display()));
}

pub(crate) fn check_rgba_matches(
    label: &str,
    golden_path: &Path,
    width: u32,
    height: u32,
    actual: &[u8],
) -> Result<(), String> {
    let update = std::env::var("UPDATE_SNAPSHOTS").ok().as_deref() == Some("1");
    if update {
        save_rgba_png(golden_path, width, height, actual);
        eprintln!(
            "  updated golden snapshot: {} ({width}x{height})",
            golden_path.display()
        );
        return Ok(());
    }

    if !golden_path.is_file() {
        return Err(format!(
            "Missing golden snapshot '{}' for {label}.\n\
             Run `UPDATE_SNAPSHOTS=1 cargo test -p sought-preview --test markdown_visual` to create it.",
            golden_path.display()
        ));
    }

    let expected_img = image::open(golden_path)
        .unwrap_or_else(|err| panic!("failed to decode '{}': {err}", golden_path.display()))
        .to_rgba8();
    let (ew, eh) = expected_img.dimensions();
    let expected = expected_img.into_raw();

    if (width, height) != (ew, eh) {
        let diff_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/visual-diffs/markdown");
        let actual_path = diff_dir.join(format!("{label}-actual.png"));
        save_rgba_png(&actual_path, width, height, actual);
        return Err(format!(
            "{label}: dimension mismatch (expected {ew}x{eh}, actual {width}x{height}).\n\
             Actual PNG saved to {}",
            actual_path.display()
        ));
    }

    if actual != expected.as_slice() {
        let total_pixels = (width as usize) * (height as usize);
        let mut diff_pixels = 0usize;
        let mut first_diff: Option<(u32, u32, [u8; 4], [u8; 4])> = None;
        let mut diff_buf = vec![0u8; actual.len()];

        for idx in 0..total_pixels {
            let off = idx * 4;
            let a = [
                actual[off],
                actual[off + 1],
                actual[off + 2],
                actual[off + 3],
            ];
            let e = [
                expected[off],
                expected[off + 1],
                expected[off + 2],
                expected[off + 3],
            ];
            if a != e {
                diff_pixels += 1;
                if first_diff.is_none() {
                    first_diff = Some((
                        (idx % width as usize) as u32,
                        (idx / width as usize) as u32,
                        e,
                        a,
                    ));
                }
                // Highlight mismatch in opaque magenta.
                diff_buf[off] = 255;
                diff_buf[off + 1] = 0;
                diff_buf[off + 2] = 255;
                diff_buf[off + 3] = 255;
            } else {
                // Dim matching pixels so diffs stand out clearly.
                diff_buf[off] = a[0] / 3;
                diff_buf[off + 1] = a[1] / 3;
                diff_buf[off + 2] = a[2] / 3;
                diff_buf[off + 3] = 255;
            }
        }

        let diff_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/visual-diffs/markdown");
        let actual_path = diff_dir.join(format!("{label}-actual.png"));
        let diff_path = diff_dir.join(format!("{label}-diff.png"));
        save_rgba_png(&actual_path, width, height, actual);
        save_rgba_png(&diff_path, width, height, &diff_buf);

        let pct = (diff_pixels as f64 / total_pixels.max(1) as f64) * 100.0;
        let (x, y, e, a) = first_diff.unwrap();
        return Err(format!(
            "{label}: pixel mismatch — {diff_pixels}/{total_pixels} pixels differ ({pct:.4}%).\n\
             First difference at ({x}, {y}): expected RGBA {e:?}, actual RGBA {a:?}.\n\
             Actual PNG: {}\n\
             Diff PNG:   {}",
            actual_path.display(),
            diff_path.display()
        ));
    }

    Ok(())
}

pub(crate) fn check_markdown_visual(fixture_stem: &str) -> Result<(), String> {
    let md_path = markdown_fixtures_dir().join(format!("{fixture_stem}.md"));
    let md_bytes = std::fs::read(&md_path)
        .unwrap_or_else(|err| panic!("failed to read fixture '{}': {err}", md_path.display()));
    let (toolbar, mono, code, prose) = test_font_specs();
    let fonts = PreviewFonts {
        toolbar: &toolbar,
        mono: &mono,
        code: &code,
        prose: &prose,
    };

    let mut errors = Vec::new();
    for (theme_name, palette) in [
        ("dark", AppPalette::default_dark()),
        ("light", AppPalette::default_light()),
    ] {
        let (mut instance, _ctx) = load_markdown_instance(&md_bytes);
        let full_height = measure_content_height(instance.as_mut(), palette, fonts);

        // Ensure all items stay materialized when rendering the full-document snapshot.
        let (mut instance, _ctx) = load_markdown_instance(&md_bytes);
        instance.set_viewport_height(full_height);
        let (w, h, rgba) = render_markdown_rgba(
            instance.as_ref(),
            palette,
            fonts,
            Size::new(VIEWPORT_WIDTH, full_height),
        );

        let label = format!("{fixture_stem}-{theme_name}");
        let golden_path = markdown_fixtures_dir().join(format!("{label}.png"));
        if let Err(err) = check_rgba_matches(&label, &golden_path, w, h, &rgba) {
            errors.push(err);
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n\n"))
    }
}
