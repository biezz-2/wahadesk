#!/usr/bin/env python3
"""Generate the bundled emoji sprite atlas + picker data for WahaDesk (issue 6).

Legal basis (see crates/app/assets/emoji/ATTRIBUTION.md):
  * Graphics: Twemoji v17.0.3 (jdecked/twemoji), CC BY 4.0. NOT WhatsApp/Meta
    artwork; no proprietary emoji set is bundled or extracted.
  * Names/categories/order: Unicode Emoji 17.0 emoji-test.txt
    (https://www.unicode.org/Public/17.0.0/emoji/emoji-test.txt).

Usage (from repo root, requires Pillow):
  python scripts/generate_emoji_assets.py \
      --twemoji-zip path/to/twemoji-17.0.3.zip \
      --emoji-test  path/to/emoji-test.txt

Outputs (committed to the repo):
  crates/app/assets/emoji/twemoji-atlas.png   (64px cells, 64 columns)
  crates/app/assets/emoji/LICENSE-GRAPHICS    (copied from the Twemoji zip)
  crates/app/src/ui/emoji_data.rs             (picker entries, sequence set,
                                               atlas index)
"""
import argparse
import io
import math
import re
import zipfile
from pathlib import Path

CELL = 64
COLS = 64
SKIN = {0x1F3FB, 0x1F3FC, 0x1F3FD, 0x1F3FE, 0x1F3FF}
TONES = [
    "light skin tone",
    "medium-light skin tone",
    "medium skin tone",
    "medium-dark skin tone",
    "dark skin tone",
]
# Bare text-presentation symbols that must stay text (WhatsApp keeps them
# textual without VS16): (c), (r), TM.
BARE_TEXT_ONLY = {0x00A9, 0x00AE, 0x2122}
CATEGORY_ORDER = [
    "Smileys & Emotion",
    "People & Body",
    "Animals & Nature",
    "Food & Drink",
    "Travel & Places",
    "Activities",
    "Objects",
    "Symbols",
    "Flags",
]


def seq_str(cps):
    return "".join(chr(c) for c in cps)


def rust_str(s):
    out = []
    for ch in s:
        o = ord(ch)
        if ch == '"':
            out.append('\\"')
        elif ch == "\\":
            out.append("\\\\")
        elif 0x20 <= o < 0x7F:
            out.append(ch)
        else:
            out.append("\\u{%x}" % o)
    return '"' + "".join(out) + '"'


def sprite_key(cps):
    """Twemoji file stem for a codepoint sequence (FE0F rules)."""
    parts = [format(c, "x") for c in cps]
    if 0x200D not in cps:
        parts = [p for p in parts if p != "fe0f"]
    return "-".join(parts)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--twemoji-zip", required=True)
    ap.add_argument("--emoji-test", required=True)
    ap.add_argument("--repo", default=".")
    args = ap.parse_args()
    repo = Path(args.repo)

    # --- parse emoji-test.txt -------------------------------------------------
    group = None
    rows = []  # (group, [cps], status, name)
    for line in Path(args.emoji_test).read_text(encoding="utf-8").splitlines():
        if line.startswith("# group:"):
            group = line.split(":", 1)[1].strip()
            continue
        m = re.match(r"^([0-9A-F ]+);\s*(\S+)\s*#\s*(\S+)\s+E[\d.]+\s+(.+)$", line)
        if m:
            rows.append(
                (
                    group,
                    [int(x, 16) for x in m.group(1).split()],
                    m.group(2),
                    m.group(4).strip(),
                )
            )
    fq = [r for r in rows if r[2] == "fully-qualified"]
    assert len(fq) > 3000, len(fq)

    # Sequence set for the runtime parser: fully/minimally-qualified +
    # components, plus multi-codepoint unqualified forms (e.g. heart without
    # VS16 is single-cp but emoji-presented by WhatsApp, keep it; bare
    # (c)/(r)/TM stay text).
    seqs = set()
    for _g, cps, status, _n in rows:
        if status in ("fully-qualified", "minimally-qualified", "component"):
            seqs.add(seq_str(cps))
        elif status == "unqualified" and not (
            len(cps) == 1 and cps[0] in BARE_TEXT_ONLY
        ):
            seqs.add(seq_str(cps))

    # --- Twemoji PNGs ---------------------------------------------------------
    z = zipfile.ZipFile(args.twemoji_zip)
    png_names = [
        n
        for n in z.namelist()
        if "/assets/72x72/" in n and n.endswith(".png")
    ]
    assert len(png_names) > 3000, len(png_names)
    # Only bundle sprites reachable from a known sequence (plus skin/hair
    # components); this keeps the atlas free of orphan variants.
    needed = {}
    for s in seqs:
        cps = [ord(c) for c in s]
        for key in {sprite_key(cps), "-".join(format(c, "x") for c in cps if c != 0xFE0F)}:
            needed[key] = None
    by_stem = {Path(n).stem: n for n in png_names}
    keys = sorted(k for k in needed if k in by_stem)
    missing = sorted(k for k in needed if k not in by_stem)
    # Every fully-qualified sequence must resolve to a sprite.
    fq_missing = [
        r[3]
        for r in fq
        if sprite_key(r[1]) not in by_stem
        and "-".join(format(c, "x") for c in r[1] if c != 0xFE0F) not in by_stem
    ]
    print(f"sequences={len(seqs)} atlas_keys={len(keys)} unresolved_keys={len(missing)}")
    print(f"fully-qualified without sprite: {fq_missing}")
    assert not fq_missing

    from PIL import Image

    rows_n = math.ceil(len(keys) / COLS)
    atlas = Image.new("RGBA", (COLS * CELL, rows_n * CELL), (0, 0, 0, 0))
    for i, key in enumerate(keys):
        img = Image.open(io.BytesIO(z.read(by_stem[key]))).convert("RGBA")
        if img.size != (CELL, CELL):
            img = img.resize((CELL, CELL), Image.LANCZOS)
        atlas.paste(img, ((i % COLS) * CELL, (i // COLS) * CELL))
    assets = repo / "crates/app/assets/emoji"
    assets.mkdir(parents=True, exist_ok=True)
    atlas_path = assets / "twemoji-atlas.png"
    # 256-colour palette: Twemoji is flat-colour artwork, so this is
    # visually lossless at chat sizes and cuts the bundled size from
    # ~16 MB to ~3 MB. This is an adaptation under CC BY 4.0 and is
    # declared in ATTRIBUTION.md.
    atlas.quantize(colors=256, method=Image.FASTOCTREE).save(
        atlas_path, optimize=True
    )
    print(f"atlas {atlas.size} -> {atlas_path} ({atlas_path.stat().st_size} bytes)")

    lic = [n for n in z.namelist() if n.endswith("/LICENSE-GRAPHICS")][0]
    (assets / "LICENSE-GRAPHICS").write_bytes(z.read(lic))

    # --- picker entries -------------------------------------------------------
    by_name = {r[3]: r for r in fq}
    entries = []  # (category_idx, seq, name)
    skin_variants = []  # (base_seq, [seq x5])
    for g, cps, _status, name in fq:
        if g not in CATEGORY_ORDER or SKIN.intersection(cps):
            continue
        entries.append((CATEGORY_ORDER.index(g), seq_str(cps), name))
        variants = [by_name.get(f"{name}: {t}") for t in TONES]
        if all(variants):
            skin_variants.append(
                (seq_str(cps), [seq_str(v[1]) for v in variants])
            )
    print(f"picker entries={len(entries)} skin variant sets={len(skin_variants)}")

    # --- emit Rust data -------------------------------------------------------
    out = []
    out.append("// @generated by scripts/generate_emoji_assets.py -- do not edit.")
    out.append("// Graphics: Twemoji v17.0.3 (CC BY 4.0, see assets/emoji/ATTRIBUTION.md).")
    out.append("// Names/categories/order: Unicode Emoji 17.0 emoji-test.txt.")
    out.append("")
    out.append(f"pub const ATLAS_COLS: u32 = {COLS};")
    out.append(f"pub const ATLAS_ROWS: u32 = {rows_n};")
    out.append("#[allow(dead_code)]")
    out.append(f"pub const ATLAS_CELL: u32 = {CELL};")
    out.append("")
    out.append("/// (category index, emoji sequence, CLDR short name) in Unicode")
    out.append("/// picker order. Skin-tone variants are not listed separately;")
    out.append("/// see SKIN_VARIANTS.")
    out.append("pub static PICKER_ENTRIES: &[(u8, &str, &str)] = &[")
    for cat, s, name in entries:
        out.append(f"    ({cat}, {rust_str(s)}, {rust_str(name)}),")
    out.append("];")
    out.append("")
    out.append("/// Base sequence -> [light, medium-light, medium, medium-dark, dark].")
    out.append("pub static SKIN_VARIANTS: &[(&str, [&str; 5])] = &[")
    for base, vs in sorted(skin_variants):
        inner = ", ".join(rust_str(v) for v in vs)
        out.append(f"    ({rust_str(base)}, [{inner}]),")
    out.append("];")
    out.append("")
    out.append("/// Every recognised emoji sequence (fully/minimally-qualified,")
    out.append("/// components, common unqualified forms), sorted for binary search.")
    out.append("/// The text parser longest-matches against this set so ZWJ,")
    out.append("/// skin-tone, flag and keycap sequences stay one glyph.")
    out.append("pub static ALL_SEQUENCES: &[&str] = &[")
    for s in sorted(seqs):
        out.append(f"    {rust_str(s)},")
    out.append("];")
    out.append("")
    out.append("/// Twemoji file stems present in the atlas, sorted; index = cell.")
    out.append("pub static ATLAS_KEYS: &[&str] = &[")
    for k in keys:
        out.append(f"    {rust_str(k)},")
    out.append("];")
    out.append("")
    data_path = repo / "crates/app/src/ui/emoji_data.rs"
    data_path.write_text("\n".join(out), encoding="utf-8")
    print(f"data -> {data_path} ({data_path.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
