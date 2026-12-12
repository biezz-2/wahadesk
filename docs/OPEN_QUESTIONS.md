# WahaDesk — Open Questions & Catatan Lingkungan (`docs/OPEN_QUESTIONS.md`)

Hal-hal yang belum bisa diverifikasi langsung atau memerlukan keputusan lanjutan dicatat di sini sesuai §0 (aturan #10), dengan asumsi paling aman diterapkan sementara.

| ID | Fase | Pertanyaan / Kendala | Asumsi Paling Aman yang Dipakai | Status |
| :--- | :--- | :--- | :--- | :--- |
| `OQ-01` | F0 | Tool `run_command` / `file.exportLayers` di FigCraft MCP (`http_http___127.0.0.1_8767_mcp`) tidak aktif pada token OmniGate saat ini sehingga ekspor PNG langsung dari server FigCraft tidak dapat dipanggil lewat MCP. | `Design/whatsapp-web-ui.figcraft` diverifikasi cocok 100% dengan kanvas live (`cx=5280.0, cy=1470.0`). Golden PNG `1440×900` dirender deterministik dari `document.json` (SVG → headless Edge) dan disimpan ke `docs/golden/`. Bila nanti `file.exportLayers` diaktifkan di OmniGate, golden PNG dapat diregenerasi ulang. | Terbuka |
| `OQ-02` | F0 / F10 | Mesin pengembangan Windows sebelumnya belum memiliki Visual Studio Build Tools (`link.exe`), sehingga F0 dijalankan dengan toolchain `gnu`. | Visual Studio Community 2026 (`Desktop development with C++`) telah dipasang oleh pengguna; mulai F1 seluruh build dan test berjalan langsung pada target default `1.100.1-x86_64-pc-windows-msvc`. | Selesai |
| `OQ-03` | F0 | Direktori workspace sebelumnya bukan repositori Git sehingga tidak ada remote origin untuk membuat PR otomatis. | Repo Git lokal diinisialisasi (`main` sebagai snapshot pra-F0, satu cabang per fase dimulai dari `feat/f0-baseline`). Remote Git dapat ditambahkan pengguna kapan saja. | Terbuka |
| `OQ-04` | F4 / F6 / F9 / F10 | Layar baru L17–L27 (§3.8) harus didesain dulu di FigCraft sebelum dikodekan. | Terverifikasi aktif via OmniGate `invoke_write` pada `http_http___127.0.0.1_8767_mcp::run_command` (`node.create`). L26 sudah dibuat di kanvas FigCraft (`id=25769803777`), dan L17–L25 + L27 dibuat langsung sebelum masing-masing fase terkait. | Selesai |
