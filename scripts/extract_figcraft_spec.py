#!/usr/bin/env python3
"""Ekstrak spesifikasi layar chat dari file desain FigCraft (.figcraft).

File .figcraft adalah ZIP berisi document.json dengan struktur:
  nodes: dict id -> node {name, type, transform[4]=x, transform[5]=y
  (relatif parent), width, height, characters, style{font_family,
  font_size, font_style}, fills[{color{r,g,b,a}}], children[id, ...]}

Skrip ini mengekstrak layar 02/03/12 ke docs/ui-spec/chat-02.json,
chat-03.json, chat-12.json: daftar node datar (DFS) dengan rect absolut
relatif layar, teks, font, dan fill hex. Stdlib saja.

Contoh:
  python scripts/extract_figcraft_spec.py Design/whatsapp-web-ui.figcraft
  python scripts/extract_figcraft_spec.py Design/whatsapp-web-ui.figcraft --out-dir docs/ui-spec
"""

from __future__ import annotations

import argparse
import json
import sys
import zipfile
from pathlib import Path

# Layar target: nomor layar -> (id node root, x, y) di kanvas FigCraft.
# Semua layar berukuran 1440x900. Id dipakai sebagai kunci utama; x/y
# hanya untuk verifikasi/ pesan diagnostik bila id tidak ditemukan.
SCREENS = {
    "02": {"root_id": "1228", "x": 1520, "y": 0},
    "03": {"root_id": "963", "x": 3040, "y": 0},
    "12": {"root_id": "2377", "x": 7600, "y": 1020},
}
SCREEN_W = 1440
SCREEN_H = 900


def load_document(figcraft_path: Path) -> dict:
    if not figcraft_path.is_file():
        raise SystemExit(f"file tidak ditemukan: {figcraft_path}")
    with zipfile.ZipFile(figcraft_path) as zf:
        names = zf.namelist()
        doc_name = next(
            (n for n in names if n == "document.json" or n.endswith("/document.json")),
            None,
        )
        if doc_name is None:
            raise SystemExit(
                f"document.json tidak ada di {figcraft_path}; isi ZIP: {names}"
            )
        return json.loads(zf.read(doc_name).decode("utf-8"))


def normalize_nodes(document: dict) -> dict[str, dict]:
    """nodes bisa dict id->node atau list node ber-id; samakan jadi dict str->node."""
    raw = document.get("nodes")
    if raw is None:
        # Beberapa ekspor menaruh nodes di bawah kunci lain; cari yang masuk akal.
        for key in ("document", "root", "canvas"):
            inner = document.get(key)
            if isinstance(inner, dict) and "nodes" in inner:
                raw = inner["nodes"]
                break
    if isinstance(raw, dict):
        return {str(k): v for k, v in raw.items() if isinstance(v, dict)}
    if isinstance(raw, list):
        return {
            str(n["id"]): n
            for n in raw
            if isinstance(n, dict) and n.get("id") is not None
        }
    raise SystemExit("struktur document.json tidak dikenal: kunci 'nodes' tidak ditemukan")


def node_xy(node: dict) -> tuple[float, float]:
    transform = node.get("transform")
    if isinstance(transform, (list, tuple)) and len(transform) >= 6:
        return float(transform[4] or 0), float(transform[5] or 0)
    # Fallback bila format berubah: x/y langsung.
    return float(node.get("x") or 0), float(node.get("y") or 0)


def node_size(node: dict) -> tuple[float, float]:
    width = node.get("width")
    height = node.get("height")
    if width is None and isinstance(node.get("size"), dict):
        width = node["size"].get("width")
        height = node["size"].get("height")
    return float(width or 0), float(height or 0)


def channel_to_byte(value) -> int:
    v = float(value or 0)
    if v <= 1.0:
        v *= 255.0
    return max(0, min(255, round(v)))


def fill_hexes(node: dict) -> list[str]:
    hexes: list[str] = []
    fills = node.get("fills")
    if not isinstance(fills, list):
        return hexes
    for fill in fills:
        if not isinstance(fill, dict):
            continue
        color = fill.get("color") if isinstance(fill.get("color"), dict) else fill
        if not isinstance(color, dict) or "r" not in color:
            continue
        r = channel_to_byte(color.get("r"))
        g = channel_to_byte(color.get("g"))
        b = channel_to_byte(color.get("b"))
        a_raw = color.get("a", 1.0)
        a = channel_to_byte(a_raw)
        if a >= 255:
            hexes.append(f"#{r:02X}{g:02X}{b:02X}")
        else:
            hexes.append(f"#{r:02X}{g:02X}{b:02X}{a:02X}")
    return hexes


def font_of(node: dict) -> dict | None:
    style = node.get("style")
    if not isinstance(style, dict):
        return None
    font = {
        "family": style.get("font_family") or style.get("fontFamily"),
        "size": style.get("font_size") or style.get("fontSize"),
        "style": style.get("font_style") or style.get("fontStyle"),
    }
    return font if any(v is not None for v in font.values()) else None


def child_ids(node: dict) -> list[str]:
    children = node.get("children")
    if not isinstance(children, list):
        return []
    ids: list[str] = []
    for child in children:
        if isinstance(child, dict):
            cid = child.get("id")
            if cid is not None:
                ids.append(str(cid))
        elif child is not None:
            ids.append(str(child))
    return ids


def extract_screen(nodes: dict[str, dict], screen: str, meta: dict) -> dict:
    root_id = meta["root_id"]
    root = nodes.get(root_id)
    if root is None:
        # Diagnostik: daftar node 1440x900 agar id baru mudah ditemukan.
        candidates = []
        for nid, node in nodes.items():
            w, h = node_size(node)
            if (w, h) == (SCREEN_W, SCREEN_H):
                x, y = node_xy(node)
                candidates.append(f"  id={nid} nama={node.get('name')!r} x={x} y={y}")
        raise SystemExit(
            f"layar {screen}: node root id={root_id} tidak ditemukan.\n"
            f"Kandidat node {SCREEN_W}x{SCREEN_H}:\n" + "\n".join(candidates or ["  (tidak ada)"])
        )

    root_x, root_y = node_xy(root)
    root_w, root_h = node_size(root)
    flat: list[dict] = []
    seen: set[str] = set()

    def walk(node_id: str, parent_id: str | None, parent_abs_x: float,
             parent_abs_y: float, depth: int) -> None:
        node = nodes.get(node_id)
        if node is None or node_id in seen:
            return
        seen.add(node_id)
        x, y = node_xy(node)
        # Root: transform adalah posisi di kanvas; anak: relatif parent.
        if parent_id is None:
            abs_x, abs_y = root_x, root_y
        else:
            abs_x, abs_y = parent_abs_x + x, parent_abs_y + y
        w, h = node_size(node)
        fills = fill_hexes(node)
        flat.append(
            {
                "id": node_id,
                "name": node.get("name"),
                "type": node.get("type") or node.get("node_type"),
                "depth": depth,
                "parent_id": parent_id,
                "rect": {
                    "x": round(abs_x - root_x, 2),
                    "y": round(abs_y - root_y, 2),
                    "width": round(w, 2),
                    "height": round(h, 2),
                },
                "text": node.get("characters") or node.get("text"),
                "font": font_of(node),
                "fill_hex": fills[0] if fills else None,
                "fills": fills,
            }
        )
        for cid in child_ids(node):
            walk(cid, node_id, abs_x, abs_y, depth + 1)

    walk(root_id, None, root_x, root_y, 0)
    return {
        "screen": screen,
        "root_id": root_id,
        "root_name": root.get("name"),
        "canvas_position": {"x": root_x, "y": root_y},
        "width": root_w or SCREEN_W,
        "height": root_h or SCREEN_H,
        "node_count": len(flat),
        "nodes": flat,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "figcraft",
        nargs="?",
        default="Design/whatsapp-web-ui.figcraft",
        help="path file .figcraft (default: Design/whatsapp-web-ui.figcraft)",
    )
    parser.add_argument(
        "--out-dir",
        default="docs/ui-spec",
        help="direktori keluaran JSON (default: docs/ui-spec)",
    )
    parser.add_argument(
        "--screens",
        default="02,03,12",
        help="layar yang diekstrak, pisah koma (default: 02,03,12)",
    )
    args = parser.parse_args(argv)

    screens = [s.strip() for s in args.screens.split(",") if s.strip()]
    unknown = [s for s in screens if s not in SCREENS]
    if unknown:
        raise SystemExit(f"layar tidak dikenal: {unknown}; pilihan: {sorted(SCREENS)}")

    document = load_document(Path(args.figcraft))
    nodes = normalize_nodes(document)
    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    for screen in screens:
        spec = extract_screen(nodes, screen, SCREENS[screen])
        spec["source"] = str(args.figcraft)
        out_path = out_dir / f"chat-{screen}.json"
        out_path.write_text(
            json.dumps(spec, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
        )
        texts = sum(1 for n in spec["nodes"] if n["text"])
        print(
            f"layar {screen}: root id={spec['root_id']} nama={spec['root_name']!r} "
            f"{spec['width']}x{spec['height']} node={spec['node_count']} teks={texts} "
            f"-> {out_path}"
        )
    return 0


if __name__ == "__main__":
    sys.exit(main())
