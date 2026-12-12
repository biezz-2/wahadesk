# Emoji artwork attribution

WahaDesk's emoji are **not** WhatsApp/Meta artwork. No proprietary emoji
set is bundled, copied, or extracted in this project.

## Twemoji (graphics)

The bundled sprite atlas (`twemoji-atlas.png`) is derived from
[Twemoji](https://github.com/jdecked/twemoji) v17.0.3, the open emoji
graphics set originally created by Twitter, Inc. and contributors.

- Licence: Creative Commons Attribution 4.0 International (CC BY 4.0),
  https://creativecommons.org/licenses/by/4.0/
- Full licence text: `LICENSE-GRAPHICS` in this directory.
- Attribution is also shown in the app's emoji picker
  ("Emoji: Twemoji (CC BY 4.0)").

### Adaptations made

Per CC BY 4.0, the following changes were made to the original graphics:

1. The individual 72x72 PNG files were resized to 64x64 and packed into a
   single sprite atlas (`twemoji-atlas.png`).
2. The atlas was quantised to a 256-colour palette to keep the bundled
   size small (flat-colour artwork; visually equivalent at chat sizes).
3. Only sprites reachable from Unicode Emoji 17.0 sequences are included.

Regenerate with `scripts/generate_emoji_assets.py` (pinned inputs:
Twemoji v17.0.3 archive + Unicode `emoji-test.txt`).

## Unicode emoji data (names, categories, order)

Picker names, categories, and ordering come from Unicode Emoji 17.0
`emoji-test.txt` (https://www.unicode.org/Public/17.0.0/emoji/emoji-test.txt),
used under the Unicode License
(https://www.unicode.org/terms_of_use.html). CLDR short names are shown as
picker tooltips/search terms.

## Fallback fonts

Emoji newer than the bundled set, and text in the composer input field,
fall back to the operating system's emoji font (e.g. Segoe UI Emoji on
Windows, Noto Color Emoji on Linux). Those fonts are loaded from the OS
at runtime and are not redistributed with WahaDesk.
