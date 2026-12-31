#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

"""Writes the .DS_Store that makes an installer's disk open as a drag-and-drop window: its size, icons and picture.
    layout.py /Volumes/Name App.app
Written here, as Finder (macOS 27) forgets the icon size and picture a script gives it. Needs only Python and macOS."""

import ctypes
import plistlib
import struct
import sys

WIDTH, HEIGHT, TITLE = 660, 420, 32
ICON, APP, APPLICATIONS = 128, (180, 172), (480, 172)


def alias(path: str) -> bytes:
    """The kind of link Finder keeps to a window's picture."""
    cs = ctypes.CDLL("/System/Library/Frameworks/CoreServices.framework/CoreServices")
    ref, handle = (ctypes.c_ubyte * 80)(), ctypes.c_void_p()
    cs.GetHandleSize.argtypes, cs.GetHandleSize.restype = [ctypes.c_void_p], ctypes.c_long
    if cs.FSPathMakeRef(path.encode(), ref, None) or cs.FSNewAlias(None, ref, ctypes.byref(handle)):
        sys.exit(f"no link to {path}")
    size = cs.GetHandleSize(handle)
    return ctypes.string_at(ctypes.cast(handle, ctypes.POINTER(ctypes.c_void_p))[0], size)


def record(name: str, code: bytes, kind: bytes, value: bytes) -> bytes:
    if kind == b"blob":
        value = struct.pack(">I", len(value)) + value
    return struct.pack(">I", len(name)) + name.encode("utf-16-be") + code + kind + value


def store(records: list[bytes]) -> bytes:
    """One page of records in the file's own format: a header, the list of its blocks, and what's free around them."""
    leaf = struct.pack(">II", 0, len(records)) + b"".join(records)
    assert len(leaf) <= 4096, "too much for one page"
    tree = struct.pack(">5I", 2, 0, len(records), 1, 4096)
    blocks = [0x800 | 11, 0x20 | 5, 0x1000 | 12]  # where each block is, and its size as a power of two
    listed = struct.pack(">II", len(blocks), 0) + struct.pack(">256I", *blocks, *[0] * 253)
    listed += struct.pack(">IB4sI", 1, 4, b"DSDB", 1)
    for power in range(32):
        free = power in range(6, 11) or power in range(13, 31)
        listed += struct.pack(">II", 1, 1 << power) if free else struct.pack(">I", 0)
    space = bytearray(0x2000)
    space[0:20] = struct.pack(">4sIII4x", b"Bud1", 0x800, 0x800, 0x800)
    space[0x20 : 0x20 + len(tree)] = tree
    space[0x800 : 0x800 + len(listed)] = listed
    space[0x1000 : 0x1000 + len(leaf)] = leaf
    return struct.pack(">I", 1) + bytes(space)


volume, app = sys.argv[1:]
window = {
    "WindowBounds": f"{{{{240, 260}}, {{{WIDTH}, {HEIGHT + TITLE}}}}}",
    "ShowSidebar": False, "ShowToolbar": False, "ShowStatusBar": False, "ShowPathbar": False, "ShowTabView": False,
    "ContainerShowSidebar": False, "PreviewPaneVisibility": False, "SidebarWidth": 0,
}
icons = {
    "viewOptionsVersion": 1, "arrangeBy": "none", "iconSize": float(ICON), "textSize": 14.0, "labelOnBottom": True,
    "gridSpacing": 100.0, "gridOffsetX": 0.0, "gridOffsetY": 0.0, "showIconPreview": False, "showItemInfo": False,
    "scrollPositionX": 0.0, "scrollPositionY": 0.0, "backgroundType": 2,
    "backgroundColorRed": 1.0, "backgroundColorGreen": 1.0, "backgroundColorBlue": 1.0,
    "backgroundImageAlias": alias(f"{volume}/.background/background.tiff"),
}
place = lambda at: struct.pack(">IIIHH", *at, 0xFFFFFFFF, 0xFFFF, 0)
packed = lambda of: plistlib.dumps(of, fmt=plistlib.FMT_BINARY)
spots = sorted([("Applications", APPLICATIONS), (app, APP)], key=lambda spot: spot[0].lower())
made = store(
    [
        record(".", b"bwsp", b"blob", packed(window)),
        record(".", b"icvp", b"blob", packed(icons)),
        record(".", b"vSrn", b"long", struct.pack(">I", 1)),
        *[record(name, b"Iloc", b"blob", place(at)) for name, at in spots],
    ]
)
with open(f"{volume}/.DS_Store", "wb") as file:
    file.write(made)
