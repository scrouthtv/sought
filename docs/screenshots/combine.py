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
    slant_ratio: float = 0.04,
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


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--dark",
        type=Path,
        default=Path("main-dark.png"),
        help="Path to the dark screenshot",
    )
    parser.add_argument(
        "--light",
        type=Path,
        default=Path("main-light.png"),
        help="Path to the light screenshot",
    )
    parser.add_argument(
        "--output",
        type=Path,
        default=Path("main-split.png"),
        help="Path for the combined output image",
    )
    parser.add_argument(
        "--slant",
        type=float,
        default=0.04,
        help="Oblique slant as a fraction of image width (default: 0.04)",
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

    combine_split(
        dark_path=args.dark,
        light_path=args.light,
        output_path=args.output,
        slant_ratio=args.slant,
        line_width=args.line_width,
        line_color=args.line_color,
    )


if __name__ == "__main__":
    main()

