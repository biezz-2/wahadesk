mod app_state;
mod demo;
mod embedded_engine;
mod pin_lock;
mod theme;
mod ui;
mod voice;
mod worker;

use directories::ProjectDirs;
use eframe::egui;
use std::path::PathBuf;

use app_state::WahaDeskApp;
use demo::parse_demo_config;
use theme::{apply_figcraft_dark_theme, configure_fonts, WINDOW_DEFAULT_H, WINDOW_DEFAULT_W};

fn main() -> eframe::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let args: Vec<String> = std::env::args().collect();
    let env_demo = std::env::var("WAHADESK_DEMO").ok();
    let env_screen = std::env::var("WAHADESK_DEMO_SCREEN").ok();
    let demo_cfg = parse_demo_config(&args, env_demo.as_deref(), env_screen.as_deref());

    let db_path = default_db_path();
    let title = if demo_cfg.is_some() {
        "WahaDesk (Demo)"
    } else {
        "WahaDesk"
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([WINDOW_DEFAULT_W, WINDOW_DEFAULT_H])
            .with_min_inner_size([900.0, 580.0])
            .with_title(title),
        ..Default::default()
    };

    eframe::run_native(
        "WahaDesk",
        options,
        Box::new(move |cc| {
            configure_fonts(&cc.egui_ctx);
            apply_figcraft_dark_theme(&cc.egui_ctx);
            let app = match demo_cfg {
                Some(cfg) => WahaDeskApp::new_demo(cc.egui_ctx.clone(), cfg),
                None => WahaDeskApp::new(cc.egui_ctx.clone(), db_path),
            };
            Ok(Box::new(app))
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
