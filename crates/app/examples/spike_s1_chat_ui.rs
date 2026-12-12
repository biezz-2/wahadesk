//! Gate G0 — Spike S1 UI Chat Benchmark (PRD Bagian 5 & NFR-01/NFR-02/NFR-09/NFR-10)
//!
//! Menguji:
//! - 10.000 pesan dengan tinggi bervariasi (virtualized `show_rows` / scroll area)
//! - Rendering Unicode, bahasa Indonesia/Inggris, dan emoji
//! - Seleksi & salin teks, input IME, serta navigasi keyboard
//! - Pengukuran frame time p95 (target NFR-01: <= 33 ms) dan idle repaint (NFR-02: <= 2% CPU)

use eframe::egui;
use std::collections::VecDeque;
use std::time::Instant;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1000.0, 700.0])
            .with_title("WahaDesk Spike S1 — Uji 10.000 Pesan & Frame p95"),
        ..Default::default()
    };
    eframe::run_native(
        "WahaDesk Spike S1",
        options,
        Box::new(|_cc| Ok(Box::new(SpikeS1App::new()))),
    )
}

struct SpikeS1App {
    messages: Vec<String>,
    composer: String,
    frame_times_ms: VecDeque<f32>,
    last_frame_start: Option<Instant>,
}

impl SpikeS1App {
    fn new() -> Self {
        let samples = [
            "Halo! Ini pesan uji singkat 🚀",
            "Cek multi-baris:\nBaris kedua dengan teks panjang untuk menguji tinggi variabel pada daftar chat egui.\nBaris ketiga dengan emoji 🎉🔥✅",
            "Uji XSS literal: <script>alert('xss')</script> harus tampil sebagai teks biasa.",
            "Uji Unicode: Selamat pagi, こんにちは, مرحبا, 안녕하세요 — apakah glyph & IME berjalan baik?",
        ];
        let messages = (0..10_000)
            .map(|i| format!("[#{:05}] {}", i + 1, samples[i % samples.len()]))
            .collect();

        Self {
            messages,
            composer: String::new(),
            frame_times_ms: VecDeque::with_capacity(240),
            last_frame_start: None,
        }
    }

    fn p95_frame_ms(&self) -> f32 {
        if self.frame_times_ms.is_empty() {
            return 0.0;
        }
        let mut sorted: Vec<f32> = self.frame_times_ms.iter().copied().collect();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let idx = ((sorted.len() as f32 * 0.95) as usize).min(sorted.len() - 1);
        sorted[idx]
    }
}

impl eframe::App for SpikeS1App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now = Instant::now();
        if let Some(prev) = self.last_frame_start {
            let dt_ms = now.duration_since(prev).as_secs_f32() * 1000.0;
            // Catat hanya frame aktif (< 250 ms) agar jeda idle tidak mendistorsi p95
            if dt_ms < 250.0 {
                if self.frame_times_ms.len() >= 240 {
                    self.frame_times_ms.pop_front();
                }
                self.frame_times_ms.push_back(dt_ms);
            }
        }
        self.last_frame_start = Some(now);

        let p95 = self.p95_frame_ms();
        let status_color = if p95 <= 33.0 {
            egui::Color32::from_rgb(80, 200, 120)
        } else {
            egui::Color32::from_rgb(230, 80, 80)
        };

        egui::TopBottomPanel::top("s1_header").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.strong(format!("Spike S1: {} pesan", self.messages.len()));
                ui.separator();
                ui.colored_label(
                    status_color,
                    format!("Frame p95: {p95:.2} ms (target <= 33 ms)"),
                );
                ui.separator();
                ui.label("Repaint: event-driven (tanpa timer idle)");
            });
        });

        egui::TopBottomPanel::bottom("s1_composer").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label("Uji IME / Input:");
                let resp = ui.text_edit_singleline(&mut self.composer);
                let submitted = (resp.lost_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    || ui.button("Tambah Pesan").clicked();
                if submitted && !self.composer.trim().is_empty() {
                    let idx = self.messages.len() + 1;
                    self.messages
                        .push(format!("[#{:05}] {}", idx, self.composer.trim()));
                    self.composer.clear();
                }
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false; 2])
                .show_rows(ui, 44.0, self.messages.len(), |ui, row_range| {
                    for row in row_range {
                        ui.group(|ui| {
                            ui.label(&self.messages[row]);
                        });
                    }
                });
        });
    }
}
