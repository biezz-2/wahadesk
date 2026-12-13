mod app_state;
mod assistant_summary;
mod demo;
mod embedded_engine;
mod headless_screenshot;
mod notify;
mod message_ops;
mod pin_lock;
mod theme;
mod ui;
mod voice;
mod worker;

use directories::ProjectDirs;
use eframe::egui;
use eframe::App as _;
use std::path::PathBuf;

use app_state::WahaDeskApp;
use demo::{parse_demo_config, ScreenshotHarness};
use theme::{apply_figcraft_dark_theme, configure_fonts, WINDOW_DEFAULT_H, WINDOW_DEFAULT_W};

/// Wrapper tipis agar harness screenshot berjalan tanpa hook di
/// `app_state.rs`: render aplikasi seperti biasa, lalu tick harness.
struct HarnessApp {
    inner: WahaDeskApp,
    screenshot: Option<ScreenshotHarness>,
}

impl eframe::App for HarnessApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.inner.update(ctx, frame);
        if let Some(harness) = self.screenshot.as_mut() {
            harness.tick(ctx);
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.inner.save(storage);
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        self.inner.on_exit(gl);
    }
}

fn main() -> eframe::Result<()> {
    // AUMID sendiri agar toast Windows tampil sebagai WahaDesk.
    notify::set_process_aumid();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let args: Vec<String> = std::env::args().collect();
    let env_demo = std::env::var("WAHADESK_DEMO").ok();
    let env_screen = std::env::var("WAHADESK_DEMO_SCREEN").ok();
    let env_screenshot = std::env::var("WAHADESK_SCREENSHOT").ok();
    let env_window = std::env::var("WAHADESK_WINDOW").ok();
    let demo_cfg = parse_demo_config(
        &args,
        env_demo.as_deref(),
        env_screen.as_deref(),
        env_screenshot.as_deref(),
        env_window.as_deref(),
    );
    if demo_cfg.is_none()
        && args.iter().any(|a| {
            a == "--screenshot"
                || a.starts_with("--screenshot=")
                || a.starts_with("--window")
                || a == "--screenshot-window"
        })
    {
        eprintln!(
            "[wahadesk-screenshot] --screenshot/--window/--screenshot-window hanya aktif bersama --demo; diabaikan"
        );
    }

    // Screenshot demo bawaan HEADLESS (tanpa jendela/display) agar aman di
    // sesi SSH/CI non-interaktif: harness jendela lama menggantung di sana
    // karena frame event-loop tidak pernah tiba (lihat headless_screenshot.rs).
    // `--screenshot-window` / WAHADESK_SCREENSHOT_WINDOW=1 memilih jalur
    // eframe lama (butuh desktop interaktif).
    if let Some(cfg) = &demo_cfg {
        if let Some(path) = &cfg.screenshot {
            let env_window_shot = std::env::var("WAHADESK_SCREENSHOT_WINDOW").ok();
            if !headless_screenshot::wants_window_screenshot(&args, env_window_shot.as_deref()) {
                match headless_screenshot::render_demo_screenshot(cfg, path) {
                    Ok(report) => {
                        eprintln!(
                            "[wahadesk-screenshot] tersimpan (headless): {} ({}x{} px, {} frame, {} primitif, {} segitiga, {:?})",
                            path.display(),
                            report.width,
                            report.height,
                            report.frames,
                            report.primitives,
                            report.triangles,
                            report.elapsed
                        );
                        return Ok(());
                    }
                    Err(err) => {
                        eprintln!("[wahadesk-screenshot] GAGAL (headless): {err}");
                        std::process::exit(1);
                    }
                }
            }
        }
    }

    let db_path = default_db_path();
    let title = if demo_cfg.is_some() {
        "WahaDesk (Demo)"
    } else {
        "WahaDesk"
    };
    // Ukuran jendela harness: --window=1440x900 (hanya mode demo).
    // Bila screenshot diminta tanpa --window, pakai ukuran golden 1440x900.
    let (window_w, window_h) = match demo_cfg.as_ref() {
        Some(cfg) => match cfg.window {
            Some((w, h)) => (w as f32, h as f32),
            None => (WINDOW_DEFAULT_W, WINDOW_DEFAULT_H),
        },
        None => (WINDOW_DEFAULT_W, WINDOW_DEFAULT_H),
    };
    let screenshot_mode = demo_cfg
        .as_ref()
        .map(|cfg| cfg.screenshot.is_some())
        .unwrap_or(false);
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([window_w, window_h])
        .with_title(title);
    if screenshot_mode {
        // Kunci ukuran agar PNG persis ukuran yang diminta (poin logis;
        // piksel fisik = poin x pixels_per_point, jadi pakai scaling 100%).
        viewport = viewport
            .with_min_inner_size([window_w, window_h])
            .with_max_inner_size([window_w, window_h])
            .with_resizable(false)
            .with_visible(false);
    } else {
        viewport = viewport.with_min_inner_size([
            crate::ui::responsive::WINDOW_MIN_W,
            crate::ui::responsive::WINDOW_MIN_H,
        ]);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "WahaDesk",
        options,
        Box::new(move |cc| {
            configure_fonts(&cc.egui_ctx);
            apply_figcraft_dark_theme(&cc.egui_ctx);
            let (app, screenshot) = match demo_cfg {
                Some(cfg) => {
                    let screenshot = cfg.screenshot.clone().map(ScreenshotHarness::new);
                    (WahaDeskApp::new_demo(cc.egui_ctx.clone(), cfg), screenshot)
                }
                None => (WahaDeskApp::new(cc.egui_ctx.clone(), db_path), None),
            };
            Ok(Box::new(HarnessApp {
                inner: app,
                screenshot,
            }))
        }),
    )
}

fn default_db_path() -> PathBuf {
    if let Some(dirs) = ProjectDirs::from("io", "wahadesk", "WahaDesk") {
        dirs.data_local_dir().join("cache.db")
    } else {
        PathBuf::from("wahadesk-cache.db")
    }
}
