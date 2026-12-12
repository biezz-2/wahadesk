use crate::theme::*;
use crate::ui::icons::{inline_icon, Icon};
use eframe::egui;
use std::io::Read;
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
    audio_temp_wav: Option<PathBuf>,
}

impl Default for InAppMediaViewer {
    fn default() -> Self {
        Self {
            open: false,
            path: None,
            title: String::new(),
            caption: String::new(),
            is_video: false,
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
            audio_temp_wav: None,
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
        self.close();

        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let is_video =
            is_video_hint || matches!(ext.as_str(), "mp4" | "webm" | "mov" | "mkv" | "avi" | "gif");

        self.open = true;
        self.path = Some(path.clone());
        self.title = title;
        self.caption = caption;
        self.is_video = is_video;
        self.zoom = 1.0;
        self.paused = false;
        self.muted = false;
        self.error = None;
        self.elapsed_secs = 0.0;
        self.last_uploaded_frame = 0;

        if is_video {
            self.start_video_stream(ctx.clone(), path);
        } else {
            match std::fs::read(&path) {
                Ok(bytes) => match image::load_from_memory(&bytes) {
                    Ok(img) => {
                        let img = if img.width() > 2048 || img.height() > 2048 {
                            img.thumbnail(2048, 2048)
                        } else {
                            img
                        };
                        let rgba = img.to_rgba8();
                        let size = [rgba.width() as usize, rgba.height() as usize];
                        let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                        self.photo_texture = Some(ctx.load_texture(
                            "inapp_photo_viewer",
                            color,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                    Err(e) => {
                        self.error = Some(format!("Gagal mendekode foto: {e}"));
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
                "ffmpeg tidak ditemukan untuk memutar video di dalam aplikasi. Klik 'Eksternal' untuk membuka dengan pemutar sistem."
                    .to_string(),
            );
            return;
        };

        let stop_flag = Arc::new(AtomicBool::new(false));
        let pause_flag = Arc::new(AtomicBool::new(false));
        let finished_flag = Arc::new(AtomicBool::new(false));
        let latest_frame = Arc::new(Mutex::new(None));
        let error_slot = Arc::new(Mutex::new(None));

        self.stop_flag = stop_flag.clone();
        self.pause_flag = pause_flag.clone();
        self.finished_flag = finished_flag.clone();
        self.latest_frame = latest_frame.clone();
        self.error_slot = error_slot.clone();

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
        thread::spawn(move || {
            let (out_w, out_h) = probe_scaled_size(&ffmpeg, &path).unwrap_or((640, 360));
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
                .stderr(Stdio::null());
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
                    finished_flag.store(true, Ordering::SeqCst);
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
                                                    egui::RichText::new("↗ Eksternal")
                                                        .size(12.5)
                                                        .color(TEXT_PRIMARY),
                                                )
                                                .fill(BG_ELEVATED)
                                                .corner_radius(egui::CornerRadius::same(16))
                                                .min_size(egui::vec2(92.0, 32.0)),
                                            )
                                            .on_hover_text("Buka di aplikasi sistem")
                                            .clicked()
                                        {
                                            open_external = true;
                                        }

                                        if !self.is_video {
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
                let bottom_h = if self.is_video {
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
                        if let Some(ref err) = self.error {
                            ui.label(
                                egui::RichText::new(err)
                                    .size(14.5)
                                    .color(egui::Color32::from_rgb(0xFC, 0x97, 0x75)),
                            );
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
                            let disp = egui::vec2(sz.x * fit * self.zoom, sz.y * fit * self.zoom);
                            ui.add(
                                egui::Image::new((tex.id(), disp))
                                    .corner_radius(egui::CornerRadius::same(8)),
                            );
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
                        if self.is_video {
                            ui.add_space(8.0);
                            egui::Frame::new()
                                .fill(BG_ELEVATED)
                                .corner_radius(egui::CornerRadius::same(22))
                                .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .inner_margin(egui::Margin::symmetric(16, 6))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let finished = self.finished_flag.load(Ordering::SeqCst);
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
                                                    .min_size(egui::vec2(92.0, 32.0)),
                                                )
                                                .clicked()
                                            {
                                                toggle_pause = true;
                                            }
                                        }

                                        ui.add_space(10.0);
                                        let mins = (self.elapsed_secs as u32) / 60;
                                        let secs = (self.elapsed_secs as u32) % 60;
                                        ui.label(
                                            egui::RichText::new(format!("{mins:02}:{secs:02}"))
                                                .monospace()
                                                .size(13.0)
                                                .color(TEXT_PRIMARY),
                                        );
                                        ui.add_space(10.0);

                                        let mute_lbl = if self.muted { "Bunyikan" } else { "Bisukan" };
                                        if ui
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
            if let Some(ref p) = self.path {
                let _ = open::that(p);
            }
        }
        if toggle_pause && self.is_video {
            self.paused = !self.paused;
            self.pause_flag.store(self.paused, Ordering::SeqCst);
            if self.paused {
                pause_windows_audio();
            } else {
                resume_windows_audio();
            }
        }
        if toggle_mute && self.is_video {
            self.muted = !self.muted;
            set_windows_audio_muted(self.muted);
        }
        if should_replay {
            if let Some(p) = self.path.clone() {
                let title = self.title.clone();
                let caption = self.caption.clone();
                self.open_media(ctx, p, title, caption, true);
            }
        }
        if should_close {
            self.close();
        }
    }
}

fn locate_ffmpeg() -> Option<PathBuf> {
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        let local_bin = PathBuf::from(&home)
            .join(".local")
            .join("bin")
            .join(if cfg!(windows) {
                "ffmpeg.exe"
            } else {
                "ffmpeg"
            });
        if local_bin.exists() {
            return Some(local_bin);
        }
    }
    Some(PathBuf::from(if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    }))
}

fn probe_scaled_size(ffmpeg: &Path, path: &Path) -> Option<(usize, usize)> {
    let ffprobe = ffmpeg.with_file_name(if cfg!(windows) {
        "ffprobe.exe"
    } else {
        "ffprobe"
    });
    let mut cmd = Command::new(&ffprobe);
    cmd.args([
        "-v",
        "error",
        "-select_streams",
        "v:0",
        "-show_entries",
        "stream=width,height",
        "-of",
        "csv=s=x:p=0",
    ])
    .arg(path);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd.output().ok()?;
    let txt = String::from_utf8_lossy(&out.stdout);
    let mut parts = txt.trim().split('x');
    let w: usize = parts.next()?.parse().ok()?;
    let h: usize = parts.next()?.parse().ok()?;
    if w == 0 || h == 0 {
        return None;
    }
    let max_dim = 864.0_f64;
    let scale = (max_dim / (w.max(h) as f64)).min(1.0);
    let sw = (((w as f64 * scale) as usize) / 2 * 2).max(64);
    let sh = (((h as f64 * scale) as usize) / 2 * 2).max(64);
    Some((sw, sh))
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
