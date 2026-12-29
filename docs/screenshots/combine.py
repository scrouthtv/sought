#!/usr/bin/env python3
"""Combine dark and light screenshots with a slightly oblique center split."""

import argparse
from pathlib import Path
from PIL import Image, ImageDraw


def parse_hex_color(value: str) -> tuple[int, int, int, int]:
    """Parse #RRGGBB or #RRGGBBAA hex color string into an RGBA tuple."""
    hex_str = value.lstrip("#")
    if len(hex_str) == 6:
        r, g, b = (int(hex_str[i : i + 2], 16) for i in (0, 2, 4))
        return (r, g, b, 255)
    if len(hex_str) == 8:
        r, g, b, a = (int(hex_str[i : i + 2], 16) for i in (0, 2, 4, 6))
        return (r, g, b, a)
    raise argparse.ArgumentTypeError(
        f"Invalid color '{value}': expected #RRGGBB or #RRGGBBAA"
    )


def combine_split(
    dark_path: Path,
    light_path: Path,
    output_path: Path,
    slant_ratio: float = 0.1,
    line_width: int = 6,
    line_color: tuple[int, int, int, int] = (61, 174, 233, 255),
) -> None:
    dark = Image.open(dark_path).convert("RGBA")
    light = Image.open(light_path).convert("RGBA")

    if light.size != dark.size:
        light = light.resize(dark.size, Image.Resampling.LANCZOS)

    w, h = dark.size
    cx = w / 2.0
    dx = w * slant_ratio / 2.0  # horizontal offset at top and bottom

    # Supersample mask & divider line for crisp anti-aliasing
    scale = 4
    sw, sh = w * scale, h * scale
    top_x = (cx + dx) * scale
    bot_x = (cx - dx) * scale

    mask_hi = Image.new("L", (sw, sh), 0)
    mask_draw = ImageDraw.Draw(mask_hi)
    # Left half (dark) = 255, right half (light) = 0
    mask_draw.polygon([(0, 0), (top_x, 0), (bot_x, sh), (0, sh)], fill=255)
    mask = mask_hi.resize((w, h), Image.Resampling.LANCZOS)

    combined = Image.composite(dark, light, mask)

    if line_width > 0:
        # Draw the oblique divider as a polygon so its thickness is uniform and
        # extends cleanly to the top and bottom edges.
        half_w = (line_width * scale) / 2.0
        line_hi = Image.new("RGBA", (sw, sh), (0, 0, 0, 0))
        line_draw = ImageDraw.Draw(line_hi)
        line_draw.polygon(
            [
                (top_x - half_w, 0),
                (top_x + half_w, 0),
                (bot_x + half_w, sh),
                (bot_x - half_w, sh),
            ],
            fill=line_color,
        )
        line = line_hi.resize((w, h), Image.Resampling.LANCZOS)
        combined = Image.alpha_composite(combined, line)

    output_path.parent.mkdir(parents=True, exist_ok=True)
    combined.save(output_path)
    print(f"Saved {output_path} ({w}x{h})")


def combine_all(
    directory: Path,
    slant_ratio: float = 0.1,
    line_width: int = 6,
    line_color: tuple[int, int, int, int] = (61, 174, 233, 255),
) -> None:
    """Combine every *-dark.png / *-light.png pair in `directory` into *-split.png."""
    dark_files = sorted(directory.glob("*-dark.png"))
    combined_count = 0
    for dark_path in dark_files:
        stem = dark_path.name.removesuffix("-dark.png")
        light_path = directory / f"{stem}-light.png"
        if not light_path.is_file():
            print(f"Skipping {dark_path.name} (missing {light_path.name})")
            continue
        output_path = directory / f"{stem}-split.png"
        combine_split(
            dark_path=dark_path,
            light_path=light_path,
            output_path=output_path,
            slant_ratio=slant_ratio,
            line_width=line_width,
            line_color=line_color,
        )
        combined_count += 1
    if combined_count == 0:
        print(f"No *-dark.png / *-light.png pairs found in {directory}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--dir",
        type=Path,
        default=Path(__file__).resolve().parent,
        help="Directory to scan for *-dark.png / *-light.png pairs (default: script directory)",
    )
    parser.add_argument(
        "--dark",
        type=Path,
        default=None,
        help="Path to a single dark screenshot (requires --light)",
    )
    parser.add_argument(
        "--light",
        type=Path,
        default=None,
        help="Path to a single light screenshot (requires --dark)",
    )
    parser.add_argument(
        "--output",
        type=Path,
        default=None,
        help="Path for the combined output image when using --dark and --light",
    )
    parser.add_argument(
        "--slant",
        type=float,
        default=0.1,
        help="Oblique slant as a fraction of image width (default: 0.1)",
    )
    parser.add_argument(
        "--line-width",
        type=int,
        default=6,
        help="Divider line width in pixels; 0 to disable (default: 6)",
    )
    parser.add_argument(
        "--line-color",
        type=parse_hex_color,
        default=parse_hex_color("#3daee9"),
        help="Divider line color as #RRGGBB or #RRGGBBAA (default: #3daee9)",
    )
    args = parser.parse_args()

    if args.dark is not None or args.light is not None:
        if args.dark is None or args.light is None:
            parser.error("--dark and --light must be provided together")
        output = args.output
        if output is None:
            stem = args.dark.name.removesuffix("-dark.png")
            output = args.dark.parent / f"{stem}-split.png"
        combine_split(
            dark_path=args.dark,
            light_path=args.light,
            output_path=output,
            slant_ratio=args.slant,
            line_width=args.line_width,
            line_color=args.line_color,
        )
    else:
        combine_all(
            directory=args.dir,
            slant_ratio=args.slant,
            line_width=args.line_width,
            line_color=args.line_color,
        )


if __name__ == "__main__":
    main()

