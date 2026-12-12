//! Emoji system (issue 6): consistent colour emoji on every OS.
//!
//! WhatsApp's own emoji artwork is proprietary Meta material and is NOT
//! bundled here. Instead WahaDesk ships the open Twemoji set (CC BY 4.0,
//! see `crates/app/assets/emoji/ATTRIBUTION.md`) as a single sprite atlas,
//! plus Unicode Emoji 17.0 names/categories for the picker. Rendering is
//! sprite-based (like WhatsApp Web) instead of OS-font-based, so bubble,
//! picker and reactions show one style everywhere and ZWJ / skin-tone /
//! flag / keycap sequences stay a single glyph. The OS emoji font remains
//! only as a fallback for sequences newer than the bundled set (and for
//! the composer text field, which egui renders as plain text).

use eframe::egui;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use crate::theme::*;
use crate::ui::emoji_data::{
    ALL_SEQUENCES, ATLAS_COLS, ATLAS_KEYS, ATLAS_ROWS, PICKER_ENTRIES, SKIN_VARIANTS,
};

const ATLAS_PNG: &[u8] = include_bytes!("../../assets/emoji/twemoji-atlas.png");

/// Picker categories in Unicode order: (Indonesian label, tab glyph).
pub const CATEGORIES: &[(&str, &str)] = &[
    ("Senyum & Emosi", "\u{1f600}"),
    ("Orang & Tubuh", "\u{1f9d1}"),
    ("Hewan & Alam", "\u{1f436}"),
    ("Makanan & Minuman", "\u{1f354}"),
    ("Perjalanan & Tempat", "\u{2708}\u{fe0f}"),
    ("Aktivitas", "\u{26bd}"),
    ("Benda", "\u{1f4a1}"),
    ("Simbol", "\u{2764}\u{fe0f}"),
    ("Bendera", "\u{1f3c1}"),
];

const RECENT_TAB_GLYPH: &str = "\u{1f552}"; // clock three o'clock
const SKIN_TAB_GLYPHS: &[&str] = &[
    "\u{270b}",
    "\u{270b}\u{1f3fb}",
    "\u{270b}\u{1f3fc}",
    "\u{270b}\u{1f3fd}",
    "\u{270b}\u{1f3fe}",
    "\u{270b}\u{1f3ff}",
];

// ---------------------------------------------------------------------------
// Sequence parsing
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment<'a> {
    Text(&'a str),
    Emoji(&'a str),
}

fn could_start_emoji(c: char) -> bool {
    let cp = c as u32;
    cp >= 0x2000 || c.is_ascii_digit() || c == '#' || c == '*'
}

/// Split `text` into plain-text and emoji-sequence segments by longest
/// match against the known Unicode sequence set. This keeps ZWJ families,
/// skin tones, regional-indicator flags, tag flags and keycaps intact as
/// one glyph, and never treats a bare digit/`#`/`*` as emoji.
pub fn parse_segments(text: &str) -> Vec<Segment<'_>> {
    let mut out = Vec::new();
    let mut text_start = 0usize;
    let mut i = 0usize;
    while i < text.len() {
        let rest = &text[i..];
        let first = rest.chars().next().unwrap();
        let mut matched = 0usize;
        if could_start_emoji(first) {
            // End offsets of the next up-to-10 codepoints (the longest
            // fully-qualified sequence is 10 codepoints).
            let ends: Vec<usize> = rest
                .char_indices()
                .take(10)
                .map(|(b, c)| b + c.len_utf8())
                .collect();
            for &end in ends.iter().rev() {
                if ALL_SEQUENCES.binary_search(&&rest[..end]).is_ok() {
                    matched = end;
                    break;
                }
            }
        }
        if matched > 0 {
            if text_start < i {
                out.push(Segment::Text(&text[text_start..i]));
            }
            out.push(Segment::Emoji(&text[i..i + matched]));
            i += matched;
            text_start = i;
        } else {
            i += first.len_utf8();
        }
    }
    if text_start < text.len() {
        out.push(Segment::Text(&text[text_start..]));
    }
    out
}

pub fn contains_emoji(text: &str) -> bool {
    // Cheap pre-filter so plain messages skip the parser entirely.
    if !text.chars().any(could_start_emoji) {
        return false;
    }
    parse_segments(text)
        .iter()
        .any(|s| matches!(s, Segment::Emoji(_)))
}

/// `Some(n)` when the message is only emoji (and whitespace): WhatsApp
/// renders 1-3 of those jumbo-sized.
pub fn emoji_only_count(text: &str) -> Option<usize> {
    let mut n = 0usize;
    for seg in parse_segments(text) {
        match seg {
            Segment::Emoji(_) => n += 1,
            Segment::Text(t) if t.trim().is_empty() => {}
            Segment::Text(_) => return None,
        }
    }
    (n > 0).then_some(n)
}

// ---------------------------------------------------------------------------
// Sprite atlas
// ---------------------------------------------------------------------------

/// Twemoji file-stem candidates for a sequence (FE0F is dropped unless a
/// ZWJ is present; a fully-stripped form covers e.g. eye-in-speech-bubble).
fn sprite_keys(seq: &str) -> Vec<String> {
    let cps: Vec<u32> = seq.chars().map(|c| c as u32).collect();
    let join = |parts: &[u32]| {
        parts
            .iter()
            .map(|c| format!("{c:x}"))
            .collect::<Vec<_>>()
            .join("-")
    };
    let primary: Vec<u32> = if cps.contains(&0x200d) {
        cps.clone()
    } else {
        cps.iter().copied().filter(|&c| c != 0xfe0f).collect()
    };
    let stripped: Vec<u32> = cps.iter().copied().filter(|&c| c != 0xfe0f).collect();
    let mut keys = vec![join(&primary)];
    let alt = join(&stripped);
    if alt != keys[0] {
        keys.push(alt);
    }
    keys
}

pub fn sprite_cell(seq: &str) -> Option<u32> {
    for key in sprite_keys(seq) {
        if let Ok(idx) = ATLAS_KEYS.binary_search(&key.as_str()) {
            return Some(idx as u32);
        }
    }
    None
}

fn atlas_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let id = egui::Id::new("wahadesk_twemoji_atlas");
    if let Some(tex) = ctx.data_mut(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(tex);
    }
    let img = image::load_from_memory(ATLAS_PNG).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let color = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw());
    let tex = ctx.load_texture(
        "wahadesk_twemoji_atlas",
        color,
        egui::TextureOptions::LINEAR,
    );
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}

/// Paint one emoji sprite into `rect`. Returns false when the sequence is
/// not in the bundled set (caller falls back to OS-font text).
pub fn paint_emoji(ui: &egui::Ui, rect: egui::Rect, seq: &str) -> bool {
    let Some(cell) = sprite_cell(seq) else {
        return false;
    };
    let Some(tex) = atlas_texture(ui.ctx()) else {
        return false;
    };
    let (cx, cy) = (cell % ATLAS_COLS, cell / ATLAS_COLS);
    let uv = egui::Rect::from_min_max(
        egui::pos2(cx as f32 / ATLAS_COLS as f32, cy as f32 / ATLAS_ROWS as f32),
        egui::pos2(
            (cx + 1) as f32 / ATLAS_COLS as f32,
            (cy + 1) as f32 / ATLAS_ROWS as f32,
        ),
    );
    ui.painter().image(tex.id(), rect, uv, egui::Color32::WHITE);
    true
}

/// Paint an emoji centred in `rect` at `size` px, with OS-font fallback.
pub fn paint_emoji_centered(ui: &egui::Ui, rect: egui::Rect, seq: &str, size: f32) {
    let sq = egui::Rect::from_center_size(rect.center(), egui::vec2(size, size));
    if !paint_emoji(ui, sq, seq) {
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            seq,
            font_regular(size * 0.9),
            TEXT_PRIMARY,
        );
    }
}

// ---------------------------------------------------------------------------
// Picker data: categories, search, skin tone
// ---------------------------------------------------------------------------

/// Apply a skin tone (0 = default, 1..=5 = light..dark) when the entry has
/// a known variant; otherwise return the base sequence unchanged.
pub fn apply_skin_tone(seq: &str, skin: u8) -> &str {
    if skin == 0 || skin > 5 {
        return seq;
    }
    match SKIN_VARIANTS.binary_search_by(|(base, _)| (*base).cmp(seq)) {
        Ok(i) => SKIN_VARIANTS[i].1[(skin - 1) as usize],
        Err(_) => seq,
    }
}

/// Indonesian search aliases -> English CLDR name fragments.
const SEARCH_ALIASES: &[(&str, &[&str])] = &[
    ("tertawa", &["laugh", "joy", "rofl"]),
    ("ketawa", &["laugh", "joy"]),
    ("senyum", &["smile", "smiling", "grinning"]),
    ("hati", &["heart"]),
    ("cinta", &["heart", "love"]),
    ("api", &["fire"]),
    ("jempol", &["thumb"]),
    ("menangis", &["cry", "crying", "tear"]),
    ("nangis", &["cry", "crying", "tear"]),
    ("sedih", &["sad", "cry", "disappointed"]),
    ("marah", &["angry", "rage", "mad"]),
    ("kaget", &["surprised", "astonished", "scream"]),
    ("tidur", &["sleep", "sleepy", "zzz"]),
    ("makan", &["food", "eat", "pizza", "burger", "rice"]),
    ("kopi", &["coffee"]),
    ("kucing", &["cat"]),
    ("anjing", &["dog"]),
    ("bintang", &["star"]),
    ("uang", &["money", "dollar"]),
    ("tangan", &["hand"]),
    ("mata", &["eye"]),
    ("sakit", &["sick", "ill", "mask", "fever"]),
    ("pesta", &["party", "tada", "confetti"]),
    ("ultah", &["birthday", "cake"]),
    ("bendera", &["flag"]),
    ("indonesia", &["indonesia"]),
    ("oke", &["ok hand", "thumbs up"]),
    ("doa", &["folded hands", "pray"]),
    ("tepuk", &["clap"]),
    ("keren", &["sunglasses", "cool"]),
    ("bingung", &["confused", "thinking"]),
    ("mikir", &["thinking"]),
    ("lucu", &["laugh", "joy", "grinning"]),
];

fn term_matches(name: &str, term: &str) -> bool {
    if name.contains(term) {
        return true;
    }
    for (alias, fragments) in SEARCH_ALIASES {
        if *alias == term && fragments.iter().any(|f| name.contains(f)) {
            return true;
        }
    }
    false
}

/// Search picker entries by CLDR name (English) or common Indonesian terms.
/// Every query term must match. Results stay in Unicode picker order.
pub fn search_entries(query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let terms: Vec<&str> = q.split_whitespace().collect();
    PICKER_ENTRIES
        .iter()
        .enumerate()
        .filter(|(_, (_, _, name))| {
            let lower = name.to_lowercase();
            terms.iter().all(|t| term_matches(&lower, t))
        })
        .map(|(i, _)| i)
        .collect()
}

pub fn category_entries(category: usize) -> Vec<usize> {
    PICKER_ENTRIES
        .iter()
        .enumerate()
        .filter(|(_, (cat, _, _))| *cat as usize == category)
        .map(|(i, _)| i)
        .collect()
}

// ---------------------------------------------------------------------------
// Recent emoji (local file; skipped in demo mode)
// ---------------------------------------------------------------------------

fn recent_path() -> Option<std::path::PathBuf> {
    if std::env::var_os("WAHADESK_DEMO").is_some() {
        return None;
    }
    directories::ProjectDirs::from("io", "wahadesk", "WahaDesk")
        .map(|d| d.data_dir().join("emoji_recent.txt"))
}

fn load_recent() -> Vec<String> {
    let Some(path) = recent_path() else {
        return Vec::new();
    };
    std::fs::read_to_string(path)
        .map(|s| {
            s.lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .take(48)
                .collect()
        })
        .unwrap_or_default()
}

fn save_recent(recent: &[String]) {
    if let Some(path) = recent_path() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, recent.join("\n"));
    }
}

/// Insert `seq` at the front of `recent` (deduped, capped).
pub fn push_recent(recent: &mut Vec<String>, seq: &str) {
    recent.retain(|s| s != seq);
    recent.insert(0, seq.to_string());
    recent.truncate(48);
}

// ---------------------------------------------------------------------------
// Inline layout: text + emoji sprites (+ clickable URLs) with wrapping.
// Measurement and painting share this layout so bubble width/height and
// the painted result always agree.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpanKind {
    Text,
    Url,
}

#[derive(Debug, Clone)]
enum TokenKind {
    /// Word chunk; third field is the full URL when chunked.
    Word(String, SpanKind, Option<String>),
    Emoji(String),
    Space(f32),
    Newline,
}

#[derive(Debug, Clone)]
struct Token {
    kind: TokenKind,
    width: f32,
}

#[derive(Debug, Clone)]
pub struct PlacedItem {
    pub x: f32,
    pub kind: PlacedKind,
}

#[derive(Debug, Clone)]
pub enum PlacedKind {
    Word(String, SpanKind, Option<String>),
    Emoji(String),
}

#[derive(Debug, Clone)]
pub struct InlineRow {
    pub width: f32,
    pub height: f32,
    pub items: Vec<PlacedItem>,
}

#[derive(Debug, Clone)]
pub struct InlineLayout {
    pub rows: Vec<InlineRow>,
    pub widest: f32,
    pub last: f32,
    pub height: f32,
    pub emoji_px: f32,
    pub line_h: f32,
}

/// Sprite size for inline emoji at `font_size`, WhatsApp-like (~20px at
/// 14px text), jumbo for emoji-only messages.
pub fn emoji_px_for(font_size: f32, emoji_only: Option<usize>) -> f32 {
    match emoji_only {
        Some(1) => 44.0,
        Some(2) => 36.0,
        Some(3) => 30.0,
        _ => (font_size * 1.45).round(),
    }
}

fn measure_word(ctx: &egui::Context, word: &str, font: &egui::FontId) -> f32 {
    ctx.fonts(|f| f.layout_no_wrap(word.to_owned(), font.clone(), egui::Color32::WHITE))
        .size()
        .x
}

fn tokenize(
    ctx: &egui::Context,
    spans: &[(String, SpanKind)],
    font: &egui::FontId,
    max_w: f32,
    emoji_px: f32,
) -> Vec<Token> {
    let space_w = measure_word(ctx, " ", font).max(3.0);
    let mut tokens = Vec::new();
    for (text, kind) in spans {
        for seg in parse_segments(text) {
            match seg {
                Segment::Emoji(seq) => tokens.push(Token {
                    kind: TokenKind::Emoji(seq.to_string()),
                    width: emoji_px + 1.0,
                }),
                Segment::Text(t) => {
                    let mut word = String::new();
                    let mut flush = |word: &mut String, tokens: &mut Vec<Token>| {
                        if word.is_empty() {
                            return;
                        }
                        // Hard-chunk words wider than the bubble.
                        let mut chunk = String::new();
                        for ch in word.chars() {
                            let mut cand = chunk.clone();
                            cand.push(ch);
                            if !chunk.is_empty() && measure_word(ctx, &cand, font) > max_w.max(24.0)
                            {
                                let w = measure_word(ctx, &chunk, font);
                                tokens.push(Token {
                                    kind: TokenKind::Word(
                                        std::mem::take(&mut chunk),
                                        *kind,
                                        (*kind == SpanKind::Url).then(|| word.clone()),
                                    ),
                                    width: w,
                                });
                                chunk.push(ch);
                            } else {
                                chunk = cand;
                            }
                        }
                        if !chunk.is_empty() {
                            let w = measure_word(ctx, &chunk, font);
                            tokens.push(Token {
                                kind: TokenKind::Word(
                                    chunk,
                                    *kind,
                                    (*kind == SpanKind::Url).then(|| word.clone()),
                                ),
                                width: w,
                            });
                        }
                        word.clear();
                    };
                    for ch in t.chars() {
                        if ch == '\n' {
                            flush(&mut word, &mut tokens);
                            tokens.push(Token {
                                kind: TokenKind::Newline,
                                width: 0.0,
                            });
                        } else if ch == ' ' || ch == '\t' {
                            flush(&mut word, &mut tokens);
                            tokens.push(Token {
                                kind: TokenKind::Space(space_w),
                                width: space_w,
                            });
                        } else {
                            word.push(ch);
                        }
                    }
                    flush(&mut word, &mut tokens);
                }
            }
        }
    }
    tokens
}

pub fn layout_inline(
    ctx: &egui::Context,
    spans: &[(String, SpanKind)],
    font: egui::FontId,
    max_w: f32,
) -> InlineLayout {
    let full: String = spans.iter().map(|(t, _)| t.as_str()).collect();
    let only = if spans.iter().all(|(_, k)| *k == SpanKind::Text) {
        emoji_only_count(&full)
    } else {
        None
    };
    let emoji_px = emoji_px_for(font.size, only);
    let line_h = ctx
        .fonts(|f| f.layout_no_wrap("Ag".to_owned(), font.clone(), egui::Color32::WHITE))
        .size()
        .y
        .max(font.size * 1.2);
    let tokens = tokenize(ctx, spans, &font, max_w, emoji_px);

    let mut rows: Vec<InlineRow> = Vec::new();
    let mut items: Vec<PlacedItem> = Vec::new();
    let mut x = 0.0f32;
    let mut row_has_emoji = false;
    let mut pending_space = 0.0f32;

    let finish_row = |rows: &mut Vec<InlineRow>,
                      items: &mut Vec<PlacedItem>,
                      x: &mut f32,
                      row_has_emoji: &mut bool| {
        let height = if *row_has_emoji {
            line_h.max(emoji_px + 2.0)
        } else {
            line_h
        };
        rows.push(InlineRow {
            width: *x,
            height,
            items: std::mem::take(items),
        });
        *x = 0.0;
        *row_has_emoji = false;
    };

    for tok in tokens {
        match tok.kind {
            TokenKind::Newline => {
                pending_space = 0.0;
                finish_row(&mut rows, &mut items, &mut x, &mut row_has_emoji);
            }
            TokenKind::Space(w) => {
                if x > 0.0 {
                    pending_space = w;
                }
            }
            TokenKind::Word(word, kind, full_url) => {
                if x > 0.0 && x + pending_space + tok.width > max_w {
                    finish_row(&mut rows, &mut items, &mut x, &mut row_has_emoji);
                    pending_space = 0.0;
                }
                x += pending_space;
                pending_space = 0.0;
                items.push(PlacedItem {
                    x,
                    kind: PlacedKind::Word(word, kind, full_url),
                });
                x += tok.width;
            }
            TokenKind::Emoji(seq) => {
                if x > 0.0 && x + pending_space + tok.width > max_w {
                    finish_row(&mut rows, &mut items, &mut x, &mut row_has_emoji);
                    pending_space = 0.0;
                }
                x += pending_space;
                pending_space = 0.0;
                items.push(PlacedItem {
                    x,
                    kind: PlacedKind::Emoji(seq),
                });
                x += tok.width;
                row_has_emoji = true;
            }
        }
    }
    if !items.is_empty() || rows.is_empty() {
        finish_row(&mut rows, &mut items, &mut x, &mut row_has_emoji);
    }

    let widest = rows.iter().map(|r| r.width).fold(0.0f32, f32::max);
    let last = rows.last().map(|r| r.width).unwrap_or(0.0);
    let height = rows.iter().map(|r| r.height).sum();
    InlineLayout {
        rows,
        widest,
        last,
        height,
        emoji_px,
        line_h,
    }
}

/// Cached layout (keyed by content + width + font size) so scrolling a
/// long conversation does not re-tokenize every bubble each frame.
pub fn layout_inline_cached(
    ctx: &egui::Context,
    spans: &[(String, SpanKind)],
    font: egui::FontId,
    max_w: f32,
) -> InlineLayout {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for (t, k) in spans {
        t.hash(&mut hasher);
        (*k as u8).hash(&mut hasher);
    }
    let key = (
        hasher.finish(),
        max_w.round() as i32,
        font.size.round() as i32,
    );
    let cache_id = egui::Id::new("wahadesk_emoji_layout_cache");
    type Cache = HashMap<(u64, i32, i32), InlineLayout>;
    if let Some(hit) = ctx.data_mut(|d| {
        d.get_temp_mut_or_insert_with::<Cache>(cache_id, Cache::default)
            .get(&key)
            .cloned()
    }) {
        return hit;
    }
    let layout = layout_inline(ctx, spans, font, max_w);
    ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_insert_with::<Cache>(cache_id, Cache::default);
        if cache.len() > 2_000 {
            cache.clear();
        }
        cache.insert(key, layout.clone());
    });
    layout
}

/// Paint a laid-out inline block at `origin` (top-left). URL words are
/// clickable; emoji are sprites with OS-font fallback.
pub fn paint_inline(
    ui: &mut egui::Ui,
    origin: egui::Pos2,
    layout: &InlineLayout,
    font: egui::FontId,
    text_color: egui::Color32,
) {
    let ctx = ui.ctx().clone();
    let mut y = origin.y;
    for (row_idx, row) in layout.rows.iter().enumerate() {
        for (item_idx, item) in row.items.iter().enumerate() {
            match &item.kind {
                PlacedKind::Emoji(seq) => {
                    let rect = egui::Rect::from_min_size(
                        egui::pos2(origin.x + item.x, y + (row.height - layout.emoji_px) / 2.0),
                        egui::vec2(layout.emoji_px, layout.emoji_px),
                    );
                    if !paint_emoji(ui, rect, seq) {
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            seq,
                            font_regular(layout.emoji_px * 0.9),
                            text_color,
                        );
                    }
                }
                PlacedKind::Word(word, kind, full_url) => {
                    let color = match kind {
                        SpanKind::Text => text_color,
                        SpanKind::Url => ACCENT_BLUE,
                    };
                    let pos = egui::pos2(origin.x + item.x, y + (row.height - layout.line_h) / 2.0);
                    let galley = ctx.fonts(|f| f.layout_no_wrap(word.clone(), font.clone(), color));
                    let size = galley.size();
                    ui.painter().galley(pos, galley, color);
                    if *kind == SpanKind::Url {
                        let rect = egui::Rect::from_min_size(pos, size);
                        let id = ui.id().with((
                            "emoji_url",
                            origin.x.to_bits(),
                            origin.y.to_bits(),
                            row_idx,
                            item_idx,
                        ));
                        let resp = ui.interact(rect, id, egui::Sense::click());
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            ui.painter().line_segment(
                                [
                                    egui::pos2(rect.left(), rect.bottom() - 1.0),
                                    egui::pos2(rect.right(), rect.bottom() - 1.0),
                                ],
                                egui::Stroke::new(1.0_f32, ACCENT_BLUE),
                            );
                        }
                        let target = full_url.clone().unwrap_or_else(|| word.clone());
                        if resp.on_hover_text(&target).clicked() {
                            ctx.open_url(egui::OpenUrl::new_tab(target));
                        }
                    }
                }
            }
        }
        y += row.height;
    }
}

// ---------------------------------------------------------------------------
// Picker UI
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct PickerState {
    search: String,
    /// 0 = recent, 1..=9 = CATEGORIES index + 1.
    tab: usize,
    skin: u8,
    recent: Vec<String>,
    recent_loaded: bool,
}

impl Default for PickerState {
    fn default() -> Self {
        Self {
            search: String::new(),
            tab: 1, // Smileys first, like WhatsApp; recent is tab 0.
            skin: 0,
            recent: Vec::new(),
            recent_loaded: false,
        }
    }
}

fn emoji_cell(ui: &mut egui::Ui, seq: &str, tooltip: &str, cell: f32, glyph: f32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(cell, cell), egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, 8.0, BG_HOVER_SUBTLE);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    paint_emoji_centered(ui, rect, seq, glyph);
    resp.on_hover_text(tooltip).clicked()
}

/// Full WhatsApp-style emoji picker: search, category tabs, skin tone,
/// recent, virtualised grid. Returns the chosen sequence (skin applied).
pub fn render_emoji_picker(ui: &mut egui::Ui, height: f32) -> Option<String> {
    let state_id = egui::Id::new("wahadesk_emoji_picker_state");
    let mut state: PickerState = ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_insert_with(state_id, PickerState::default)
            .clone()
    });
    if !state.recent_loaded {
        state.recent = load_recent();
        state.recent_loaded = true;
    }
    let mut chosen: Option<String> = None;

    ui.vertical(|ui| {
        ui.set_height(height);
        // Search + skin-tone selector.
        ui.horizontal(|ui| {
            let search_w = (ui.available_width() - 6.0 * 30.0 - 12.0).max(140.0);
            ui.add_sized(
                [search_w, 32.0],
                egui::TextEdit::singleline(&mut state.search)
                    .hint_text("Cari emoji\u{2026}")
                    .font(font_regular(13.5)),
            );
            for (i, glyph) in SKIN_TAB_GLYPHS.iter().enumerate() {
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(28.0, 32.0), egui::Sense::click());
                if state.skin as usize == i {
                    ui.painter().rect_filled(rect, 8.0, BG_SELECTED);
                } else if resp.hovered() {
                    ui.painter().rect_filled(rect, 8.0, BG_HOVER_SUBTLE);
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                paint_emoji_centered(ui, rect, glyph, 20.0);
                if resp
                    .on_hover_text(if i == 0 {
                        "Warna kulit: bawaan"
                    } else {
                        "Warna kulit"
                    })
                    .clicked()
                {
                    state.skin = i as u8;
                }
            }
        });
        ui.add_space(4.0);

        // Category tabs (recent first, WhatsApp order).
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let tab_w = (ui.available_width() / 10.0).max(34.0);
            let mut tabs: Vec<(&str, &str)> = vec![("Terbaru", RECENT_TAB_GLYPH)];
            tabs.extend(CATEGORIES.iter().copied());
            for (i, (label, glyph)) in tabs.iter().enumerate() {
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(tab_w - 2.0, 36.0), egui::Sense::click());
                if state.tab == i && state.search.trim().is_empty() {
                    ui.painter().rect_filled(rect, 8.0, BG_SELECTED);
                    ui.painter().line_segment(
                        [
                            egui::pos2(rect.left() + 6.0, rect.bottom() - 2.0),
                            egui::pos2(rect.right() - 6.0, rect.bottom() - 2.0),
                        ],
                        egui::Stroke::new(2.0_f32, ACCENT_GREEN),
                    );
                } else if resp.hovered() {
                    ui.painter().rect_filled(rect, 8.0, BG_HOVER_SUBTLE);
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                paint_emoji_centered(ui, rect, glyph, 21.0);
                if resp.on_hover_text(*label).clicked() {
                    state.tab = i;
                    state.search.clear();
                }
            }
        });
        ui.add_space(2.0);

        // Entries for the current view: (sequence to insert, tooltip).
        let searching = !state.search.trim().is_empty();
        let entries: Vec<(String, String)> = if searching {
            search_entries(&state.search)
                .into_iter()
                .map(|i| {
                    let (_, seq, name) = PICKER_ENTRIES[i];
                    (
                        apply_skin_tone(seq, state.skin).to_string(),
                        name.to_string(),
                    )
                })
                .collect()
        } else if state.tab == 0 {
            if state.recent.is_empty() {
                // First run: show smileys instead of an empty recent tab.
                category_entries(0)
                    .into_iter()
                    .map(|i| {
                        let (_, seq, name) = PICKER_ENTRIES[i];
                        (
                            apply_skin_tone(seq, state.skin).to_string(),
                            name.to_string(),
                        )
                    })
                    .collect()
            } else {
                state
                    .recent
                    .iter()
                    .map(|seq| (seq.clone(), seq.clone()))
                    .collect()
            }
        } else {
            category_entries(state.tab - 1)
                .into_iter()
                .map(|i| {
                    let (_, seq, name) = PICKER_ENTRIES[i];
                    (
                        apply_skin_tone(seq, state.skin).to_string(),
                        name.to_string(),
                    )
                })
                .collect()
        };

        let label = if searching {
            format!("Hasil pencarian ({})", entries.len())
        } else if state.tab == 0 && state.recent.is_empty() {
            "Senyum & Emosi".to_string()
        } else if state.tab == 0 {
            "Terbaru".to_string()
        } else {
            CATEGORIES[state.tab - 1].0.to_string()
        };
        ui.label(rich_semibold(label, 12.0, TEXT_SECONDARY));
        ui.add_space(2.0);

        let grid_h = (height - 32.0 - 40.0 - 24.0 - 16.0).max(80.0);
        if entries.is_empty() {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                ui.label(rich_regular(
                    "Tidak ada emoji yang cocok.",
                    13.0,
                    TEXT_SECONDARY,
                ));
            });
        } else {
            let cell = 44.0f32;
            let cols = ((ui.available_width() / cell).floor() as usize).max(4);
            let rows = entries.len().div_ceil(cols);
            egui::ScrollArea::vertical()
                .id_salt("wahadesk_emoji_grid")
                .max_height(grid_h)
                .auto_shrink([false, false])
                .show_rows(ui, cell, rows, |ui, row_range| {
                    for row in row_range {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            for col in 0..cols {
                                let idx = row * cols + col;
                                if idx >= entries.len() {
                                    break;
                                }
                                let (seq, name) = &entries[idx];
                                if emoji_cell(ui, seq, name, cell, 30.0) {
                                    chosen = Some(seq.clone());
                                }
                            }
                        });
                    }
                });
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(rich_regular("Emoji: Twemoji (CC BY 4.0)", 10.0, TEXT_DIM));
        });
    });

    if let Some(seq) = &chosen {
        push_recent(&mut state.recent, seq);
        save_recent(&state.recent);
    }
    ui.ctx().data_mut(|d| d.insert_temp(state_id, state));
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emoji_segs(text: &str) -> Vec<&str> {
        parse_segments(text)
            .into_iter()
            .filter_map(|s| match s {
                Segment::Emoji(e) => Some(e),
                Segment::Text(_) => None,
            })
            .collect()
    }

    #[test]
    fn zwj_skin_flag_keycap_stay_whole() {
        let text = "halo \u{1f469}\u{200d}\u{1f4bb} \u{1f44d}\u{1f3fd} \
                    \u{1f1ee}\u{1f1e9} 1\u{fe0f}\u{20e3} \
                    \u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467} \
                    \u{1f3f4}\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f} \
                    \u{2764}\u{fe0f}!";
        let segs = emoji_segs(text);
        assert_eq!(segs.len(), 7, "{segs:?}");
        assert_eq!(segs[0], "\u{1f469}\u{200d}\u{1f4bb}");
        assert_eq!(segs[1], "\u{1f44d}\u{1f3fd}");
        assert_eq!(segs[2], "\u{1f1ee}\u{1f1e9}");
        assert_eq!(segs[3], "1\u{fe0f}\u{20e3}");
        assert_eq!(segs[5].chars().count(), 7);
    }

    #[test]
    fn bare_digits_and_symbols_stay_text() {
        assert!(emoji_segs("harga 123 #tag *penting* (c) 2026").is_empty());
        assert!(!contains_emoji("rapat jam 10.30 di #kantor"));
        assert!(contains_emoji("siap \u{1f525}"));
    }

    #[test]
    fn adjacent_emoji_split_correctly() {
        let segs = emoji_segs("\u{1f600}\u{1f602}\u{2764}\u{fe0f}\u{1f525}");
        assert_eq!(segs.len(), 4);
    }

    #[test]
    fn every_picker_entry_has_a_sprite() {
        for (_, seq, name) in PICKER_ENTRIES {
            assert!(sprite_cell(seq).is_some(), "no sprite for {name}");
        }
        assert!(PICKER_ENTRIES.len() > 1_800);
        for cat in 0..CATEGORIES.len() {
            assert!(!category_entries(cat).is_empty(), "empty category {cat}");
        }
    }

    #[test]
    fn search_english_and_indonesian() {
        assert!(!search_entries("grinning").is_empty());
        assert!(!search_entries("tertawa").is_empty());
        assert!(!search_entries("hati").is_empty());
        assert!(!search_entries("indonesia").is_empty());
        assert!(search_entries("zzzzqqqq").is_empty());
        let hits = search_entries("red heart");
        assert!(hits.iter().all(|&i| PICKER_ENTRIES[i].2.contains("heart")));
    }

    #[test]
    fn skin_tone_variants_apply() {
        let thumb = "\u{1f44d}";
        assert_eq!(apply_skin_tone(thumb, 0), thumb);
        assert_eq!(apply_skin_tone(thumb, 3), "\u{1f44d}\u{1f3fd}");
        assert_eq!(apply_skin_tone("\u{1f600}", 3), "\u{1f600}");
        assert!(sprite_cell(apply_skin_tone(thumb, 5)).is_some());
    }

    #[test]
    fn emoji_only_detection() {
        assert_eq!(emoji_only_count("\u{1f525}"), Some(1));
        assert_eq!(emoji_only_count("\u{1f525} \u{1f525}\u{1f525}"), Some(3));
        assert_eq!(emoji_only_count("api \u{1f525}"), None);
        assert_eq!(emoji_only_count("halo"), None);
    }

    #[test]
    fn recent_dedupes_and_caps() {
        let mut recent = vec!["a".to_string(), "b".to_string()];
        push_recent(&mut recent, "b");
        assert_eq!(recent, vec!["b".to_string(), "a".to_string()]);
        for i in 0..60 {
            push_recent(&mut recent, &format!("e{i}"));
        }
        assert_eq!(recent.len(), 48);
    }
}
