#!/usr/bin/env python3
"""Regenerate screenshots and verify they match the committed PNGs."""

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from PIL import Image, ImageChops, ImageStat

# Allow small cross-distro font-hinting drift (mean channel diff <= 2.5 / 255 ≈ 1%),
# while catching real layout, color, widget, or missing-screenshot regressions.
DEFAULT_MAX_MEAN_DIFF = 2.5


def log_error(message: str) -> None:
    if os.environ.get("GITHUB_ACTIONS") == "true":
        print(f"::error::{message}")
    else:
        print(f"ERROR: {message}", file=sys.stderr)


def compare_directories(
    committed_dir: Path,
    current_dir: Path,
    max_mean_diff: float,
) -> bool:
    """Compare PNGs in two directories. Returns True if all match within tolerance."""
    committed = {p.name: p for p in sorted(committed_dir.glob("*.png"))}
    current = {p.name: p for p in sorted(current_dir.glob("*.png"))}

    failed = False
    for name in sorted(set(committed) | set(current)):
        if name not in committed:
            log_error(f"New uncommitted screenshot generated: docs/screenshots/{name}")
            failed = True
            continue
        if name not in current:
            log_error(
                f"Committed screenshot missing after regeneration: docs/screenshots/{name}"
            )
            failed = True
            continue

        img_a = Image.open(committed[name]).convert("RGBA")
        img_b = Image.open(current[name]).convert("RGBA")
        if img_a.size != img_b.size:
            log_error(f"{name}: dimensions changed ({img_a.size} -> {img_b.size})")
            failed = True
            continue

        diff = ImageChops.difference(img_a, img_b)
        mean_diff = sum(ImageStat.Stat(diff).mean) / 4.0
        status = "OK" if mean_diff <= max_mean_diff else "OUT OF DATE"
        print(f"  {name}: mean channel diff = {mean_diff:.3f}/255 ({status})")
        if mean_diff > max_mean_diff:
            failed = True

    return not failed


def main() -> int:
    script_dir = Path(__file__).resolve().parent
    repo_root = script_dir.parents[1]

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--dir",
        type=Path,
        default=script_dir,
        help="Screenshot directory to verify (default: docs/screenshots)",
    )
    parser.add_argument(
        "--max-mean-diff",
        type=float,
        default=DEFAULT_MAX_MEAN_DIFF,
        help=f"Maximum allowed mean RGBA channel diff out of 255 (default: {DEFAULT_MAX_MEAN_DIFF})",
    )
    args = parser.parse_args()

    screenshots_dir = args.dir.resolve()
    combine_script = script_dir / "combine.py"

    with tempfile.TemporaryDirectory(prefix="committed-screenshots-") as tmp:
        committed_dir = Path(tmp)
        for png in sorted(screenshots_dir.glob("*.png")):
            shutil.copy2(png, committed_dir / png.name)

        subprocess.run(
            [
                "cargo",
                "run",
                "-p",
                "sought-ui",
                "--quiet",
                "--example",
                "screenshots",
                "--features",
                "papirus-icons",
            ],
            cwd=repo_root,
            check=True,
        )
        subprocess.run(
            [sys.executable, str(combine_script), "--dir", str(screenshots_dir)],
            cwd=repo_root,
            check=True,
        )

        if not compare_directories(committed_dir, screenshots_dir, args.max_mean_diff):
            log_error(
                "Screenshots in docs/screenshots/ are out of date. Regenerate them with:\n"
                "  cargo run -p sought-ui --example screenshots --features papirus-icons && python3 docs/screenshots/combine.py"
            )
            return 1

    return 0


if __name__ == "__main__":
    sys.exit(main())
