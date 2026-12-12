# WahaDesk — Catatan Deviasi Desain (`docs/DEVIATIONS.md`)

Sesuai §0 ("Sumber kebenaran visual: `Design/whatsapp-web-ui.figcraft` lewat FigCraft MCP. Bila angka di dokumen ini beda dari desain, desain yang menang; catat di `docs/DEVIATIONS.md`"), setiap selisih antara spesifikasi tertulis v3, desain FigCraft, dan kode tercatat di bawah ini.

| ID | Lokasi / Layar | Nilai di Dokumen v3 / Kode Lama | Nilai Aktual di `Design/whatsapp-web-ui.figcraft` | Keputusan |
| :--- | :--- | :--- | :--- | :--- |
| `DEV-01` | Layar 01 (`Login`) — Radius Kartu | `ui/login_loading.rs` memakai `corner_radius(25)` | `Download Promo Card` (`[906]`) & `Main Login Card` (`[915]`) memakai `radii: [24.0, 24.0, 24.0, 24.0]` | Ikuti desain FigCraft (`24px`, akan diterapkan di F3-03/F3-04). |
| `DEV-02` | Layar 01 (`Login`) — Ukuran QR Box | `ui/login_loading.rs` menulis komentar `228x228` namun gambar `240x240` | `QR Code Box` (`[937]`) berukuran `240×240`, stroke `1px #E9EDEF` | Ikuti desain FigCraft (`240×240`, diterapkan di F3-04). |
| `DEV-03` | Layar 07 (`Diarsipkan`) — Badge Unread | Daftar chat utama memakai `ACCENT_GREEN #21C063` | Layar 07 (`[3222]`, `[3232]`, `[3242]`, `[3252]`) memakai `#25D366` (`BRAND_WA_GREEN`) | Sudah selaras dengan Keputusan D4 di v3. |
| `DEV-04` | Layar 14–16 (`Media Hub`) — Warna Teks Tab Aktif | `ui/media_hub.rs` memakai `ACTIVE_PILL_TEXT (#D9FDD3)` | Layar 14–16 (`[4203]` dll.) memakai `#21C063` SemiBold pada latar `#103529` (`r=16`) | Ikuti desain FigCraft (`#21C063`, diterapkan di F7-01). |
| `DEV-05` | Tipografi — Keluarga Font | v3 F1-02 menyebut bundel `Inter` 4 bobot | `document.json` memakai `Roboto` (Layar 01–04, 06, 12–13) dan `Inter` (Layar 07–11, 14–16) dengan bobot Regular/Medium/SemiBold/Bold | Gunakan `Inter` 4 bobot sebagai font UI tunggal yang konsisten (sesuai F1-02) dengan skala ukuran persis dari `docs/design-tokens.json`. |
