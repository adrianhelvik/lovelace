"""Writes crate.glb: a box that is 2 wide, 1 high and 0.5 deep, away from the
origin. Its left half is red and its right half blue. The clip `Rise` lifts it
by 1 in 2 seconds, and `Tip` turns it a quarter around z in 1 second."""
import json, pathlib, struct, zlib


def png(width, rows):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    raw = b"".join(b"\0" + bytes(row) for row in rows)
    head = struct.pack(">IIBBBBB", width, len(rows), 8, 2, 0, 0, 0)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head)
            + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))


positions, normals, uvs, order = [], [], [], []
for axis in range(3):
    for side in (-1, 1):
        base = len(positions)
        for a, b in ((-1, -1), (1, -1), (1, 1), (-1, 1)):
            p = [0, 0, 0]
            p[axis], p[(axis + 1) % 3], p[(axis + 2) % 3] = side, a, b
            positions.append([p[0], p[1] * 0.5, p[2] * 0.25])
            normals.append([side if i == axis else 0 for i in range(3)])
            uvs.append([(p[0] + 1) / 2, (1 - p[1]) / 2])
        order += [base + i for i in ((0, 1, 2, 0, 2, 3) if side > 0 else (0, 2, 1, 0, 3, 2))]

FLOAT, SHORT = 5126, 5123
data, views, accessors = b"", [], []


def add(raw):
    global data
    views.append({"buffer": 0, "byteOffset": len(data), "byteLength": len(raw)})
    data += raw + b"\0" * (-len(raw) % 4)
    return len(views) - 1


def numbers(rows, kind, form=FLOAT):
    flat = [v for row in rows for v in row]
    letter = "f" if form == FLOAT else "H"
    view = add(struct.pack(f"<{len(flat)}{letter}", *flat))
    accessors.append({"bufferView": view, "componentType": form, "count": len(rows), "type": kind,
                      "min": [min(c) for c in zip(*rows)], "max": [max(c) for c in zip(*rows)]})
    return len(accessors) - 1


half = 0.5 ** 0.5
corner = numbers(positions, "VEC3")
document = {
    "asset": {"version": "2.0"},
    "scene": 0,
    "scenes": [{"nodes": [0]}],
    "nodes": [{"mesh": 0, "translation": [5, 3, -1]}],
    "meshes": [{"primitives": [{
        "attributes": {"POSITION": corner, "NORMAL": numbers(normals, "VEC3"),
                       "TEXCOORD_0": numbers(uvs, "VEC2")},
        "indices": numbers([[i] for i in order], "SCALAR", SHORT), "material": 0}]}],
    "materials": [{"pbrMetallicRoughness": {
        "baseColorTexture": {"index": 0}, "metallicFactor": 0, "roughnessFactor": 0.9}}],
    "textures": [{"source": 0}],
    "images": [{"mimeType": "image/png",
                "bufferView": add(png(4, [[220, 20, 20] * 2 + [20, 20, 220] * 2] * 2))}],
    "animations": [
        {"name": "Rise",
         "samplers": [{"input": numbers([[0], [2]], "SCALAR"),
                       "output": numbers([[5, 3, -1], [5, 4, -1]], "VEC3")}],
         "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}]},
        {"name": "Tip",
         "samplers": [{"input": numbers([[0], [1]], "SCALAR"),
                       "output": numbers([[0, 0, 0, 1], [0, 0, half, half]], "VEC4")}],
         "channels": [{"sampler": 0, "target": {"node": 0, "path": "rotation"}}]},
    ],
}
document |= {"accessors": accessors, "bufferViews": views, "buffers": [{"byteLength": len(data)}]}
text = json.dumps(document, separators=(",", ":")).encode()
text += b" " * (-len(text) % 4)
glb = (struct.pack("<4sII", b"glTF", 2, 28 + len(text) + len(data))
       + struct.pack("<I4s", len(text), b"JSON") + text
       + struct.pack("<I4s", len(data), b"BIN\0") + data)
pathlib.Path(__file__).with_name("crate.glb").write_bytes(glb)
