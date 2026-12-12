#!/usr/bin/env python3
"""Koreksi layar chat (02/03/12) di Design/whatsapp-web-ui.figcraft.

Keputusan D1-D5 rencana paritas UI chat:
- bubble pertama mengikuti isi (100px -> 368px), teks tidak terpotong
- avatar samping bubble grup dihapus (WhatsApp Web tidak punya)
- timestamp melayang kanan-bawah (baris waktu naik menempel baris terakhir)
- wordmark "WahaDesk" tidak terpotong, banner unduh dihapus
- font Inter tunggal, baris terpilih full-bleed

Idempoten: menjalankan ulang pada file yang sudah dikoreksi tidak mengubah
apa-apa lagi. Selalu buat backup .bak sebelum menulis (kecuali --no-backup).
"""
import argparse
import json
import shutil
import sys
import zipfile
from pathlib import Path

SCREEN_ROOTS = {1228, 963, 2377}  # 02, 03, 12


def descendants(nodes, root_id):
    out, stack = [], [root_id]
    while stack:
        nid = stack.pop()
        node = nodes.get(str(nid))
        if node is None:
            continue
        out.append(node)
        stack.extend(node.get("children") or [])
    return out


def delete_node(nodes, node):
    parent = nodes.get(str(node.get("parent")))
    if parent and parent.get("children"):
        parent["children"] = [c for c in parent["children"] if c != node["id"]]
    for child in descendants(nodes, node["id"]):
        nodes.pop(str(child["id"]), None)


def fix(doc):
    nodes = doc["nodes"]
    changes = []
    for root_id in SCREEN_ROOTS:
        for node in list(descendants(nodes, root_id)):
            if str(node["id"]) not in nodes:
                continue
            name = node.get("name") or ""
            # Font Inter tunggal di layar chat.
            style = node.get("style")
            if isinstance(style, dict) and style.get("font_family") == "Roboto":
                style["font_family"] = "Inter"
                if style.get("font_style") == "SemiBold":
                    style["font_style"] = "Semi Bold"
                changes.append(f"font Inter: {node['id']} {name}")
            # Wordmark tidak terpotong.
            if name == "WhatsApp Wordmark":
                if node.get("characters") != "WahaDesk":
                    node["characters"] = "WahaDesk"
                    node["name"] = "WahaDesk Wordmark"
                    changes.append(f"wordmark: {node['id']}")
                if node.get("width", 0) < 120:
                    node["width"] = 120.0
            # Banner unduh + avatar samping bubble grup dihapus.
            if name == "Bottom Sticky Banner" or (
                name in ("Avatar Andi", "Avatar Gi", "Avatar Muh")
                and node.get("width") == 28.0
            ):
                delete_node(nodes, node)
                changes.append(f"hapus: {node['id']} {name}")
                continue
            # Bubble mulai di padding kanvas (tanpa kolom avatar).
            if name.startswith("Bubble -"):
                tr = node.get("transform")
                if tr and tr[4] != 0.0:
                    tr[4] = 0.0
                    changes.append(f"bubble x=0: {node['id']} {name}")
                if name == "Bubble - Andi" and node.get("width", 0) < 368:
                    node["width"] = 368.0
                    changes.append(f"bubble Andi 368px: {node['id']}")
                    for child in descendants(nodes, node["id"]):
                        cname = child.get("name") or ""
                        if cname in ("Author Header", "Quoted Reply Box", "Time Row"):
                            child["width"] = 348.0
                        elif cname == "Quote Body":
                            child["width"] = 320.0
                # Timestamp melayang: baris waktu naik 13px menempel baris
                # terakhir, rata kanan, bubble menyusut 13px.
                for child in node.get("children") or []:
                    cnode = nodes.get(str(child))
                    if cnode and cnode.get("name") == "Time Row" and cnode.get("width", 0) > 70:
                        ctr = cnode.get("transform")
                        if ctr:
                            ctr[4] = node["width"] - 80.0
                            ctr[5] -= 13.0
                        cnode["width"] = 70.0
                        node["height"] -= 13.0
                        changes.append(f"timestamp melayang: {node['id']} {name}")
            # Baris terpilih full-bleed.
            if name.endswith("(Selected)") and node.get("width", 0) < 411:
                tr = node.get("transform")
                if tr:
                    tr[4] = 0.0
                node["width"] = 411.0
                if isinstance(node.get("corners"), dict):
                    node["corners"]["radii"] = [0.0, 0.0, 0.0, 0.0]
                for child_id in node.get("children") or []:
                    child = nodes.get(str(child_id))
                    ctr = child.get("transform") if child else None
                    if ctr:
                        ctr[4] += 8.0  # pertahankan padding isi
                changes.append(f"selected full-bleed: {node['id']} {name}")
    return changes


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("path", nargs="?", default="Design/whatsapp-web-ui.figcraft")
    ap.add_argument("--no-backup", action="store_true")
    ap.add_argument("--dry-run", action="store_true")
    args = ap.parse_args()
    path = Path(args.path)
    with zipfile.ZipFile(path) as z:
        names = z.namelist()
        doc = json.loads(z.read("document.json"))
        others = {n: z.read(n) for n in names if n != "document.json"}
    changes = fix(doc)
    print(f"{len(changes)} perubahan")
    for c in changes[:40]:
        print(" -", c)
    if args.dry_run or not changes:
        return 0
    if not args.no_backup:
        shutil.copy2(path, path.with_suffix(path.suffix + ".bak"))
    tmp = path.with_suffix(path.suffix + ".tmp")
    with zipfile.ZipFile(tmp, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("document.json", json.dumps(doc, ensure_ascii=False))
        for name, data in others.items():
            z.writestr(name, data)
    # Validasi struktur sebelum mengganti file asli.
    with zipfile.ZipFile(tmp) as z:
        check = json.loads(z.read("document.json"))
    assert check["name"] == doc["name"] and len(check["nodes"]) == len(doc["nodes"])
    tmp.replace(path)
    print(f"tersimpan: {path} (nodes={len(doc['nodes'])})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
