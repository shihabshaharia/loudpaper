#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

"""Makes the app's icon files from the drawings in crates/app/icon/loudpaper: Loudpaper.icns, and menubar.alpha for the
menu bar. Needs Pillow, Google Chrome to draw the SVGs, and iconutil from macOS. Run it only when a drawing changes: what
it makes is kept in the repo."""

import pathlib
import subprocess
import tempfile

from PIL import Image

ICON = pathlib.Path(__file__).resolve().parent.parent / "crates/app/icon"
CHROME = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"


def drawn(name: str, size: int, folder: pathlib.Path) -> Image.Image:
    page, picture = folder / "page.html", folder / "page.png"
    source = (ICON / "loudpaper" / f"{name}.svg").as_uri()
    page.write_text(f'<body style="margin:0"><img src="{source}" style="display:block;width:{size}px;height:{size}px">')
    # Chrome's window has a least size: it's made big, and the corner is cut out
    flags = ["--headless=new", "--disable-gpu", "--hide-scrollbars", "--default-background-color=00000000"]
    flags += [f"--user-data-dir={folder}/chrome", "--force-device-scale-factor=1", "--window-size=1024,1024"]
    subprocess.run([CHROME, *flags, f"--screenshot={picture}", page.as_uri()], check=True, capture_output=True)
    return Image.open(picture).convert("RGBA").crop((0, 0, size, size))


with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as temporary:
    folder = pathlib.Path(temporary)
    iconset = folder / "Loudpaper.iconset"
    iconset.mkdir()
    at = {size: drawn("icon-small" if size <= 32 else "icon", size, folder) for size in (16, 32, 64, 128, 256, 512, 1024)}
    for size in (16, 32, 128, 256, 512):
        at[size].save(iconset / f"icon_{size}x{size}.png")
        at[size * 2].save(iconset / f"icon_{size}x{size}@2x.png")
    subprocess.run(["iconutil", "-c", "icns", "-o", str(ICON / "Loudpaper.icns"), str(iconset)], check=True)
    (ICON / "menubar.alpha").write_bytes(drawn("menubar", 36, folder).getchannel("A").tobytes())
