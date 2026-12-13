//! Screenshot demo headless: render egui tanpa jendela/display, rasterisasi
//! mesh hasil tessellasi di CPU, lalu simpan PNG dan keluar.
//!
//! Kenapa jalur ini ada: harness lama (`ScreenshotHarness` di `demo.rs`)
//! bergantung pada `eframe::run_native` + viewport tersembunyi
//! (`with_visible(false)`) + `ViewportCommand::Screenshot`. Di sesi SSH
//! non-interaktif Windows tidak ada desktop interaktif yang merender
//! jendela itu, sehingga frame event-loop bisa berhenti total: settle
//! 30 frame tidak pernah tercapai dan timeout harness pun dihitung dalam
//! frame (600 frame), jadi proses menggantung tanpa batas waktu dinding.
//! Workaround lama adalah scheduled task interaktif.
//!
//! Jalur headless ini tidak membuat jendela sama sekali:
//! `egui::Context::run` beberapa frame dengan waktu sintetis deterministik,
//! `Context::tessellate` menjadi mesh segitiga, lalu rasterisasi perangkat
//! lunak (termasuk tekstur font/gambar dari `textures_delta`) ke PNG.
//! Ada deadline waktu dinding; lewat deadline fungsi mengembalikan error
//! dan `main` keluar dengan exit code 1 (bukan menggantung).
//!
//! Batas jujur: blending dilakukan di ruang sRGB (GPU egui_glow dapat
//! blending di ruang linear), sampling tekstur bilinear tanpa mipmap, dan
//! `Primitive::Callback` (paint callback GPU) tidak dapat dirender â€”
//! bila muncul, fungsi error dengan jelas alih-alih menghasilkan PNG
//! yang diam-diam salah. Aplikasi saat ini tidak memakai paint callback.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::epaint::textures::{TextureFilter, TextureWrapMode};

use crate::app_state::WahaDeskApp;
use crate::demo::{save_screenshot_png, DemoConfig};
use crate::theme::{apply_figcraft_dark_theme, configure_fonts, BG_SURFACE};

/// Supersampling rasterisasi produksi: render 2x lalu box-downsample,
/// menghaluskan tepi diagonal dan minifikasi gambar tanpa mipmap.
const SUPER_SAMPLE: usize = 2;
/// Langkah waktu sintetis antar frame settle (detik).
const FRAME_DT: f64 = 1.0 / 30.0;
/// Total waktu sintetis settle: animasi masuk 120-200 ms selesai jauh
/// sebelum ini; 1 detik memberi margin untuk tekstur lazy (emoji/avatar).
const SETTLE_SECONDS: f64 = 1.0;
/// Deadline waktu dinding bawaan; dapat diubah lewat
/// `WAHADESK_SCREENSHOT_TIMEOUT_SECS` (1..=600).
const DEFAULT_TIMEOUT_SECS: u64 = 60;

/// Ringkasan hasil render headless untuk log pemanggil.
#[derive(Debug, Clone)]
pub(crate) struct HeadlessReport {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) frames: usize,
    pub(crate) primitives: usize,
    pub(crate) triangles: usize,
    pub(crate) elapsed: Duration,
}

/// `true` bila pengguna meminta jalur lama (jendela eframe + screenshot
/// GPU) lewat `--screenshot-window` atau `WAHADESK_SCREENSHOT_WINDOW=1`.
/// Tanpa itu, `--screenshot` demo selalu headless agar aman di SSH/CI.
pub(crate) fn wants_window_screenshot(args: &[String], env_value: Option<&str>) -> bool {
    if args.iter().any(|a| a == "--screenshot-window") {
        return true;
    }
    env_value
        .map(|v| {
            let trimmed = v.trim();
            !trimmed.is_empty() && trimmed != "0" && !trimmed.eq_ignore_ascii_case("false")
        })
        .unwrap_or(false)
}

fn timeout_from_env() -> Duration {
    let secs = std::env::var("WAHADESK_SCREENSHOT_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|s| (1..=600).contains(s))
        .unwrap_or(DEFAULT_TIMEOUT_SECS);
    Duration::from_secs(secs)
}

/// Render layar demo `cfg` ke PNG di `path` tanpa membuka jendela.
/// Ukuran dari `cfg.window`, bawaan 1440x900 (ukuran golden).
pub(crate) fn render_demo_screenshot(
    cfg: &DemoConfig,
    path: &Path,
) -> Result<HeadlessReport, String> {
    let (width, height) = cfg.window.unwrap_or((1440, 900));
    let started = Instant::now();
    let deadline = started + timeout_from_env();
    let (image, frames, primitives, triangles) = render_demo_image(
        cfg,
        width as usize,
        height as usize,
        SETTLE_SECONDS,
        SUPER_SAMPLE,
        deadline,
    )?;
    save_screenshot_png(path, &image)?;
    // Verifikasi balik: file harus ada, berawalan magic PNG, dan tidak kosong.
    let bytes =
        std::fs::read(path).map_err(|e| format!("verifikasi PNG {}: {e}", path.display()))?;
    const PNG_MAGIC: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if bytes.len() < PNG_MAGIC.len() || bytes[..PNG_MAGIC.len()] != PNG_MAGIC {
        return Err(format!(
            "verifikasi PNG {} gagal: magic PNG tidak ditemukan ({} byte)",
            path.display(),
            bytes.len()
        ));
    }
    Ok(HeadlessReport {
        width: image.size[0],
        height: image.size[1],
        frames,
        primitives,
        triangles,
        elapsed: started.elapsed(),
    })
}

/// Inti render: jalankan frame demo, tessellasi frame terakhir, rasterisasi.
/// Mengembalikan (gambar, jumlah frame, jumlah primitif, jumlah segitiga).
fn render_demo_image(
    cfg: &DemoConfig,
    width: usize,
    height: usize,
    settle_seconds: f64,
    super_sample: usize,
    deadline: Instant,
) -> Result<(egui::ColorImage, usize, usize, usize), String> {
    if width == 0 || height == 0 {
        return Err(format!("ukuran screenshot tidak valid: {width}x{height}"));
    }
    let ctx = egui::Context::default();
    configure_fonts(&ctx);
    apply_figcraft_dark_theme(&ctx);
    let mut app = WahaDeskApp::new_demo(ctx.clone(), cfg.clone());

    let mut textures: HashMap<egui::TextureId, CpuTexture> = HashMap::new();
    let frame_count = ((settle_seconds / FRAME_DT).round() as usize).max(1) + 1;
    let mut last_shapes = Vec::new();
    let mut pixels_per_point = 1.0f32;
    for frame in 0..frame_count {
        if Instant::now() > deadline {
            return Err(format!(
                "screenshot headless melewati deadline saat frame {frame}/{frame_count}; berhenti (tidak menggantung)"
            ));
        }
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(width as f32, height as f32),
            )),
            time: Some(frame as f64 * FRAME_DT),
            focused: true,
            ..Default::default()
        };
        let output = ctx.run(raw, |ctx| app.render_ui(ctx));
        // Terapkan delta tekstur tiap frame: atlas font dan tekstur lazy
        // (avatar/emoji/stiker) tiba bertahap. `free` sengaja diabaikan
        // sampai gambar selesai: id tekstur egui monoton dan tekstur basi
        // yang tidak lagi dirujuk mesh tidak berpengaruh.
        apply_textures_delta(&mut textures, output.textures_delta)?;
        last_shapes = output.shapes;
        pixels_per_point = output.pixels_per_point;
    }
    if last_shapes.is_empty() {
        return Err("render demo menghasilkan nol shape egui".to_string());
    }
    let primitives = ctx.tessellate(last_shapes, pixels_per_point);
    let primitive_count = primitives.len();
    let (image, triangles) = rasterize(
        &primitives,
        &textures,
        width,
        height,
        super_sample,
        deadline,
    )?;
    Ok((image, frame_count, primitive_count, triangles))
}

// ---------------------------------------------------------------- tekstur

struct CpuTexture {
    size: [usize; 2],
    /// Piksel premultiplied sRGBA.
    pixels: Vec<egui::Color32>,
    options: egui::TextureOptions,
}

fn apply_textures_delta(
    textures: &mut HashMap<egui::TextureId, CpuTexture>,
    delta: egui::TexturesDelta,
) -> Result<(), String> {
    for (id, image_delta) in delta.set {
        let size = image_delta.image.size();
        let pixels: Vec<egui::Color32> = match &image_delta.image {
            egui::ImageData::Color(image) => image.pixels.clone(),
            // Gamma cakupan font yang sama dengan unggahan egui_glow.
            egui::ImageData::Font(image) => image.srgba_pixels(None).collect(),
        };
        if pixels.len() != size[0] * size[1] {
            return Err(format!(
                "tekstur {id:?} rusak: {} piksel untuk ukuran {}x{}",
                pixels.len(),
                size[0],
                size[1]
            ));
        }
        match image_delta.pos {
            None => {
                textures.insert(
                    id,
                    CpuTexture {
                        size,
                        pixels,
                        options: image_delta.options,
                    },
                );
            }
            Some([px, py]) => {
                let tex = textures
                    .get_mut(&id)
                    .ok_or_else(|| format!("update parsial tekstur {id:?} tanpa tekstur dasar"))?;
                if px + size[0] > tex.size[0] || py + size[1] > tex.size[1] {
                    return Err(format!(
                        "update parsial tekstur {id:?} di luar batas: pos {px},{py} ukuran {}x{} pada tekstur {}x{}",
                        size[0], size[1], tex.size[0], tex.size[1]
                    ));
                }
                for row in 0..size[1] {
                    let dst = (py + row) * tex.size[0] + px;
                    let src = row * size[0];
                    tex.pixels[dst..dst + size[0]].copy_from_slice(&pixels[src..src + size[0]]);
                }
                tex.options = image_delta.options;
            }
        }
    }
    Ok(())
}

impl CpuTexture {
    /// Sampel tekstur pada uv ternormalisasi; hasil premultiplied 0..=1.
    fn sample(&self, u: f32, v: f32) -> [f32; 4] {
        let [w, h] = self.size;
        if w == 0 || h == 0 {
            return [1.0, 1.0, 1.0, 1.0];
        }
        let nearest = self.options.magnification == TextureFilter::Nearest
            && self.options.minification == TextureFilter::Nearest;
        if nearest {
            let x = wrap_coord(u, w, self.options.wrap_mode);
            let y = wrap_coord(v, h, self.options.wrap_mode);
            return color_to_f32(self.pixels[y * w + x]);
        }
        // Bilinear dengan pusat texel di (i+0.5)/size.
        let fx = wrap_uv(u, self.options.wrap_mode) * w as f32 - 0.5;
        let fy = wrap_uv(v, self.options.wrap_mode) * h as f32 - 0.5;
        let x0 = fx.floor() as i64;
        let y0 = fy.floor() as i64;
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let mut out = [0.0f32; 4];
        for (dx, wx) in [(0i64, 1.0 - tx), (1i64, tx)] {
            for (dy, wy) in [(0i64, 1.0 - ty), (1i64, ty)] {
                let weight = wx * wy;
                if weight == 0.0 {
                    continue;
                }
                let x = wrap_index(x0 + dx, w, self.options.wrap_mode);
                let y = wrap_index(y0 + dy, h, self.options.wrap_mode);
                let c = color_to_f32(self.pixels[y * w + x]);
                for i in 0..4 {
                    out[i] += c[i] * weight;
                }
            }
        }
        out
    }
}

fn color_to_f32(c: egui::Color32) -> [f32; 4] {
    let [r, g, b, a] = c.to_array();
    [
        r as f32 / 255.0,
        g as f32 / 255.0,
        b as f32 / 255.0,
        a as f32 / 255.0,
    ]
}

fn wrap_uv(t: f32, mode: TextureWrapMode) -> f32 {
    match mode {
        TextureWrapMode::ClampToEdge => t.clamp(0.0, 1.0),
        TextureWrapMode::Repeat => t - t.floor(),
        TextureWrapMode::MirroredRepeat => {
            let m = t.rem_euclid(2.0);
            if m > 1.0 {
                2.0 - m
            } else {
                m
            }
        }
    }
}

fn wrap_coord(t: f32, size: usize, mode: TextureWrapMode) -> usize {
    let idx = (wrap_uv(t, mode) * size as f32).floor() as i64;
    wrap_index(idx, size, mode)
}

fn wrap_index(idx: i64, size: usize, mode: TextureWrapMode) -> usize {
    let n = size as i64;
    match mode {
        TextureWrapMode::ClampToEdge => idx.clamp(0, n - 1) as usize,
        TextureWrapMode::Repeat => idx.rem_euclid(n) as usize,
        TextureWrapMode::MirroredRepeat => {
            let period = 2 * n;
            let m = idx.rem_euclid(period);
            if m >= n {
                (period - 1 - m) as usize
            } else {
                m as usize
            }
        }
    }
}

// ------------------------------------------------------------- rasterisasi

/// Rasterisasi primitif terklip ke gambar `width`x`height`.
/// Mengembalikan (gambar, jumlah segitiga yang digambar).
fn rasterize(
    primitives: &[egui::ClippedPrimitive],
    textures: &HashMap<egui::TextureId, CpuTexture>,
    width: usize,
    height: usize,
    super_sample: usize,
    deadline: Instant,
) -> Result<(egui::ColorImage, usize), String> {
    let ss = super_sample.max(1);
    let fb_w = width * ss;
    let fb_h = height * ss;
    // Framebuffer premultiplied float, latar warna permukaan tema.
    let mut fb = vec![color_to_f32(BG_SURFACE); fb_w * fb_h];
    let mut triangles = 0usize;

    for primitive in primitives {
        if Instant::now() > deadline {
            return Err(
                "screenshot headless melewati deadline saat rasterisasi; berhenti (tidak menggantung)"
                    .to_string(),
            );
        }
        let mesh = match &primitive.primitive {
            egui::epaint::Primitive::Mesh(mesh) => mesh,
            egui::epaint::Primitive::Callback(_) => {
                return Err(
                    "primitif paint-callback GPU tidak dapat dirender headless; gunakan --screenshot-window di desktop interaktif"
                        .to_string(),
                );
            }
        };
        if mesh.indices.is_empty() {
            continue;
        }
        let texture = textures.get(&mesh.texture_id).ok_or_else(|| {
            format!(
                "tekstur {:?} dirujuk mesh tetapi tidak ada di textures_delta",
                mesh.texture_id
            )
        })?;
        // Kotak klip dalam piksel framebuffer (scissor GPU: floor/ceil).
        let clip = primitive.clip_rect;
        let clip_x0 = ((clip.min.x * ss as f32).floor() as i64).clamp(0, fb_w as i64);
        let clip_y0 = ((clip.min.y * ss as f32).floor() as i64).clamp(0, fb_h as i64);
        let clip_x1 = ((clip.max.x * ss as f32).ceil() as i64).clamp(0, fb_w as i64);
        let clip_y1 = ((clip.max.y * ss as f32).ceil() as i64).clamp(0, fb_h as i64);
        if clip_x1 <= clip_x0 || clip_y1 <= clip_y0 {
            continue;
        }

        for tri in mesh.indices.chunks_exact(3) {
            triangles += 1;
            let verts = [
                mesh.vertices[tri[0] as usize],
                mesh.vertices[tri[1] as usize],
                mesh.vertices[tri[2] as usize],
            ];
            let pos = [
                [verts[0].pos.x * ss as f32, verts[0].pos.y * ss as f32],
                [verts[1].pos.x * ss as f32, verts[1].pos.y * ss as f32],
                [verts[2].pos.x * ss as f32, verts[2].pos.y * ss as f32],
            ];
            let denom = (pos[1][1] - pos[2][1]) * (pos[0][0] - pos[2][0])
                + (pos[2][0] - pos[1][0]) * (pos[0][1] - pos[2][1]);
            if denom.abs() < f32::EPSILON {
                continue;
            }
            // Koefisien barisentrik w_i = a_i*x + b_i*y + c_i.
            let mut coef = [[0.0f32; 3]; 3];
            for i in 0..3 {
                let j = (i + 1) % 3;
                let k = (i + 2) % 3;
                coef[i][0] = (pos[j][1] - pos[k][1]) / denom;
                coef[i][1] = (pos[k][0] - pos[j][0]) / denom;
                coef[i][2] = (pos[j][0] * pos[k][1] - pos[k][0] * pos[j][1]) / denom;
            }
            let min_x = pos.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
            let max_x = pos.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max);
            let min_y = pos.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
            let max_y = pos.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max);
            let x0 = ((min_x.floor() as i64).max(clip_x0)).clamp(0, fb_w as i64);
            let x1 = ((max_x.ceil() as i64).min(clip_x1)).clamp(0, fb_w as i64);
            let y0 = ((min_y.floor() as i64).max(clip_y0)).clamp(0, fb_h as i64);
            let y1 = ((max_y.ceil() as i64).min(clip_y1)).clamp(0, fb_h as i64);
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            let colors = [
                color_to_f32(verts[0].color),
                color_to_f32(verts[1].color),
                color_to_f32(verts[2].color),
            ];
            let uvs = [
                [verts[0].uv.x, verts[0].uv.y],
                [verts[1].uv.x, verts[1].uv.y],
                [verts[2].uv.x, verts[2].uv.y],
            ];

            for y in y0..y1 {
                let py = y as f32 + 0.5;
                // Barisentrik di awal baris, lalu melangkah per piksel.
                let mut w = [
                    coef[0][0] * (x0 as f32 + 0.5) + coef[0][1] * py + coef[0][2],
                    coef[1][0] * (x0 as f32 + 0.5) + coef[1][1] * py + coef[1][2],
                    coef[2][0] * (x0 as f32 + 0.5) + coef[2][1] * py + coef[2][2],
                ];
                for x in x0..x1 {
                    if w[0] >= -1e-5 && w[1] >= -1e-5 && w[2] >= -1e-5 {
                        let u = w[0] * uvs[0][0] + w[1] * uvs[1][0] + w[2] * uvs[2][0];
                        let v = w[0] * uvs[0][1] + w[1] * uvs[1][1] + w[2] * uvs[2][1];
                        let texel = texture.sample(u, v);
                        // Shader egui: fragmen = warna vertex * texel
                        // (keduanya premultiplied), blending premultiplied:
                        // out = src + dst * (1 - src.a).
                        let mut src = [0.0f32; 4];
                        for i in 0..4 {
                            let vertex_c =
                                w[0] * colors[0][i] + w[1] * colors[1][i] + w[2] * colors[2][i];
                            src[i] = vertex_c * texel[i];
                        }
                        if src[3] > 0.0 {
                            let idx = y as usize * fb_w + x as usize;
                            let dst = fb[idx];
                            let inv = 1.0 - src[3].clamp(0.0, 1.0);
                            fb[idx] = [
                                src[0] + dst[0] * inv,
                                src[1] + dst[1] * inv,
                                src[2] + dst[2] * inv,
                                src[3] + dst[3] * inv,
                            ];
                        }
                    }
                    w[0] += coef[0][0];
                    w[1] += coef[1][0];
                    w[2] += coef[2][0];
                }
            }
        }
    }

    // Box-downsample supersampling + unpremultiply ke Color32.
    let mut pixels = Vec::with_capacity(width * height);
    let norm = 1.0 / (ss * ss) as f32;
    for y in 0..height {
        for x in 0..width {
            let mut acc = [0.0f32; 4];
            for dy in 0..ss {
                for dx in 0..ss {
                    let p = fb[(y * ss + dy) * fb_w + (x * ss + dx)];
                    for i in 0..4 {
                        acc[i] += p[i] * norm;
                    }
                }
            }
            let a = acc[3].clamp(0.0, 1.0);
            let to_byte = |c: f32| -> u8 {
                let unpremult = if a > 0.0 { c / a } else { 0.0 };
                (unpremult.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
            };
            pixels.push(egui::Color32::from_rgba_unmultiplied(
                to_byte(acc[0]),
                to_byte(acc[1]),
                to_byte(acc[2]),
                (a * 255.0 + 0.5) as u8,
            ));
        }
    }
    Ok((
        egui::ColorImage {
            size: [width, height],
            pixels,
        },
        triangles,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::DemoScreen;
    use std::collections::HashSet;

    #[test]
    fn wants_window_screenshot_parsing() {
        let args = vec![
            "wahadesk.exe".to_string(),
            "--screenshot-window".to_string(),
        ];
        assert!(wants_window_screenshot(&args, None));
        assert!(wants_window_screenshot(&[], Some("1")));
        assert!(!wants_window_screenshot(&[], Some("0")));
        assert!(!wants_window_screenshot(&[], Some("false")));
        assert!(!wants_window_screenshot(&[], None));
    }

    #[test]
    fn rasterize_synthetic_triangle() {
        // Tekstur putih 1x1 + segitiga merah opak menutup separuh kiri.
        let mut textures = HashMap::new();
        textures.insert(
            egui::TextureId::default(),
            CpuTexture {
                size: [1, 1],
                pixels: vec![egui::Color32::WHITE],
                options: egui::TextureOptions::LINEAR,
            },
        );
        let vertex = |x: f32, y: f32| egui::epaint::Vertex {
            pos: egui::pos2(x, y),
            uv: egui::pos2(0.5, 0.5),
            color: egui::Color32::from_rgb(255, 0, 0),
        };
        let mesh = egui::Mesh {
            indices: vec![0, 1, 2],
            vertices: vec![vertex(0.0, 0.0), vertex(10.0, 0.0), vertex(0.0, 10.0)],
            texture_id: egui::TextureId::default(),
        };
        let primitives = vec![egui::ClippedPrimitive {
            clip_rect: egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(10.0, 10.0)),
            primitive: egui::epaint::Primitive::Mesh(mesh),
        }];
        let (image, triangles) = rasterize(
            &primitives,
            &textures,
            10,
            10,
            1,
            Instant::now() + Duration::from_secs(10),
        )
        .expect("rasterisasi sintetis");
        assert_eq!(triangles, 1);
        assert_eq!(image.pixels[0], egui::Color32::from_rgb(255, 0, 0));
        // Sudut kanan bawah di luar segitiga: tetap latar tema.
        assert_eq!(image.pixels[9 * 10 + 9], BG_SURFACE);
    }

    #[test]
    fn headless_demo_chat_renders_nonblank_image() {
        let cfg = DemoConfig::new(DemoScreen::Chat);
        let (image, frames, primitives, triangles) = render_demo_image(
            &cfg,
            1440,
            900,
            0.2,
            1,
            Instant::now() + Duration::from_secs(60),
        )
        .expect("render headless demo chat");
        assert_eq!(image.size, [1440, 900]);
        assert!(frames >= 2 && primitives > 0 && triangles > 0);
        // Bukti tidak kosong/polos: banyak warna berbeda dan alfa opak.
        let distinct: HashSet<[u8; 4]> = image
            .pixels
            .iter()
            .step_by(37)
            .map(|p| p.to_array())
            .collect();
        assert!(
            distinct.len() > 50,
            "gambar headless tampak polos: {} warna sampel",
            distinct.len()
        );
        assert!(image.pixels.iter().all(|p| p.a() == 255));
    }
}
