#!/usr/bin/env python3
"""Bandingkan dua PNG sama ukuran dan skor kemiripan per wilayah UI chat.

Wilayah (koordinat golden 1440x900; diskalakan proporsional bila ukuran
lain, dengan peringatan):
  rail     x 0-64,     y 0-900
  sidebar  x 64-476,   y 0-900
  header   x 476-1440, y 0-64
  kanvas   x 476-1440, y 64-832
  composer x 476-1440, y 832-900

Metrik per wilayah + keseluruhan:
  mae          rata-rata selisih absolut per kanal RGB (0-255)
  similarity   100 * (1 - mae/255) persen
  exact_pct    persen piksel identik persis
  within_pct   persen piksel dengan selisih kanal maks <= toleransi

Memakai Pillow bila tersedia; bila tidak, decoder PNG stdlib bawaan
(8/16-bit, non-interlaced, color type 0/2/3/4/6). Kanal alpha diabaikan
(RGB dibandingkan apa adanya).

Contoh:
  python scripts/visual_diff.py docs/golden/03_chat_grup_demo.png shots/03.png
  python scripts/visual_diff.py docs/golden/03_chat_grup_demo.png shots/03.png --json shots/03.diff.json
"""

from __future__ import annotations

import argparse
import json
import struct
import sys
import zlib
from pathlib import Path

BASE_W, BASE_H = 1440, 900
REGIONS = [
    ("rail", 0, 0, 64, 900),
    ("sidebar", 64, 0, 476, 900),
    ("header", 476, 0, 1440, 64),
    ("kanvas", 476, 64, 1440, 832),
    ("composer", 476, 832, 1440, 900),
]


# ---------------------------------------------------------------- PNG stdlib
def _paeth(a: int, b: int, c: int) -> int:
    p = a + b - c
    pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    return b if pb <= pc else c


def read_png_stdlib(path: Path) -> tuple[int, int, bytes]:
    """Baca PNG jadi (width, height, RGB bytes). Raise ValueError bila tak didukung."""
    data = path.read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError(f"{path}: bukan file PNG")
    pos = 8
    width = height = bit_depth = color_type = interlace = None
    palette: bytes = b""
    idat = bytearray()
    while pos + 8 <= len(data):
        (length,) = struct.unpack(">I", data[pos : pos + 4])
        chunk_type = data[pos + 4 : pos + 8]
        chunk = data[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if chunk_type == b"IHDR":
            width, height, bit_depth, color_type, _comp, _filt, interlace = struct.unpack(
                ">IIBBBBB", chunk
            )
        elif chunk_type == b"PLTE":
            palette = chunk
        elif chunk_type == b"IDAT":
            idat.extend(chunk)
        elif chunk_type == b"IEND":
            break
    if width is None or not idat:
        raise ValueError(f"{path}: PNG rusak (IHDR/IDAT tidak ditemukan)")
    if interlace:
        raise ValueError(
            f"{path}: PNG interlaced (Adam7) tidak didukung decoder stdlib; "
            "pasang Pillow (pip install Pillow) atau simpan ulang non-interlaced"
        )
    if bit_depth not in (8, 16):
        raise ValueError(
            f"{path}: bit depth {bit_depth} tidak didukung decoder stdlib; pasang Pillow"
        )
    channels = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}.get(color_type)
    if channels is None:
        raise ValueError(f"{path}: color type {color_type} tidak dikenal")

    bytes_per_sample = bit_depth // 8
    bpp = channels * bytes_per_sample  # byte per piksel untuk filter
    stride = width * bpp
    raw = zlib.decompress(bytes(idat))
    if len(raw) < height * (stride + 1):
        raise ValueError(f"{path}: data piksel terpotong")

    rows: list[bytearray] = []
    prev = bytearray(stride)
    offset = 0
    for _y in range(height):
        filter_type = raw[offset]
        line = bytearray(raw[offset + 1 : offset + 1 + stride])
        offset += 1 + stride
        if filter_type == 0:
            pass
        elif filter_type == 1:  # Sub
            for i in range(bpp, stride):
                line[i] = (line[i] + line[i - bpp]) & 0xFF
        elif filter_type == 2:  # Up
            for i in range(stride):
                line[i] = (line[i] + prev[i]) & 0xFF
        elif filter_type == 3:  # Average
            for i in range(stride):
                left = line[i - bpp] if i >= bpp else 0
                line[i] = (line[i] + (left + prev[i]) // 2) & 0xFF
        elif filter_type == 4:  # Paeth
            for i in range(stride):
                left = line[i - bpp] if i >= bpp else 0
                upper_left = prev[i - bpp] if i >= bpp else 0
                line[i] = (line[i] + _paeth(left, prev[i], upper_left)) & 0xFF
        else:
            raise ValueError(f"{path}: filter PNG {filter_type} tidak dikenal")
        rows.append(line)
        prev = line

    # Konversi ke RGB 8-bit.
    rgb = bytearray(width * height * 3)
    out = 0
    step = bpp
    for line in rows:
        for x in range(width):
            i = x * step
            if color_type == 3:  # palet
                idx = line[i] * 3
                rgb[out : out + 3] = palette[idx : idx + 3].ljust(3, b"\x00")
            elif color_type == 0:  # grayscale
                g = line[i]
                rgb[out] = rgb[out + 1] = rgb[out + 2] = g
            elif color_type == 4:  # grayscale + alpha
                g = line[i]
                rgb[out] = rgb[out + 1] = rgb[out + 2] = g
            else:  # RGB / RGBA (ambil byte tinggi bila 16-bit)
                rgb[out] = line[i]
                rgb[out + 1] = line[i + bytes_per_sample]
                rgb[out + 2] = line[i + 2 * bytes_per_sample]
            out += 3
    return width, height, bytes(rgb)


def read_png(path: Path) -> tuple[int, int, bytes, str]:
    try:
        from PIL import Image
    except ImportError:
        width, height, rgb = read_png_stdlib(path)
        return width, height, rgb, "stdlib"
    with Image.open(path) as img:
        rgb_img = img.convert("RGB")
        return rgb_img.width, rgb_img.height, rgb_img.tobytes(), "Pillow"


# ------------------------------------------------------------------- metrik
def region_metrics(
    a: bytes, b: bytes, width: int, x0: int, y0: int, x1: int, y1: int, tolerance: int
) -> dict:
    pixels = (x1 - x0) * (y1 - y0)
    total_abs = 0
    exact = 0
    within = 0
    for y in range(y0, y1):
        row = (y * width + x0) * 3
        for i in range(row, row + (x1 - x0) * 3, 3):
            dr = abs(a[i] - b[i])
            dg = abs(a[i + 1] - b[i + 1])
            db = abs(a[i + 2] - b[i + 2])
            total_abs += dr + dg + db
            worst = dr if dr >= dg and dr >= db else (dg if dg >= db else db)
            if worst == 0:
                exact += 1
            if worst <= tolerance:
                within += 1
    mae = total_abs / (pixels * 3) if pixels else 0.0
    return {
        "pixels": pixels,
        "mae": round(mae, 3),
        "similarity_pct": round(100.0 * (1.0 - mae / 255.0), 3),
        "exact_pct": round(100.0 * exact / pixels, 3) if pixels else 100.0,
        "within_pct": round(100.0 * within / pixels, 3) if pixels else 100.0,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("reference", help="PNG referensi (golden FigCraft)")
    parser.add_argument("actual", help="PNG hasil screenshot aplikasi")
    parser.add_argument("--json", metavar="PATH", help="tulis hasil juga sebagai JSON")
    parser.add_argument(
        "--tolerance",
        type=int,
        default=8,
        help="toleransi selisih kanal maks untuk within_pct (default 8)",
    )
    args = parser.parse_args(argv)

    ref_path, act_path = Path(args.reference), Path(args.actual)
    for path in (ref_path, act_path):
        if not path.is_file():
            print(f"file tidak ditemukan: {path}", file=sys.stderr)
            return 2
    try:
        rw, rh, ref_rgb, ref_reader = read_png(ref_path)
        aw, ah, act_rgb, act_reader = read_png(act_path)
    except (ValueError, OSError) as err:
        print(f"gagal membaca PNG: {err}", file=sys.stderr)
        return 2

    if (rw, rh) != (aw, ah):
        print(
            f"ukuran berbeda: referensi {rw}x{rh} vs aktual {aw}x{ah}. "
            "Screenshot harus persis seukuran golden "
            "(--window=1440x900 dan scaling layar 100%).",
            file=sys.stderr,
        )
        return 2

    width, height = rw, rh
    scaled = (width, height) != (BASE_W, BASE_H)
    if scaled:
        print(
            f"peringatan: ukuran {width}x{height} != {BASE_W}x{BASE_H}; "
            "wilayah diskalakan proporsional",
            file=sys.stderr,
        )

    def scale_x(x: int) -> int:
        return round(x * width / BASE_W)

    def scale_y(y: int) -> int:
        return round(y * height / BASE_H)

    results: dict[str, dict] = {}
    for name, x0, y0, x1, y1 in REGIONS:
        results[name] = region_metrics(
            ref_rgb, act_rgb, width,
            scale_x(x0), scale_y(y0), scale_x(x1), scale_y(y1),
            args.tolerance,
        )
    results["keseluruhan"] = region_metrics(
        ref_rgb, act_rgb, width, 0, 0, width, height, args.tolerance
    )

    print(f"referensi : {ref_path} ({width}x{height}, dibaca via {ref_reader})")
    print(f"aktual    : {act_path} ({width}x{height}, dibaca via {act_reader})")
    print(f"toleransi : selisih kanal maks <= {args.tolerance}")
    print()
    header = f"{'wilayah':<14}{'similarity%':>12}{'MAE':>9}{'exact%':>10}{'within%':>10}"
    print(header)
    print("-" * len(header))
    for name, m in results.items():
        print(
            f"{name:<14}{m['similarity_pct']:>12.3f}{m['mae']:>9.3f}"
            f"{m['exact_pct']:>10.3f}{m['within_pct']:>10.3f}"
        )

    if args.json:
        payload = {
            "reference": str(ref_path),
            "actual": str(act_path),
            "width": width,
            "height": height,
            "tolerance": args.tolerance,
            "regions_scaled": scaled,
            "regions": results,
        }
        out = Path(args.json)
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
        print(f"\nJSON: {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
