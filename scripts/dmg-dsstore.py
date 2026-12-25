#!/usr/bin/env python3
"""Writes the .DS_Store that lays out the disk image's window: its size, the icons' places and the
background picture. Finder reads it when the image is opened. scripts/package.sh puts it at the top
of the staging folder, so no mounted volume, Finder or AppleScript is needed to make it.

    dmg-dsstore.py <volume name> <picture, from the top of the volume> <output>

The picture is found by an alias, which holds the volume's name, so the file is made again for every
version ("Track <version>"). It is named only by that alias: from macOS 26.2 on, a `pBBk` bookmark
beside it leaves the background blank (https://github.com/dmgbuild/dmgbuild/issues/273).

Standard library only, and it runs on the Python 3.9 of Xcode's command line tools.
"""
import plistlib
import struct
import sys

# The window with its title bar (points). The picture (scripts/dmg-background.py) is a little taller
# than what is left under the title bar, whose height differs between macOS versions.
WINDOW = (200, 160, 640, 428)
ICON_SIZE = 128
TEXT_SIZE = 13
# Centres of the icons, from the top left under the title bar.
ICONS = {"Track.app": (176, 184), "Applications": (464, 184)}


def alias(volume, path):
    """An alias record (version 2) for the file at `path` on `volume`. File ids and dates are not
    known before the image exists; they stay zero and Finder goes by the volume's name and the path."""
    folder, name = path.split("/")[-2:]
    out = struct.pack(
        ">h28pI2shI64pII4s4shhI2s10s",
        0, volume.encode(), 0, b"H+", 5, 0, name.encode(), 0, 0, b"", b"", -1, -1, 0xD02, b"", b"",
    )

    def tag(number, value):
        return struct.pack(">hh", number, len(value)) + value + b"\0" * (len(value) & 1)

    def utf16(text):
        return struct.pack(">h", len(text)) + text.encode("utf-16-be")

    out += tag(0, folder.encode())
    out += tag(16, bytes(8)) + tag(17, bytes(8))  # creation dates of the volume and the file
    out += tag(14, utf16(name)) + tag(15, utf16(volume))
    out += tag(18, f"/{path}".encode()) + tag(19, f"/Volumes/{volume}".encode())
    out += struct.pack(">hh", -1, 0)
    return struct.pack(">4shh", b"", len(out) + 8, 2) + out


def records(volume, picture):
    """(file name, code, type, value) of every record, in the order the file keeps them."""
    x, y, w, h = WINDOW
    window = {
        "ContainerShowSidebar": False,
        "PreviewPaneVisibility": False,
        "ShowPathbar": False,
        "ShowSidebar": False,
        "ShowStatusBar": False,
        "ShowTabView": False,
        "ShowToolbar": False,
        "SidebarWidth": 0,
        "WindowBounds": f"{{{{{x}, {y}}}, {{{w}, {h}}}}}",
    }
    icons = {
        "arrangeBy": "none",
        "backgroundColorBlue": 1.0,
        "backgroundColorGreen": 1.0,
        "backgroundColorRed": 1.0,
        "backgroundImageAlias": alias(volume, picture),
        "backgroundType": 2,  # a picture
        "gridOffsetX": 0.0,
        "gridOffsetY": 0.0,
        "gridSpacing": 100.0,
        "iconSize": float(ICON_SIZE),
        "labelOnBottom": True,
        "scrollPositionX": 0.0,
        "scrollPositionY": 0.0,
        "showIconPreview": False,
        "showItemInfo": False,
        "textSize": float(TEXT_SIZE),
        "viewOptionsVersion": 1,
    }

    def blob(data):
        return struct.pack(">I", len(data)) + data

    out = [
        (".", b"bwsp", b"blob", blob(plistlib.dumps(window, fmt=plistlib.FMT_BINARY))),
        (".", b"icvl", b"type", b"icnv"),  # shown as icons
        (".", b"icvp", b"blob", blob(plistlib.dumps(icons, fmt=plistlib.FMT_BINARY))),
        (".", b"vSrn", b"long", struct.pack(">I", 1)),
    ]
    out += [(name, b"Iloc", b"blob", blob(struct.pack(">IIII", *at, 0xFFFFFFFF, 0xFFFF0000))) for name, at in ICONS.items()]
    return sorted(out, key=lambda r: (r[0].lower(), r[1]))


def store(entries):
    """The file: a "buddy" allocator holding one B-tree, here a single leaf. An address is a block's
    offset (its size in bytes, a power of two, apart from its own) with that power in the low 5 bits;
    offsets count from byte 4."""
    leaf = struct.pack(">II", 0, len(entries))
    for name, code, kind, value in entries:
        leaf += struct.pack(">I", len(name)) + name.encode("utf-16-be") + code + kind + value
    if len(leaf) > 4096:
        raise SystemExit("dmg-dsstore.py: too many records for one block")

    header, tree, root, node = (0, 5), (32, 5), (2048, 11), (8192, 13)
    used = {header, tree, root, node}
    # Every power of two from 32 up is one block at the offset of its own size, except the first
    # 32 bytes (the header) and those used above.
    free = [[] if width < 5 or width > 30 or (1 << width, width) in used else [1 << width] for width in range(32)]

    blocks = [offset | width for offset, width in (root, tree, node)]
    directory = struct.pack(">II", len(blocks), 0) + struct.pack(">256I", *blocks, *[0] * (256 - len(blocks)))
    directory += struct.pack(">IB4sI", 1, 4, b"DSDB", 1)
    directory += b"".join(struct.pack(f">I{len(f)}I", len(f), *f) for f in free)

    out = bytearray(4 + 16384)
    # The last 16 bytes have no known meaning; these are the ones the ds_store library writes.
    unknown = bytes.fromhex("0000100c000000870000200b00000000")
    struct.pack_into(">I4sIII16s", out, 0, 1, b"Bud1", root[0], 1 << root[1], root[0], unknown)
    # The tree: its only node is block 2, no levels above it, one node of 4096 bytes.
    struct.pack_into(">5I", out, 4 + tree[0], 2, 0, len(entries), 1, 4096)
    out[4 + root[0] : 4 + root[0] + len(directory)] = directory
    out[4 + node[0] : 4 + node[0] + len(leaf)] = leaf
    return bytes(out)


if __name__ == "__main__":
    if len(sys.argv) != 4:
        raise SystemExit(__doc__)
    volume, picture, output = sys.argv[1:]
    with open(output, "wb") as f:
        f.write(store(records(volume, picture)))
