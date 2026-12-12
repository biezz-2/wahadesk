use crate::theme::*;
use crate::ui::icons::{inline_icon, Icon};
use eframe::egui;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;


/// Klasifikasi media visual untuk bubble, pratinjau, dan viewer.
///
/// Satu sumber kebenaran agar foto/video/GIF tidak ditebak ulang dari
/// placeholder teks di tiap tempat (akar preview yang tidak konsisten).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum MediaKind {
    Photo,
    Video,
    /// GIF WhatsApp umumnya berkas MP4 dengan `GifPlayback`; GIF berkas
    /// `.gif` juga masuk sini dan dianimasikan dari frame-nya.
    Gif,
    Sticker,
    #[default]
    Other,
}

impl MediaKind {
    pub(crate) fn from_msg_type(msg_type: &str, body: &str, mime: Option<&str>) -> Self {
        let mime = mime.unwrap_or("").trim().to_ascii_lowercase();
        match msg_type.trim().to_ascii_lowercase().as_str() {
            "image" | "photo" | "picture" => {
                if mime.starts_with("image/gif") {
                    Self::Gif
                } else {
                    Self::Photo
                }
            }
            "video" => Self::Video,
            "gif" => Self::Gif,
            "sticker" => Self::Sticker,
            // Tipe teks eksplisit bukan media, walau body diawali
            // placeholder seperti "[Foto]". Fallback placeholder di
            // bawah hanya untuk tipe tak dikenal/kosong (WAHA lama).
            "text" | "chat" | "conversation" | "extended_text" => Self::Other,
            _ => {
                let body = body.trim_start();
                if body.starts_with("[Video]") {
                    Self::Video
                } else if body.starts_with("[GIF]") {
                    Self::Gif
                } else if body.starts_with("[Foto]") || body.starts_with("[Gambar]") {
                    Self::Photo
                } else if body.starts_with("[Stiker]") {
                    Self::Sticker
                } else if mime.starts_with("video/") {
                    Self::Video
                } else if mime.starts_with("image/gif") {
                    Self::Gif
                } else if mime.starts_with("image/") {
                    Self::Photo
                } else {
                    Self::Other
                }
            }
        }
    }

    /// Klasifikasi berkas lokal. Ekstensi menang untuk format yang jelas;
    /// petunjuk tipe pesan dipakai untuk MP4-GIF dan ekstensi tak dikenal
    /// (mis. `.bin` dari mime kosong) agar viewer tetap mencoba jalur yang
    /// benar dan gagal secara jujur bila codec tidak didukung.
    pub(crate) fn from_path(path: &Path, hint: Self) -> Self {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match ext.as_str() {
            "jpg" | "jpeg" | "png" | "webp" => Self::Photo,
            "gif" => Self::Gif,
            "mp4" | "webm" | "mov" | "mkv" | "avi" | "3gp" | "3gpp" | "m4v" => {
                if hint == Self::Gif {
                    Self::Gif
                } else {
                    Self::Video
                }
            }
            _ => hint,
        }
    }

    pub(crate) fn is_visual(self) -> bool {
        matches!(self, Self::Photo | Self::Video | Self::Gif | Self::Sticker)
    }

    /// Foto/video/GIF punya JPEGThumbnail tertanam di proto WhatsApp,
    /// jadi pratinjau bubble cukup meminta thumbnail, bukan berkas penuh.
    /// Stiker tidak punya thumbnail terpisah; berkas WebP-nya sendiri kecil.
    pub(crate) fn thumb_only_for_preview(self) -> bool {
        matches!(self, Self::Photo | Self::Video | Self::Gif)
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Photo => "Foto",
            Self::Video => "Video",
            Self::Gif => "GIF",
            Self::Sticker => "Stiker",
            Self::Other => "Media",
        }
    }
}

/// Caption bersih untuk bubble dan viewer: placeholder tipe dibuang,
/// caption asli dipertahankan. Engine menyimpan foto sebagai caption
/// polos, video/GIF sebagai `[Video] caption` / `[GIF] caption`.
pub(crate) fn media_caption(msg_type: &str, body: &str) -> String {
    let kind = MediaKind::from_msg_type(msg_type, body, None);
    if !kind.is_visual() {
        return body.to_string();
    }
    let trimmed = body.trim();
    for prefix in ["[Foto]", "[Gambar]", "[Video]", "[GIF]", "[Stiker]"] {
        if trimmed == prefix {
            return String::new();
        }
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            // Hanya buang awalan bila diikuti spasi/baris baru, agar caption
            // yang kebetulan diawali teks serupa tidak terpotong.
            if rest.starts_with(char::is_whitespace) {
                return rest.trim().to_string();
            }
        }
    }
    trimmed.to_string()
}

/// Durasi video untuk badge bubble/viewer. `None`/0/negatif = tidak
/// diketahui, jangan tampilkan `0:00` yang menyesatkan.
pub(crate) fn format_media_duration(duration_s: Option<i64>) -> Option<String> {
    let total = duration_s.filter(|d| *d > 0)?;
    let (h, m, sec) = (total / 3600, (total % 3600) / 60, total % 60);
    Some(if h > 0 {
        format!("{h}:{m:02}:{sec:02}")
    } else {
        format!("{m}:{sec:02}")
    })
}

pub(crate) fn format_elapsed_duration(elapsed_s: f32, total_s: Option<f32>) -> String {
    let fmt = |v: f32| {
        let total = v.max(0.0) as i64;
        format_media_duration(Some(total.max(1))).unwrap_or_else(|| "0:00".to_string())
    };
    // 0 detik tetap ditampilkan sebagai 0:00 pada posisi putar.
    let cur = if elapsed_s < 1.0 {
        "0:00".to_string()
    } else {
        fmt(elapsed_s)
    };
    match total_s.filter(|t| *t > 0.5) {
        Some(total) => format!("{cur} / {}", fmt(total)),
        None => cur,
    }
}

/// State pratinjau per pesan. Kegagalan TIDAK permanen: pengguna bisa
/// mencoba lagi manual, tetapi auto-fetch tidak mengulang yang gagal
/// terus-menerus setiap batch pesan dimuat.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum MediaPreviewState {
    #[default]
    NotRequested,
    Loading,
    Ready,
    Failed(String),
}

impl MediaPreviewState {
    pub(crate) fn can_request(&self, manual: bool) -> bool {
        match self {
            Self::NotRequested => true,
            Self::Failed(_) => manual,
            Self::Loading | Self::Ready => false,
        }
    }

    /// Mulai permintaan bila diizinkan; kembalikan `true` bila pemanggil
    /// benar-benar harus mengirim FetchMedia.
    pub(crate) fn begin(&mut self, manual: bool) -> bool {
        if self.can_request(manual) {
            *self = Self::Loading;
            true
        } else {
            false
        }
    }

    pub(crate) fn mark_ready(&mut self) {
        *self = Self::Ready;
    }

    pub(crate) fn mark_failed(&mut self, error: String) {
        *self = Self::Failed(error);
    }

    pub(crate) fn is_loading(&self) -> bool {
        matches!(self, Self::Loading)
    }

    pub(crate) fn error(&self) -> Option<&str> {
        match self {
            Self::Failed(e) => Some(e),
            _ => None,
        }
    }
}

struct VideoFrame {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
    frame_idx: u64,
}

pub struct InAppMediaViewer {
    pub open: bool,
    pub path: Option<PathBuf>,
    pub title: String,
    pub caption: String,
    pub is_video: bool,
    pub kind: MediaKind,
    pub duration_secs: Option<f32>,
    pub zoom: f32,
    pub paused: bool,
    pub muted: bool,
    pub error: Option<String>,
    pub elapsed_secs: f32,

    // Photo texture (full resolution)
    photo_texture: Option<egui::TextureHandle>,

    // Streaming video state (decoded via ffmpeg -> RGBA frames)
    video_texture: Option<egui::TextureHandle>,
    last_uploaded_frame: u64,
    latest_frame: Arc<Mutex<Option<VideoFrame>>>,
    stop_flag: Arc<AtomicBool>,
    pause_flag: Arc<AtomicBool>,
    finished_flag: Arc<AtomicBool>,
    error_slot: Arc<Mutex<Option<String>>>,
    duration_slot: Arc<Mutex<Option<f32>>>,
    audio_temp_wav: Option<PathBuf>,
    // Animated .gif frames (decoded natively, no ffmpeg needed)
    gif_frames: Vec<(egui::ColorImage, Duration)>,
    gif_frame_idx: usize,
    gif_frame_started: Option<Instant>,
}

impl Default for InAppMediaViewer {
    fn default() -> Self {
        Self {
            open: false,
            path: None,
            title: String::new(),
            caption: String::new(),
            is_video: false,
            kind: MediaKind::Other,
            duration_secs: None,
            zoom: 1.0,
            paused: false,
            muted: false,
            error: None,
            elapsed_secs: 0.0,
            photo_texture: None,
            video_texture: None,
            last_uploaded_frame: 0,
            latest_frame: Arc::new(Mutex::new(None)),
            stop_flag: Arc::new(AtomicBool::new(true)),
            pause_flag: Arc::new(AtomicBool::new(false)),
            finished_flag: Arc::new(AtomicBool::new(false)),
            error_slot: Arc::new(Mutex::new(None)),
            duration_slot: Arc::new(Mutex::new(None)),
            audio_temp_wav: None,
            gif_frames: Vec::new(),
            gif_frame_idx: 0,
            gif_frame_started: None,
        }
    }
}

impl InAppMediaViewer {
    pub fn open_media(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        title: String,
        caption: String,
        is_video_hint: bool,
    ) {
        let hint = if is_video_hint {
            MediaKind::Video
        } else {
            MediaKind::Other
        };
        self.open_media_kind(ctx, path, title, caption, hint, None);
    }

    pub(crate) fn open_media_kind(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        title: String,
        caption: String,
        hint: MediaKind,
        duration_s: Option<i64>,
    ) {
        self.close();

        let kind = MediaKind::from_path(&path, hint);
        // Berkas .gif dianimasikan native; GIF WhatsApp (MP4) dan video
        // diputar lewat ffmpeg. Foto/stiker didekode image crate.
        let is_gif_file = kind == MediaKind::Gif
            && path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("gif"))
                .unwrap_or(false);
        let is_video = matches!(kind, MediaKind::Video | MediaKind::Gif) && !is_gif_file;

        self.open = true;
        self.path = Some(path.clone());
        self.title = title;
        self.caption = caption;
        self.kind = kind;
        self.is_video = is_video;
        self.duration_secs = duration_s.filter(|d| *d > 0).map(|d| d as f32);
        self.zoom = 1.0;
        self.paused = false;
        // GIF WhatsApp tidak bersuara; jangan ekstrak audio untuknya.
        self.muted = kind == MediaKind::Gif;
        self.error = None;
        self.elapsed_secs = 0.0;
        self.last_uploaded_frame = 0;
        self.gif_frames.clear();
        self.gif_frame_idx = 0;
        self.gif_frame_started = None;

        if is_video {
            self.start_video_stream(ctx.clone(), path);
        } else if is_gif_file {
            match decode_gif_frames(&path) {
                Ok(frames) if !frames.is_empty() => {
                    self.duration_secs = Some(
                        frames.iter().map(|(_, d)| d.as_secs_f32()).sum::<f32>(),
                    )
                    .filter(|d| *d > 0.0);
                    self.photo_texture = Some(ctx.load_texture(
                        "inapp_gif_viewer",
                        frames[0].0.clone(),
                        egui::TextureOptions::LINEAR,
                    ));
                    self.gif_frames = frames;
                    self.gif_frame_started = Some(Instant::now());
                }
                Ok(_) => {
                    self.error = Some(
                        "GIF tidak memiliki frame yang bisa ditampilkan. Buka file eksternal untuk memutarnya."
                            .to_string(),
                    );
                }
                Err(e) => {
                    self.error = Some(format!(
                        "Gagal mendekode GIF di dalam aplikasi: {e}. Buka file eksternal untuk memutarnya."
                    ));
                }
            }
        } else {
            match std::fs::read(&path) {
                Ok(bytes) => match decode_photo(&bytes) {
                    Ok(color) => {
                        self.photo_texture = Some(ctx.load_texture(
                            "inapp_photo_viewer",
                            color,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                    Err(e) => {
                        self.error = Some(format!(
                            "Format foto tidak didukung di dalam aplikasi ({e}). Buka file eksternal untuk melihatnya."
                        ));
                    }
                },
                Err(e) => {
                    self.error = Some(format!("File tidak ditemukan: {e}"));
                }
            }
        }
    }

    pub fn close(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        self.open = false;
        self.muted = false;
        self.paused = false;
        self.photo_texture = None;
        self.video_texture = None;
        self.gif_frames.clear();
        self.gif_frame_started = None;
        if let Ok(mut guard) = self.latest_frame.lock() {
            *guard = None;
        }
        stop_windows_audio();
        if let Some(wav) = self.audio_temp_wav.take() {
            let _ = std::fs::remove_file(wav);
        }
    }

    fn start_video_stream(&mut self, ctx: egui::Context, path: PathBuf) {
        let Some(ffmpeg) = locate_ffmpeg() else {
            self.error = Some(
                "ffmpeg tidak ditemukan, jadi codec video tidak bisa diputar di dalam aplikasi. Buka file eksternal untuk memutarnya dengan pemutar sistem."
                    .to_string(),
            );
            return;
        };

        let stop_flag = Arc::new(AtomicBool::new(false));
        let pause_flag = Arc::new(AtomicBool::new(false));
        let finished_flag = Arc::new(AtomicBool::new(false));
        let latest_frame = Arc::new(Mutex::new(None));
        let error_slot = Arc::new(Mutex::new(None));
        let duration_slot = Arc::new(Mutex::new(self.duration_secs));

        self.stop_flag = stop_flag.clone();
        self.pause_flag = pause_flag.clone();
        self.finished_flag = finished_flag.clone();
        self.latest_frame = latest_frame.clone();
        self.error_slot = error_slot.clone();
        self.duration_slot = duration_slot.clone();

        // Extract audio WAV in background for native Windows MCI audio playback (if not muted)
        if !self.muted {
            let wav_path =
                std::env::temp_dir().join(format!("wahadesk_vid_audio_{}.wav", std::process::id()));
            self.audio_temp_wav = Some(wav_path.clone());
            let ffmpeg_a = ffmpeg.clone();
            let path_a = path.clone();
            let stop_a = stop_flag.clone();
            thread::spawn(move || {
                let mut cmd = Command::new(&ffmpeg_a);
                cmd.args(["-y", "-loglevel", "error", "-i"])
                    .arg(&path_a)
                    .args(["-vn", "-ac", "2", "-ar", "44100", "-f", "wav"])
                    .arg(&wav_path)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
                #[cfg(target_os = "windows")]
                cmd.creation_flags(CREATE_NO_WINDOW);
                if let Ok(st) = cmd.status() {
                    if st.success() && !stop_a.load(Ordering::SeqCst) {
                        play_windows_audio(&wav_path);
                    }
                }
            });
        }

        // Probe target dimensions (scale to max 864px width, even height)
        // and total duration for the progress label.
        thread::spawn(move || {
            let (out_w, out_h, probed_duration) =
                probe_video_info(&ffmpeg, &path).unwrap_or((640, 360, None));
            if let Some(d) = probed_duration {
                if let Ok(mut slot) = duration_slot.lock() {
                    *slot = Some(d);
                }
            }
            let frame_bytes = out_w * out_h * 4;
            let fps = 24.0_f64;
            let frame_dur = Duration::from_secs_f64(1.0 / fps);

            let mut cmd = Command::new(&ffmpeg);
            cmd.args(["-loglevel", "error", "-i"])
                .arg(&path)
                .args([
                    "-vf",
                    &format!("scale={out_w}:{out_h},fps=24"),
                    "-f",
                    "rawvideo",
                    "-pix_fmt",
                    "rgba",
                    "-",
                ])
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            #[cfg(target_os = "windows")]
            cmd.creation_flags(CREATE_NO_WINDOW);

            let mut child = match cmd.spawn() {
                Ok(c) => c,
                Err(e) => {
                    if let Ok(mut err) = error_slot.lock() {
                        *err = Some(format!("Gagal menjalankan pemutar video: {e}"));
                    }
                    ctx.request_repaint();
                    return;
                }
            };

            let Some(mut stdout) = child.stdout.take() else {
                let _ = child.kill();
                return;
            };
            // Tampung ekor stderr ffmpeg agar kegagalan codec bisa
            // dilaporkan jujur, bukan spinner/replay kosong.
            let stderr_tail = Arc::new(Mutex::new(Vec::<String>::new()));
            if let Some(mut stderr) = child.stderr.take() {
                let tail = stderr_tail.clone();
                thread::spawn(move || {
                    use std::io::BufRead;
                    let reader = std::io::BufReader::new(&mut stderr);
                    for line in reader.lines().map_while(Result::ok) {
                        if let Ok(mut guard) = tail.lock() {
                            guard.push(line);
                            if guard.len() > 8 {
                                guard.remove(0);
                            }
                        }
                    }
                });
            }

            let mut buf = vec![0u8; frame_bytes];
            let mut idx: u64 = 0;

            loop {
                if stop_flag.load(Ordering::SeqCst) {
                    break;
                }
                while pause_flag.load(Ordering::SeqCst) {
                    if stop_flag.load(Ordering::SeqCst) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(40));
                }
                if stop_flag.load(Ordering::SeqCst) {
                    break;
                }

                let t0 = Instant::now();
                if stdout.read_exact(&mut buf).is_err() {
                    if idx == 0 && !stop_flag.load(Ordering::SeqCst) {
                        // Tidak ada satu frame pun: codec tidak didukung
                        // ffmpeg lokal atau berkas rusak.
                        thread::sleep(Duration::from_millis(60));
                        let detail = stderr_tail
                            .lock()
                            .ok()
                            .and_then(|g| g.last().cloned())
                            .unwrap_or_default();
                        let detail: String = detail.chars().take(180).collect();
                        if let Ok(mut err) = error_slot.lock() {
                            *err = Some(if detail.is_empty() {
                                "Codec video tidak didukung pemutar di dalam aplikasi atau berkas rusak. Buka file eksternal untuk memutarnya.".to_string()
                            } else {
                                format!("Codec video tidak didukung pemutar di dalam aplikasi atau berkas rusak ({detail}). Buka file eksternal untuk memutarnya.")
                            });
                        }
                    } else if idx > 0 {
                        finished_flag.store(true, Ordering::SeqCst);
                    }
                    ctx.request_repaint();
                    break;
                }
                idx += 1;
                if let Ok(mut slot) = latest_frame.lock() {
                    *slot = Some(VideoFrame {
                        width: out_w,
                        height: out_h,
                        rgba: buf.clone(),
                        frame_idx: idx,
                    });
                }
                ctx.request_repaint();

                let elapsed = t0.elapsed();
                if elapsed < frame_dur {
                    thread::sleep(frame_dur - elapsed);
                }
            }

            let _ = child.kill();
            let _ = child.wait();
        });
    }

    pub fn render(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.close();
            return;
        }

        // Pull any decoded video frame into GPU texture
        if self.is_video {
            if let Ok(err_guard) = self.error_slot.lock() {
                if let Some(ref e) = *err_guard {
                    self.error = Some(e.clone());
                }
            }
            let next_frame = self.latest_frame.lock().ok().and_then(|mut g| g.take());
            if let Some(vf) = next_frame {
                if vf.frame_idx != self.last_uploaded_frame {
                    self.last_uploaded_frame = vf.frame_idx;
                    self.elapsed_secs = vf.frame_idx as f32 / 24.0;
                    let img =
                        egui::ColorImage::from_rgba_unmultiplied([vf.width, vf.height], &vf.rgba);
                    if let Some(ref mut tex) = self.video_texture {
                        tex.set(img, egui::TextureOptions::LINEAR);
                    } else {
                        self.video_texture = Some(ctx.load_texture(
                            "inapp_video_frame",
                            img,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                }
            }
        }

        if self.is_video {
            if let Ok(slot) = self.duration_slot.lock() {
                if slot.is_some() {
                    self.duration_secs = *slot;
                }
            }
        }
        // Animasi GIF berkas: majukan frame sesuai delay-nya, berputar.
        if !self.gif_frames.is_empty() && !self.paused && self.error.is_none() {
            let started = *self.gif_frame_started.get_or_insert_with(Instant::now);
            let delay = self.gif_frames[self.gif_frame_idx]
                .1
                .max(Duration::from_millis(20));
            if started.elapsed() >= delay {
                self.gif_frame_idx = (self.gif_frame_idx + 1) % self.gif_frames.len();
                self.gif_frame_started = Some(Instant::now());
                self.elapsed_secs = self.gif_frames[..self.gif_frame_idx]
                    .iter()
                    .map(|(_, d)| d.as_secs_f32())
                    .sum();
                let img = self.gif_frames[self.gif_frame_idx].0.clone();
                if let Some(ref mut tex) = self.photo_texture {
                    tex.set(img, egui::TextureOptions::LINEAR);
                }
            }
            ctx.request_repaint_after(delay);
        }

        let screen = ctx.screen_rect();
        let mut should_close = false;
        let mut should_replay = false;
        let mut toggle_pause = false;
        let mut toggle_mute = false;
        let mut open_external = false;

        egui::Area::new(egui::Id::new("figcraft_inapp_media_viewer"))
            .order(egui::Order::Tooltip)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.set_min_size(screen.size());
                ui.painter().rect_filled(
                    screen,
                    0.0,
                    egui::Color32::from_rgba_unmultiplied(11, 12, 12, 238),
                );

                // Top Header Bar (60px)
                let top_rect =
                    egui::Rect::from_min_size(screen.min, egui::vec2(screen.width(), 60.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(top_rect), |ui| {
                    egui::Frame::new()
                        .fill(egui::Color32::from_rgba_unmultiplied(22, 23, 23, 220))
                        .inner_margin(egui::Margin::symmetric(24, 12))
                        .show(ui, |ui| {
                            ui.set_min_size(egui::vec2(screen.width() - 48.0, 36.0));
                            ui.horizontal(|ui| {
                                inline_icon(
                                    ui,
                                    if self.is_video {
                                        Icon::Video
                                    } else {
                                        Icon::Media
                                    },
                                    18.0,
                                    TEXT_BRIGHT,
                                );
                                ui.add_space(6.0);
                                ui.label(
                                    egui::RichText::new(&self.title)
                                        .strong()
                                        .size(15.5)
                                        .color(TEXT_BRIGHT),
                                );

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("×")
                                                        .size(22.0)
                                                        .color(TEXT_BRIGHT),
                                                )
                                                .fill(BG_ELEVATED)
                                                .corner_radius(egui::CornerRadius::same(18))
                                                .min_size(egui::vec2(36.0, 36.0)),
                                            )
                                            .clicked()
                                        {
                                            should_close = true;
                                        }
                                        ui.add_space(10.0);

                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("↗ Buka file eksternal")
                                                        .size(12.5)
                                                        .color(TEXT_PRIMARY),
                                                )
                                                .fill(BG_ELEVATED)
                                                .corner_radius(egui::CornerRadius::same(16))
                                                .min_size(egui::vec2(150.0, 32.0)),
                                            )
                                            .on_hover_text("Buka di aplikasi sistem")
                                            .clicked()
                                        {
                                            open_external = true;
                                        }

                                        if matches!(self.kind, MediaKind::Photo | MediaKind::Sticker) {
                                            ui.add_space(10.0);
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new("+")
                                                            .size(16.0)
                                                            .color(TEXT_PRIMARY),
                                                    )
                                                    .fill(BG_ELEVATED)
                                                    .corner_radius(egui::CornerRadius::same(16))
                                                    .min_size(egui::vec2(32.0, 32.0)),
                                                )
                                                .clicked()
                                            {
                                                self.zoom = (self.zoom + 0.25).min(4.0);
                                            }
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new(format!(
                                                            "{:.0}%",
                                                            self.zoom * 100.0
                                                        ))
                                                        .size(12.0)
                                                        .color(TEXT_SECONDARY),
                                                    )
                                                    .fill(BG_ELEVATED)
                                                    .corner_radius(egui::CornerRadius::same(16))
                                                    .min_size(egui::vec2(52.0, 32.0)),
                                                )
                                                .clicked()
                                            {
                                                self.zoom = 1.0;
                                            }
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new("−")
                                                            .size(16.0)
                                                            .color(TEXT_PRIMARY),
                                                    )
                                                    .fill(BG_ELEVATED)
                                                    .corner_radius(egui::CornerRadius::same(16))
                                                    .min_size(egui::vec2(32.0, 32.0)),
                                                )
                                                .clicked()
                                            {
                                                self.zoom = (self.zoom - 0.25).max(0.5);
                                            }
                                        }
                                    },
                                );
                            });
                        });
                });

                // Center Media Stage
                let has_controls = self.is_video || !self.gif_frames.is_empty();
                let bottom_h = if has_controls && !self.caption.is_empty() {
                    112.0
                } else if has_controls {
                    88.0
                } else if !self.caption.is_empty() {
                    64.0
                } else {
                    24.0
                };
                let stage_rect = egui::Rect::from_min_max(
                    egui::pos2(screen.left() + 24.0, screen.top() + 72.0),
                    egui::pos2(screen.right() - 24.0, screen.bottom() - bottom_h),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(stage_rect), |ui| {
                    ui.centered_and_justified(|ui| {
                        if let Some(err) = self.error.clone() {
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    egui::RichText::new(err)
                                        .size(14.5)
                                        .color(egui::Color32::from_rgb(0xFC, 0x97, 0x75)),
                                );
                                ui.add_space(14.0);
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new("↗ Buka file eksternal")
                                                .strong()
                                                .size(13.5)
                                                .color(egui::Color32::from_rgb(0x0A, 0x0A, 0x0A)),
                                        )
                                        .fill(ACCENT_GREEN)
                                        .corner_radius(egui::CornerRadius::same(18))
                                        .min_size(egui::vec2(190.0, 38.0)),
                                    )
                                    .clicked()
                                {
                                    open_external = true;
                                }
                            });
                        } else if self.is_video {
                            if let Some(ref tex) = self.video_texture {
                                let sz = tex.size_vec2();
                                let scale = (stage_rect.width() / sz.x.max(1.0))
                                    .min(stage_rect.height() / sz.y.max(1.0))
                                    .min(1.5);
                                let disp = egui::vec2(sz.x * scale, sz.y * scale);
                                let resp = ui.add(
                                    egui::Image::new((tex.id(), disp))
                                        .corner_radius(egui::CornerRadius::same(10))
                                        .sense(egui::Sense::click()),
                                );
                                if resp.clicked() {
                                    toggle_pause = true;
                                }
                            } else {
                                ui.vertical_centered(|ui| {
                                    ui.spinner();
                                    ui.add_space(10.0);
                                    ui.label(
                                        egui::RichText::new("Memuat video di dalam WahaDesk...")
                                            .size(14.0)
                                            .color(TEXT_SECONDARY),
                                    );
                                });
                            }
                        } else if let Some(ref tex) = self.photo_texture {
                            let sz = tex.size_vec2();
                            let fit = (stage_rect.width() / sz.x.max(1.0))
                                .min(stage_rect.height() / sz.y.max(1.0))
                                .min(1.0);
                            let zoom = if self.gif_frames.is_empty() {
                                self.zoom
                            } else {
                                1.0
                            };
                            let disp = egui::vec2(sz.x * fit * zoom, sz.y * fit * zoom);
                            let resp = ui.add(
                                egui::Image::new((tex.id(), disp))
                                    .corner_radius(egui::CornerRadius::same(8))
                                    .sense(egui::Sense::click()),
                            );
                            if resp.clicked() && !self.gif_frames.is_empty() {
                                toggle_pause = true;
                            }
                        } else {
                            ui.spinner();
                        }
                    });
                });

                // Bottom Controls Bar (Video controls + Caption)
                let bot_rect = egui::Rect::from_min_max(
                    egui::pos2(screen.left(), screen.bottom() - bottom_h),
                    screen.max,
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(bot_rect), |ui| {
                    ui.vertical_centered(|ui| {
                        if self.is_video || !self.gif_frames.is_empty() {
                            ui.add_space(8.0);
                            egui::Frame::new()
                                .fill(BG_ELEVATED)
                                .corner_radius(egui::CornerRadius::same(22))
                                .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .inner_margin(egui::Margin::symmetric(16, 6))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let finished = self.is_video
                                            && self.finished_flag.load(Ordering::SeqCst);
                                        if finished {
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new("↺ Putar Ulang")
                                                            .strong()
                                                            .size(13.0)
                                                            .color(egui::Color32::from_rgb(
                                                                0x0A, 0x0A, 0x0A,
                                                            )),
                                                    )
                                                    .fill(ACCENT_GREEN)
                                                    .corner_radius(egui::CornerRadius::same(16))
                                                    .min_size(egui::vec2(118.0, 32.0)),
                                                )
                                                .clicked()
                                            {
                                                should_replay = true;
                                            }
                                        } else {
                                            let lbl = if self.paused { "Lanjut" } else { "Jeda" };
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new(lbl)
                                                            .strong()
                                                            .size(13.0)
                                                            .color(egui::Color32::from_rgb(
                                                                0x0A, 0x0A, 0x0A,
                                                            )),
                                                    )
                                                    .fill(ACCENT_GREEN)
                                                    .corner_radius(egui::CornerRadius::same(16))
                                                    .min_size(egui::vec2(150.0, 32.0)),
                                                )
                                                .clicked()
                                            {
                                                toggle_pause = true;
                                            }
                                        }

                                        ui.add_space(10.0);
                                        ui.label(
                                            egui::RichText::new(format_elapsed_duration(
                                                self.elapsed_secs,
                                                self.duration_secs,
                                            ))
                                            .monospace()
                                            .size(13.0)
                                            .color(TEXT_PRIMARY),
                                        );
                                        if let Some(total) =
                                            self.duration_secs.filter(|t| *t > 0.5)
                                        {
                                            ui.add_space(10.0);
                                            let frac = (self.elapsed_secs / total).clamp(0.0, 1.0);
                                            let (bar, _) = ui.allocate_exact_size(
                                                egui::vec2(150.0, 5.0),
                                                egui::Sense::hover(),
                                            );
                                            ui.painter().rect_filled(
                                                bar,
                                                2.5,
                                                egui::Color32::from_rgba_unmultiplied(
                                                    255, 255, 255, 36,
                                                ),
                                            );
                                            let mut fill = bar;
                                            fill.set_width(bar.width() * frac);
                                            ui.painter().rect_filled(fill, 2.5, ACCENT_GREEN);
                                        }
                                        ui.add_space(10.0);

                                        let mute_lbl = if self.muted { "Bunyikan" } else { "Bisukan" };
                                        if self.kind == MediaKind::Video
                                            && ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new(mute_lbl)
                                                        .size(12.5)
                                                        .color(TEXT_PRIMARY),
                                                )
                                                .fill(BG_INPUT)
                                                .corner_radius(egui::CornerRadius::same(16))
                                                .min_size(egui::vec2(82.0, 32.0)),
                                            )
                                            .clicked()
                                        {
                                            toggle_mute = true;
                                        }
                                    });
                                });
                        }
                        if !self.caption.is_empty() {
                            ui.add_space(6.0);
                            ui.label(
                                egui::RichText::new(&self.caption)
                                    .size(13.5)
                                    .color(TEXT_PRIMARY),
                            );
                        }
                    });
                });
            });

        if open_external {
            if let Some(ref p) = self.path.clone() {
                if let Err(e) = open::that(p) {
                    self.error = Some(format!(
                        "Gagal membuka file eksternal: {e}. Berkas tersimpan di {}",
                        p.display()
                    ));
                }
            }
        }
        if toggle_pause && (self.is_video || !self.gif_frames.is_empty()) {
            self.paused = !self.paused;
            self.pause_flag.store(self.paused, Ordering::SeqCst);
            if !self.gif_frames.is_empty() {
                // Jangan melompat frame setelah jeda panjang.
                self.gif_frame_started = Some(Instant::now());
            }
            if self.paused {
                pause_windows_audio();
            } else {
                resume_windows_audio();
            }
        }
        // GIF WhatsApp berputar terus seperti di WhatsApp.
        if self.kind == MediaKind::Gif
            && self.is_video
            && self.error.is_none()
            && self.finished_flag.load(Ordering::SeqCst)
        {
            should_replay = true;
        }
        if toggle_mute && self.is_video {
            self.muted = !self.muted;
            set_windows_audio_muted(self.muted);
        }
        if should_replay {
            if let Some(p) = self.path.clone() {
                let title = self.title.clone();
                let caption = self.caption.clone();
                let kind = self.kind;
                let duration = self.duration_secs.map(|d| d as i64);
                self.open_media_kind(ctx, p, title, caption, kind, duration);
            }
        }
        if should_close {
            self.close();
        }
    }
}

fn exe_name(base: &str) -> String {
    if cfg!(windows) {
        format!("{base}.exe")
    } else {
        base.to_string()
    }
}

/// Cari ffmpeg yang BENAR-BENAR ada: env override, samping exe WahaDesk,
/// ~/.local/bin, lalu PATH. Dulu fungsi ini selalu mengembalikan
/// "ffmpeg.exe" walau tidak ada, sehingga kegagalan tampil sebagai
/// spinner/error generik.
fn locate_tool(base: &str) -> Option<PathBuf> {
    let name = exe_name(base);
    if base == "ffmpeg" {
        if let Ok(custom) = std::env::var("WAHADESK_FFMPEG") {
            let candidate = PathBuf::from(custom.trim());
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for candidate in [dir.join(&name), dir.join("ffmpeg").join(&name)] {
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        let local_bin = PathBuf::from(&home).join(".local").join("bin").join(&name);
        if local_bin.is_file() {
            return Some(local_bin);
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(&name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn locate_ffmpeg() -> Option<PathBuf> {
    locate_tool("ffmpeg")
}

fn locate_ffprobe(ffmpeg: &Path) -> Option<PathBuf> {
    let sibling = ffmpeg.with_file_name(exe_name("ffprobe"));
    if sibling.is_file() {
        Some(sibling)
    } else {
        locate_tool("ffprobe")
    }
}

/// Dimensi ter-skala (maks 864px, genap) + durasi total dari ffprobe.
fn probe_video_info(ffmpeg: &Path, path: &Path) -> Option<(usize, usize, Option<f32>)> {
    let ffprobe = locate_ffprobe(ffmpeg)?;
    let mut cmd = Command::new(&ffprobe);
    cmd.args([
        "-v",
        "error",
        "-select_streams",
        "v:0",
        "-show_entries",
        "stream=width,height:format=duration",
        "-of",
        "default=noprint_wrappers=1",
    ])
    .arg(path);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd.output().ok()?;
    let txt = String::from_utf8_lossy(&out.stdout);
    let (mut w, mut h, mut duration) = (0usize, 0usize, None::<f32>);
    for line in txt.lines() {
        if let Some((key, value)) = line.split_once('=') {
            match key.trim() {
                "width" => w = value.trim().parse().unwrap_or(0),
                "height" => h = value.trim().parse().unwrap_or(0),
                "duration" => {
                    duration = value.trim().parse::<f32>().ok().filter(|d| *d > 0.0)
                }
                _ => {}
            }
        }
    }
    if w == 0 || h == 0 {
        return None;
    }
    let max_dim = 864.0_f64;
    let scale = (max_dim / (w.max(h) as f64)).min(1.0);
    let sw = (((w as f64 * scale) as usize) / 2 * 2).max(64);
    let sh = (((h as f64 * scale) as usize) / 2 * 2).max(64);
    Some((sw, sh, duration))
}

fn decode_photo(bytes: &[u8]) -> Result<egui::ColorImage, String> {
    // Cek dimensi dulu agar berkas raksasa tidak meledakkan memori.
    let reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let (w, h) = reader.into_dimensions().map_err(|e| e.to_string())?;
    if (w as u64) * (h as u64) > 64_000_000 {
        return Err(format!("dimensi {w}x{h} melebihi batas 64 megapiksel"));
    }
    let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    let img = if img.width() > 2048 || img.height() > 2048 {
        img.thumbnail(2048, 2048)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        size,
        rgba.as_raw(),
    ))
}

fn decode_gif_frames(path: &Path) -> Result<Vec<(egui::ColorImage, Duration)>, String> {
    use image::AnimationDecoder;
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let decoder =
        image::codecs::gif::GifDecoder::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut frames = Vec::new();
    for frame in decoder.into_frames().take(300) {
        let frame = frame.map_err(|e| e.to_string())?;
        let delay: Duration = frame.delay().into();
        let buffer = frame.into_buffer();
        if (buffer.width() as u64) * (buffer.height() as u64) > 16_000_000 {
            return Err("frame GIF melebihi batas 16 megapiksel".to_string());
        }
        let size = [buffer.width() as usize, buffer.height() as usize];
        frames.push((
            egui::ColorImage::from_rgba_unmultiplied(size, buffer.as_raw()),
            delay.max(Duration::from_millis(20)),
        ));
    }
    Ok(frames)
}

#[cfg(target_os = "windows")]
#[link(name = "winmm")]
unsafe extern "system" {
    fn mciSendStringW(
        lpszCommand: *const u16,
        lpszReturnString: *mut u16,
        cchReturn: u32,
        hwndCallback: isize,
    ) -> u32;
}

#[cfg(target_os = "windows")]
fn mci(cmd: &str) {
    let mut wide: Vec<u16> = cmd.encode_utf16().collect();
    wide.push(0);
    unsafe {
        mciSendStringW(wide.as_ptr(), std::ptr::null_mut(), 0, 0);
    }
}

#[cfg(target_os = "windows")]
fn play_windows_audio(wav: &Path) {
    stop_windows_audio();
    let p = wav.to_string_lossy();
    mci(&format!("open \"{p}\" type waveaudio alias wa_vid_audio"));
    mci("play wa_vid_audio");
}

#[cfg(target_os = "windows")]
fn pause_windows_audio() {
    mci("pause wa_vid_audio");
}

#[cfg(target_os = "windows")]
fn resume_windows_audio() {
    mci("resume wa_vid_audio");
}

#[cfg(target_os = "windows")]
fn stop_windows_audio() {
    mci("stop wa_vid_audio");
    mci("close wa_vid_audio");
}

#[cfg(target_os = "windows")]
fn set_windows_audio_muted(muted: bool) {
    // setaudio off/on menjaga posisi putar; unmute benar-benar
    // mengembalikan suara tanpa membuka ulang berkas.
    if muted {
        mci("setaudio wa_vid_audio off");
    } else {
        mci("setaudio wa_vid_audio on");
    }
}

#[cfg(not(target_os = "windows"))]
fn play_windows_audio(_wav: &Path) {}
#[cfg(not(target_os = "windows"))]
fn pause_windows_audio() {}
#[cfg(not(target_os = "windows"))]
fn resume_windows_audio() {}
#[cfg(not(target_os = "windows"))]
fn stop_windows_audio() {}
#[cfg(not(target_os = "windows"))]
fn set_windows_audio_muted(_muted: bool) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_media_kind_from_type_body_and_mime() {
        assert_eq!(
            MediaKind::from_msg_type("image", "halo", Some("image/jpeg")),
            MediaKind::Photo
        );
        assert_eq!(
            MediaKind::from_msg_type("image", "", Some("image/gif")),
            MediaKind::Gif
        );
        assert_eq!(
            MediaKind::from_msg_type("video", "[Video] x", Some("video/mp4")),
            MediaKind::Video
        );
        assert_eq!(MediaKind::from_msg_type("gif", "[GIF]", None), MediaKind::Gif);
        assert_eq!(
            MediaKind::from_msg_type("sticker", "[Stiker]", None),
            MediaKind::Sticker
        );
        // Tipe tak dikenal (remote WAHA lama): placeholder/mime jadi petunjuk.
        assert_eq!(MediaKind::from_msg_type("", "[Video] x", None), MediaKind::Video);
        assert_eq!(MediaKind::from_msg_type("media", "", Some("video/mp4")), MediaKind::Video);
        assert_eq!(MediaKind::from_msg_type("text", "halo", None), MediaKind::Other);
        assert!(MediaKind::Photo.thumb_only_for_preview());
        assert!(MediaKind::Video.thumb_only_for_preview());
        assert!(MediaKind::Gif.thumb_only_for_preview());
        assert!(!MediaKind::Sticker.thumb_only_for_preview());
    }

    #[test]
    fn classify_media_kind_from_path_keeps_gif_playback() {
        assert_eq!(
            MediaKind::from_path(Path::new("a.mp4"), MediaKind::Gif),
            MediaKind::Gif
        );
        assert_eq!(
            MediaKind::from_path(Path::new("a.mp4"), MediaKind::Other),
            MediaKind::Video
        );
        assert_eq!(
            MediaKind::from_path(Path::new("a.gif"), MediaKind::Video),
            MediaKind::Gif
        );
        assert_eq!(
            MediaKind::from_path(Path::new("a.jpg"), MediaKind::Video),
            MediaKind::Photo
        );
        // Ekstensi tak dikenal: petunjuk tipe pesan dipertahankan.
        assert_eq!(
            MediaKind::from_path(Path::new("a.bin"), MediaKind::Photo),
            MediaKind::Photo
        );
    }

    #[test]
    fn caption_strips_placeholder_but_keeps_real_caption() {
        assert_eq!(media_caption("image", "[Foto]"), "");
        assert_eq!(media_caption("image", "catatan sprint"), "catatan sprint");
        assert_eq!(media_caption("image", "[Foto] catatan"), "catatan");
        assert_eq!(media_caption("video", "[Video]"), "");
        assert_eq!(media_caption("video", "[Video] demo fitur"), "demo fitur");
        assert_eq!(media_caption("gif", "[GIF] lucu"), "lucu");
        assert_eq!(media_caption("sticker", "[Stiker]"), "");
        assert_eq!(media_caption("text", "[Foto] bukan media"), "[Foto] bukan media");
    }

    #[test]
    fn duration_formatting_hides_unknown() {
        assert_eq!(format_media_duration(None), None);
        assert_eq!(format_media_duration(Some(0)), None);
        assert_eq!(format_media_duration(Some(-3)), None);
        assert_eq!(format_media_duration(Some(7)).as_deref(), Some("0:07"));
        assert_eq!(format_media_duration(Some(65)).as_deref(), Some("1:05"));
        assert_eq!(format_media_duration(Some(3725)).as_deref(), Some("1:02:05"));
        assert_eq!(format_elapsed_duration(0.0, Some(65.0)), "0:00 / 1:05");
        assert_eq!(format_elapsed_duration(9.0, None), "0:09");
    }

    #[test]
    fn preview_state_retry_is_manual_only_after_failure() {
        let mut state = MediaPreviewState::default();
        assert!(state.begin(false));
        assert!(state.is_loading());
        assert!(!state.begin(true), "tidak boleh dobel saat loading");
        state.mark_failed("kedaluwarsa".to_string());
        assert_eq!(state.error(), Some("kedaluwarsa"));
        assert!(!state.begin(false), "auto-fetch tidak mengulang gagal");
        assert!(state.begin(true), "coba lagi manual diizinkan");
        state.mark_ready();
        assert!(!state.begin(true));
        assert_eq!(state.error(), None);
    }
}
