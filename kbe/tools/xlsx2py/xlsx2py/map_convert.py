"""Convert zero-based blocked cells to inclusive rectangles or Nex orthogonal Tile assets."""

import struct
import xml.etree.ElementTree as ET
import zlib
from itertools import groupby

GROUND_GID = 2
WATER_GID = 10


def merge_rectangles(points):
    """按行合并连续列，相邻行的列区间完全相同时再纵向合并。"""
    rectangles = []
    previous = {}
    for row, group in groupby(sorted((z, x) for x, z in points), key=lambda p: p[0]):
        active = {}
        for _, run in groupby(enumerate(x for z, x in group), key=lambda p: p[1] - p[0]):
            cols = [x for _, x in run]
            span = cols[0], cols[-1]
            rect = previous.get(span)
            if rect is None or rect[3] != row - 1:
                rect = [*span, row, row]
                rectangles.append(rect)
            else:
                rect[3] = row
            active[span] = rect
        previous = active
    return rectangles


def tile_map(columns, rows, blocked, tileset_file):
    if columns <= 0 or rows <= 0 or any(not 0 <= x < columns or not 0 <= y < rows for x, y in blocked):
        raise ValueError("Invalid Tile dimensions or blocked cell")

    size = {"width": str(columns), "height": str(rows)}
    tile_size = {"tilewidth": "1", "tileheight": "1"}
    root = ET.Element("map", version="1.0", orientation="orthogonal", **size, **tile_size)
    tileset = ET.SubElement(root, "tileset", firstgid="1", name="ground", **tile_size)
    ET.SubElement(tileset, "image", source=tileset_file, width=str(WATER_GID), height="1")
    layer = ET.SubElement(root, "layer", name="layer0", **size)
    data = ET.SubElement(layer, "data", encoding="csv")
    data.text = ",".join(str(WATER_GID if (col, row) in blocked else GROUND_GID) for row in range(rows) for col in range(columns))
    return ET.tostring(root, encoding="utf-8", xml_declaration=True)


def tileset_png():
    """生成 TMX 引用的单行灰度图块，与 TMX 放在同一目录。"""

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    header = struct.pack(">IIBBBBB", WATER_GID, 1, 8, 0, 0, 0, 0)
    row = bytes([0] + [i * 25 for i in range(WATER_GID)])
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(row)) + chunk(b"IEND", b"")
