#!/usr/bin/env python3
"""Packs gvnix for the Microsoft Store, without Windows and without signing (the Store signs).

    package.py VERSION DIR ICO OUT.msix --identity NAME --publisher CN=… --publisher-name NAME

DIR has gvnix.exe, gvnix-tray.exe and LICENSE.txt; ICO has pictures of 44, 50 and 150
pixels. The three names are those that Partner Center shows under "Product identity".

An .msix is a .zip with a list of the SHA-256 of every 64 KiB (AppxBlockMap.xml), and each such
block can be unpacked by itself.
"""
import argparse, base64, hashlib, pathlib, re, struct, sys, zlib
from xml.sax.saxutils import escape, quoteattr

BLOCK = 65536
HERE = pathlib.Path(__file__).parent


def store_version(v):
    """The Store takes no version that starts with 0, and keeps the fourth number: 0.1.2 is 1.1.2.0."""
    m = re.fullmatch(r"(\d+)\.(\d+)\.(\d+)", v)
    if not m:
        sys.exit(f"package.py: {v}: the Store takes released versions only, as 1.2.3")
    a, b, c = map(int, m.groups())
    return f"{a + 1}.{b}.{c}.0"


def png(width, bgra):
    """A picture of an .ico (from the bottom line up, blue first) as a .png."""
    row = width * 4
    lines = b""
    for y in range(len(bgra) // row - 1, -1, -1):
        line = bytearray(bgra[y * row : (y + 1) * row])
        line[0::4], line[2::4] = line[2::4], line[0::4]
        lines += b"\0" + line

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    head = struct.pack(">IIBBBBB", width, width, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(lines, 9)) + chunk(b"IEND", b"")


def pictures(ico):
    out = {}
    for n in range(struct.unpack_from("<H", ico, 4)[0]):
        at = struct.unpack_from("<I", ico, 6 + 16 * n + 12)[0]
        width = struct.unpack_from("<I", ico, at + 4)[0]
        out[width] = png(width, ico[at + 40 : at + 40 + width * width * 4])
    return out


def pack(files, out):
    """`files`: (name with /, bytes). Writes the package with its block map and content types."""
    body, index, blocks = bytearray(), bytearray(), []

    def add(name, data, listed=True):
        z, sizes, packed = zlib.compressobj(9, zlib.DEFLATED, -15), [], b""
        for i in range(0, len(data), BLOCK):
            # a full flush: the next block needs nothing of this one
            b = z.compress(data[i : i + BLOCK]) + z.flush(zlib.Z_FULL_FLUSH)
            sizes.append(len(b))
            packed += b
        packed += z.flush(zlib.Z_FINISH)
        n = name.encode()
        # version 2.0, deflate, 1980-01-01 so that the same files give the same package
        common = struct.pack("<HHHHHIIIHH", 20, 0, 8, 0, 33, zlib.crc32(data), len(packed), len(data), len(n), 0)
        at = len(body)
        body.extend(b"PK\3\4" + common + n + packed)
        index.extend(b"PK\1\2" + struct.pack("<H", 20) + common + struct.pack("<HHHII", 0, 0, 0, 0, at) + n)
        if listed:
            hashes = (base64.b64encode(hashlib.sha256(data[i : i + BLOCK]).digest()).decode() for i in range(0, len(data), BLOCK))
            blocks.append(
                f'<File Name={quoteattr(name.replace("/", chr(92)))} Size="{len(data)}" LfhSize="{30 + len(n)}">'
                + "".join(f'<Block Hash="{h}" Size="{s}"/>' for h, s in zip(hashes, sizes))
                + "</File>"
            )
        return 1

    count = sum(add(n, d) for n, d in files)
    xml = '<?xml version="1.0" encoding="UTF-8" standalone="no"?>\n'
    blockmap = (
        xml + '<BlockMap xmlns="http://schemas.microsoft.com/appx/2010/blockmap" '
        'HashMethod="http://www.w3.org/2001/04/xmlenc#sha256">' + "".join(blocks) + "</BlockMap>"
    )
    count += add("AppxBlockMap.xml", blockmap.encode(), False)
    kinds = {
        "exe": "application/x-msdownload",
        "png": "image/png",
        "txt": "text/plain",
        "xml": "application/vnd.ms-appx.manifest+xml",
    }
    types = (
        xml + '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
        + "".join(f'<Default Extension="{e}" ContentType="{t}"/>' for e, t in kinds.items())
        + '<Override PartName="/AppxBlockMap.xml" ContentType="application/vnd.ms-appx.blockmap+xml"/></Types>'
    )
    count += add("[Content_Types].xml", types.encode(), False)
    end = b"PK\5\6" + struct.pack("<HHHHIIH", 0, 0, count, count, len(index), len(body), 0)
    out.write_bytes(bytes(body + index) + end)


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("version")
    p.add_argument("dir", type=pathlib.Path)
    p.add_argument("ico", type=pathlib.Path)
    p.add_argument("out", type=pathlib.Path)
    for o in ("identity", "publisher", "publisher-name"):
        p.add_argument("--" + o, required=True)
    a = p.parse_args()
    manifest = (HERE / "AppxManifest.xml").read_text()
    for name, value in {
        "@IDENTITY@": a.identity,
        "@PUBLISHER@": a.publisher,
        "@PUBLISHER_NAME@": a.publisher_name,
        "@VERSION@": store_version(a.version),
    }.items():
        manifest = manifest.replace(name, escape(value, {'"': "&quot;"}))
    drawn = pictures(a.ico.read_bytes())
    files = [(n, (a.dir / n).read_bytes()) for n in ("gvnix.exe", "gvnix-tray.exe", "LICENSE.txt")]
    files += [
        ("Assets/StoreLogo.png", drawn[50]),
        ("Assets/Square44x44Logo.png", drawn[44]),
        ("Assets/Square150x150Logo.png", drawn[150]),
        ("AppxManifest.xml", manifest.encode()),
    ]
    pack(files, a.out)
    print(a.out)


if __name__ == "__main__":
    main()
