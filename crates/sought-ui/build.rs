//! Rasterizes `docs/sought.svg` into `OUT_DIR/sought.png` (256×256) at compile time
//! and, on Windows, wraps it into `OUT_DIR/sought.ico` embedded as a Win32 PE resource.

use std::path::PathBuf;

const ICON_SIZE: u32 = 256;

fn main() {
    let svg_path = "../../docs/sought.svg";
    println!("cargo:rerun-if-changed={svg_path}");

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR must be set"));
    let svg_bytes = std::fs::read(svg_path).expect("failed to read docs/sought.svg");
    let png_bytes = rasterize_svg_to_png(&svg_bytes, ICON_SIZE);

    std::fs::write(out_dir.join("sought.png"), &png_bytes).expect("failed to write sought.png");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_windows_icon(&out_dir, &png_bytes);
    }
}

fn rasterize_svg_to_png(svg_bytes: &[u8], size: u32) -> Vec<u8> {
    let opts = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(svg_bytes, &opts).expect("invalid docs/sought.svg");
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size).expect("invalid icon size");
    let src = tree.size();
    let transform = resvg::tiny_skia::Transform::from_scale(
        size as f32 / src.width(),
        size as f32 / src.height(),
    );
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    pixmap.encode_png().expect("failed to encode sought.png")
}

fn embed_windows_icon(out_dir: &std::path::Path, png_bytes: &[u8]) {
    use std::path::Path;
    use std::process::Command;

    // Wrap the 256×256 PNG in a 22-byte Vista+ ICO container.
    let mut ico = Vec::with_capacity(22 + png_bytes.len());
    ico.extend_from_slice(&[0x00, 0x00, 0x01, 0x00, 0x01, 0x00]);
    ico.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x20, 0x00]);
    ico.extend_from_slice(&(png_bytes.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());
    ico.extend_from_slice(png_bytes);

    std::fs::write(out_dir.join("sought.ico"), ico).expect("failed to write sought.ico");
    let rc_path = out_dir.join("sought.rc");
    std::fs::write(&rc_path, "1 ICON \"sought.ico\"\n").expect("failed to write sought.rc");

    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        let obj_path = out_dir.join("sought_res.o");
        let windres_candidates: &[&str] = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
            Ok("aarch64") => &["aarch64-w64-mingw32-windres", "windres"],
            Ok("x86") => &["i686-w64-mingw32-windres", "windres"],
            _ => &["x86_64-w64-mingw32-windres", "windres"],
        };
        let ok = windres_candidates.iter().any(|tool| {
            Command::new(tool)
                .current_dir(out_dir)
                .args([
                    rc_path.to_str().unwrap(),
                    "-O",
                    "coff",
                    "-o",
                    obj_path.to_str().unwrap(),
                ])
                .status()
                .is_ok_and(|s| s.success())
        });
        if ok {
            println!("cargo:rustc-link-arg-bin=sought={}", obj_path.display());
        } else {
            println!("cargo:warning=windres not found; Windows exe icon resource not embedded");
        }
        return;
    }

    let Some(rc_exe) = find_windows_rc_exe() else {
        println!("cargo:warning=rc.exe not found; Windows exe icon resource not embedded");
        return;
    };

    let res_path = out_dir.join("sought.res");
    let ok = Command::new(rc_exe)
        .current_dir(out_dir)
        .args([
            "/nologo",
            "/fo",
            res_path.to_str().unwrap(),
            rc_path.to_str().unwrap(),
        ])
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        println!("cargo:rustc-link-arg-bin=sought={}", res_path.display());
    } else {
        println!("cargo:warning=rc.exe failed; Windows exe icon resource not embedded");
    }

    fn find_windows_rc_exe() -> Option<PathBuf> {
        if Command::new("rc.exe").arg("/?").output().is_ok() {
            return Some(PathBuf::from("rc.exe"));
        }
        let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
            Ok("aarch64") => "arm64",
            Ok("x86") => "x86",
            _ => "x64",
        };
        let mut versions: Vec<PathBuf> =
            std::fs::read_dir(Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin"))
                .ok()?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.is_dir())
                .collect();
        versions.sort();
        versions
            .into_iter()
            .rev()
            .map(|dir| dir.join(arch).join("rc.exe"))
            .find(|p| p.is_file())
    }
}
