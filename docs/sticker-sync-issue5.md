# Sinkronisasi Stiker (Issue 5)

## Akar masalah lama

Drawer hanya berisi stiker yang pernah lewat sebagai pesan, dengan cap
berlapis: history 40/batch, endpoint LIMIT 60 tanpa filter sesi/pagination,
worker 40 pertama sekuensial dengan kegagalan senyap. Semua unduhan
ditandai is_favorite=1. RecentStickers/FavoriteStickers HistorySync dan
app-state favoriteSticker/removeRecentSticker diabaikan.

## Sumber sinkronisasi sekarang

| Sumber | Kategori |
|---|---|
| HistorySync RecentStickers | Terbaru |
| HistorySync FavoriteStickers | Favorit |
| App-state favoriteSticker (index[1]=base64 SHA-256 file) | Favorit/unfavorit |
| App-state removeRecentSticker (guard lastStickerSentTS) | Hapus Terbaru |
| StickerMessage live/history (termasuk Lottie) | Semua; kiriman sendiri Terbaru |
| StickerPackMessage -> FetchStickerPack(packID) | Paket (isi lengkap) |
| Kirim dari drawer/impor | Terbaru |

whatsmeow hanya mengirim event app-state full-sync bila
EmitAppStateEventsOnFullSync=true (diaktifkan engine), dan hanya mutasi
SET sebagai events.AppState; unfavorit normal SET isFavorite=false.

## Batas protokol yang jujur

Tidak ada API WhatsApp/whatsmeow untuk mendaftar semua sticker pack
terpasang di HP. FetchStickerPack hanya untuk pack ID yang diketahui.
Pack yang tidak pernah terungkap ke perangkat tertaut tidak bisa didaftar;
UI tab Paket menyatakan ini apa adanya.

## Cache persisten dan kegagalan

File media/stickers/<sha256>.<ext>; sticker_library (relasi per sesi);
sticker_packs/sticker_pack_items; sticker_pending (metadata + attempts +
error terakhir). Refresh POST /api/{session}/stickers/refresh berjalan di
latar (retry pending + refetch pack dikenal), selesai via WS
stickers.updated. Gagal/pending tampil sebagai placeholder + error.
Migrasi legacy is_favorite=1 menjadi Terbaru saja; favorit asli dipulihkan
sinkronisasi berikutnya.

## Pagination / lazy load

GET /api/{session}/stickers?limit&offset&category=all|recent|favorite|pack
-> items, packs, total, hasMore, counts. Halaman maks 500, total tanpa cap.
Worker mengambil semua halaman, decode paralel terbatas batch progresif.
Drawer per kategori dengan tampil-bertahap. Engine unduh paralel 6 tanpa cap.

## Kirim stiker

Bytes cache + mimetype asli; animasi/Lottie/dimensi diteruskan bila dikenal.
Mode demo: stiker sintetis per kategori, kirim lokal tanpa jaringan.
