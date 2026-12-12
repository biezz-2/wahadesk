# Dokumentasi Privasi & Keamanan Asisten AI WahaDesk (`docs/ASSISTANT_PRIVACY.md`)

**Terkait:** `D2`, `D7`, `D9`, `F8-01..F8-08`, `F9-S01..F9-S10`, `F9-M01`, `F11-05`.

## 1. Prinsip Dasar ("Default Off, Least Privilege")

- **Default Mati (`D2`):** Asisten AI tidak aktif saat pertama kali WahaDesk dipasang. Tidak ada satu pun isi chat yang dikirim ke penyedia AI sebelum pengguna mengaktifkannya secara eksplisit.
- **Semua Alat Tulis Default Mati:** Bahkan setelah Asisten dinyalakan, hanya alat baca (`T01`–`T06`), draf (`T10` — hanya mengisi composer, tidak mengirim), dan pengingat lokal (`T11` — mode Tanya) yang aktif. Seluruh alat tulis (`T12`–`T17`) tetap **Mati** hingga pengguna menyalakannya secara sadar.
- **Alat Mati Tidak Dikirim ke Model (`F9-S09`):** Definisi alat yang berstatus Mati tidak disertakan sama sekali di payload API LLM.
- **Alat Destruktif Tidak Pernah Disediakan:** Asisten tidak memiliki alat untuk menghapus pesan/chat, mengeluarkan anggota/keluar grup, memblokir kontak, memposting status, menelepon, membuka URL, membaca filesystem bebas, menjalankan perintah shell, atau mengubah kebijakan keamanan.

## 2. Data Apa yang Keluar & Persetujuan Penyedia (`F8-07`)

- Sebelum pemakaian pertama untuk setiap penyedia, Setelan menampilkan URL endpoint akhir (`{base}/chat/completions` untuk OpenAI-compatible atau `{base}/v1/messages` untuk Anthropic-compatible) beserta ringkasan data yang dikirim.
- **HTTPS Wajib:** Koneksi HTTP tidak terenkripsi ditolak kecuali untuk server lokal di loopback (`127.0.0.1` / `localhost`, seperti Ollama atau LM Studio) agar pengguna dapat menjalankan model sepenuhnya lokal tanpa data meninggalkan komputer.
- **API Key di Windows Credential Manager (`F8-04`):** API key disimpan di OS Keyring; database SQLite lokal hanya menyimpan `secret_ref`.
- **Redaksi Otomatis (`F9-S07`, default aktif):** Kode OTP, nomor kartu pembayaran (verifikasi Luhn), dan token Bearer/API disensor (`[OTP-TERENSOR]`, `[KARTU-TERENSOR]`, `[TOKEN-TERENSOR]`) sebelum dikirim ke penyedia AI.

## 3. Cakupan & Pengecualian Ketat (`D9`, `F9-S05`)

Pengguna memilih cakupan: *Chat yang dibuka*, *Chat terpilih*, atau *Semua chat*. Apa pun cakupannya, Asisten **selalu mengecualikan**:
1. **Chat terkunci** (`is_locked = 1`),
2. **Chat dengan Advanced Chat Privacy** (terdeteksi atau terdaftar di daftar pengecualian manual),
3. **Pesan sekali lihat** (*view-once* — tidak pernah disimpan di database lokal),
4. **Pesan sementara yang sudah kedaluwarsa** (dihapus lokal beserta indeks FTS-nya).

## 4. Proteksi Prompt Injection & Penandaan Taint (`F9-S01`..`F9-S10`)

- Seluruh isi chat, nama kontak, dokumen, dan hasil web diperlakukan sebagai **data tak tepercaya**.
- **Taint Tracking (`F9-S02`):** Begitu sebuah sesi membaca konten tak tepercaya, setiap permintaan alat tulis **wajib konfirmasi manusia** melalui Kartu Persetujuan (`F9-S03`), walaupun mode alat tersebut disetel *Otomatis*.
- **Kartu Persetujuan (`F9-S03`):** Menampilkan nama dan nomor lengkap penerima, isi pesan utuh tanpa dipotong, peringatan karakter tersembunyi (zero-width / bidi override), serta chat sumber, dengan tombol default aman pada **Batal**.
- **Batas Kirim & Kill Switch (`F9-S04`):** Maksimal 5 kiriman/menit dan 30 kiriman/hari, strictly 1 penerima per panggilan (anti-broadcast), ditambah tombol global **Hentikan Asisten (Kill Switch)**.
- **Tanpa Auto-Load URL (`F9-S06`):** Gambar markdown remote dinetralkan agar keluaran model tidak dapat memicu permintaan HTTP pelacak diam-diam.
- **Log Audit Lokal (`F9-S08`):** Setiap pemanggilan alat mencatat waktu, nama alat, ringkasan argumen, keputusan (`auto`/`approved`/`rejected`/`denied`), hasil, dan penyedia; dapat dilihat dan dihapus kapan saja di Setelan.

## 5. Server MCP Lokal Opsional (`F9-M01`, `D7`)

- Default **Mati** (`assistant_mcp_server = false`).
- Saat dinyalakan, hanya mendengarkan di **`127.0.0.1`**, memakai **Bearer token acak 256-bit** baru tiap sesi, memvalidasi header **`Origin`**, memakai registri alat + taint engine + audit log yang sama persis, dan selalu melempar konfirmasi tindakan tulis ke jendela UI WahaDesk.
