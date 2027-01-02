#!/usr/bin/env python3
"""Show changed pixels (HEAD vs. working tree) in red for each changed image, one at a time."""

import subprocess
import sys
import tempfile
from pathlib import Path

IMAGE_SUFFIXES = {".png", ".jpg", ".jpeg", ".gif", ".webp"}
SCRIPT_DIR = Path(__file__).resolve().parent


def git(*args: str) -> bytes:
    return subprocess.run(
        ["git", *args], cwd=SCRIPT_DIR, check=True, stdout=subprocess.PIPE
    ).stdout


def main() -> None:
    root = Path(git("rev-parse", "--show-toplevel").decode().rstrip("\n"))
    status = git("status", "--porcelain", "-z", "--no-renames", "-uall", "--", ".")
    changed = [
        path
        for entry in status.decode().split("\0")
        if entry and Path(path := entry[3:]).suffix.lower() in IMAGE_SUFFIXES
    ]
    if not changed:
        print("No changed images.")
        return

    with tempfile.TemporaryDirectory(prefix="image-diffs-") as tmp:
        for index, path in enumerate(changed, 1):
            new = root / path
            old = Path(tmp) / f"HEAD-{new.name}"
            in_head = bool(git("ls-tree", "--full-tree", "HEAD", "--", path))
            if in_head:
                old.write_bytes(git("show", f"HEAD:{path}"))

            if in_head and new.exists():
                label, shown = "modified", Path(tmp) / f"diff-{new.stem}.png"
                compare = ["magick", "compare", "-highlight-color", "red"]
                result = subprocess.run(
                    [*compare, str(old), str(new), str(shown)], stderr=subprocess.PIPE
                )
                # compare exits with 1 when the images differ, and prints a metric to stderr
                if result.returncode > 1:
                    sys.exit(result.stderr.decode())
            elif new.exists():
                label, shown = "new", new
            elif in_head:
                label, shown = "deleted", old
            else:
                continue

            print(f"[{index}/{len(changed)}] {path} ({label}) - press q to continue")
            subprocess.run(["magick", "display", "-title", path, str(shown)], check=True)


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        pass
