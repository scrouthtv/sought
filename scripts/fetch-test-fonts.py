#!/usr/bin/env python3
"""Download pinned DejaVu 2.37 TTF fonts for cross-OS pixel-perfect visual tests."""

from __future__ import annotations

import hashlib
import io
import sys
import tarfile
import urllib.request
from pathlib import Path

ARCHIVE_URL = (
    "https://github.com/dejavu-fonts/dejavu-fonts/releases/download/"
    "version_2_37/dejavu-fonts-ttf-2.37.tar.bz2"
)
ARCHIVE_SHA256 = "fa9ca4d13871dd122f61258a80d01751d603b4d3ee14095d65453b4e846e17d7"

FONT_FILES = (
    "DejaVuSans.ttf",
    "DejaVuSans-Bold.ttf",
    "DejaVuSans-Oblique.ttf",
    "DejaVuSans-BoldOblique.ttf",
    "DejaVuSansMono.ttf",
    "DejaVuSansMono-Bold.ttf",
    "DejaVuSansMono-Oblique.ttf",
    "DejaVuSansMono-BoldOblique.ttf",
)

DEST_DIR = (
    Path(__file__).resolve().parent.parent
    / "crates"
    / "sought-preview"
    / "tests"
    / "fixtures"
    / "fonts"
)


def main() -> int:
    if all((DEST_DIR / name).is_file() for name in FONT_FILES):
        print(f"Deterministic test fonts already present in {DEST_DIR}")
        return 0

    print(f"Downloading {ARCHIVE_URL} ...")
    with urllib.request.urlopen(ARCHIVE_URL, timeout=60) as resp:
        archive_bytes = resp.read()

    actual_sha256 = hashlib.sha256(archive_bytes).hexdigest()
    if actual_sha256 != ARCHIVE_SHA256:
        print(
            f"ERROR: SHA-256 mismatch for {ARCHIVE_URL}\n"
            f"  expected: {ARCHIVE_SHA256}\n"
            f"  actual:   {actual_sha256}",
            file=sys.stderr,
        )
        return 1

    DEST_DIR.mkdir(parents=True, exist_ok=True)
    needed = set(FONT_FILES)
    extracted: set[str] = set()

    with tarfile.open(fileobj=io.BytesIO(archive_bytes), mode="r:bz2") as tf:
        for member in tf.getmembers():
            name = Path(member.name).name
            if name in needed and member.isfile():
                src = tf.extractfile(member)
                if src is None:
                    continue
                (DEST_DIR / name).write_bytes(src.read())
                extracted.add(name)

    missing = sorted(needed - extracted)
    if missing:
        print(
            f"ERROR: Missing expected font files in archive: {', '.join(missing)}",
            file=sys.stderr,
        )
        return 1

    print(f"Extracted {len(extracted)} DejaVu 2.37 fonts into {DEST_DIR}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
