//! Live: what's happening in the running game, as component cards with ring gauges, then charts.

use super::heading;
use crate::charts::{self, ChartOpts};
use crate::theme::*;
use crate::{widgets, App};
use eframe::egui::{self, RichText};
use rigpulse_common::now_ms;

impl App {
    pub(crate) fn live_page(&mut self, ui: &mut egui::Ui) {
        self.banners(ui);
        let Some(sid) = self.live_sid else {
            heading(ui, "Live", "");
            card(ui, |ui| {
                ui.set_min_height(200.0);
                ui.vertical_centered(|ui| {
                    ui.add_space(50.0);
                    ui.label(RichText::new("No game running").size(22.0).strong());
                    ui.label(muted("Start any game from your library. Recording begins within 2 seconds."));
                });
            });
            return;
        };
        let Some((game, start)) = self.sessions.iter().find(|s| s.id == sid).map(|s| (s.game.clone(), s.start_ms)) else { return };
        let last = self.live.last().cloned().unwrap_or_default();

        ui.horizontal(|ui| {
            ui.label(RichText::new(&game).size(28.0).strong());
            widgets::pill(ui, &format!("RECORDING {}", fmt_dur((now_ms() - start) as f64 / 1000.0)), CELADON);
        });
        ui.add_space(6.0);
        if let Some(sm) = &self.live_summary {
            widgets::limiter_card(ui, sm, "This session so far");
        }

        let ghz = |m: Option<f64>| fmt_opt(m.map(|v| v / 1000.0), 2, " GHz");
        let cols = if ui.available_width() > 900.0 { 4 } else { 2 };
        type Card<'a> = Box<dyn Fn(&mut egui::Ui) + 'a>;
        let cards: Vec<Card> = vec![
            Box::new(|ui: &mut egui::Ui| {
                card(ui, |ui| {
                    ui.label(RichText::new("FPS").size(18.0).strong());
                    ui.label(muted(if last.fg { "game in front" } else { "game in background" }));
                    ui.vertical_centered(|ui| {
                        ui.add_space(14.0);
                        ui.label(RichText::new(fmt_opt(last.fps, 0, "")).size(46.0).family(semibold_family()).color(fps_color(last.fps)));
                        ui.label(muted("FPS"));
                        ui.add_space(12.0);
                    });
                    widgets::kv(ui, "1% low (60 s)", fmt_opt(last.low1, 0, ""));
                    widgets::kv(ui, "0.1% low (60 s)", fmt_opt(last.low01, 0, ""));
                    widgets::kv(ui, "Longest frame", fmt_opt(last.ft_max, 1, " ms"));
                });
            }),
            Box::new(|ui: &mut egui::Ui| {
                widgets::gauge_card(ui, "CPU", "total load", last.cpu, load_color(last.cpu), None, |ui| {
                    widgets::kv(ui, "Busiest game thread", fmt_opt(last.game_thread, 0, "%"));
                    widgets::kv(ui, "Busiest core", fmt_opt(last.core_max, 0, "%"));
                    widgets::kv(ui, "Clock", ghz(last.cpu_mhz));
                    widgets::kv(ui, "Power", fmt_opt(last.cpu_w, 0, " W"));
                });
            }),
            Box::new(|ui: &mut egui::Ui| {
                widgets::gauge_card(ui, "GPU", "3D load", last.gpu, gpu_color(last.gpu), None, |ui| {
                    widgets::kv(ui, "Temperature", fmt_opt(last.gpu_temp, 0, " °C"));
                    widgets::kv(ui, "Clock", ghz(last.gpu_mhz));
                    widgets::kv(ui, "Power", fmt_opt(last.gpu_w, 0, " W"));
                    widgets::kv(ui, "VRAM", fmt_opt(last.gpu_vram_gb, 1, " GB"));
                });
            }),
            Box::new(|ui: &mut egui::Ui| {
                widgets::gauge_card(ui, "RAM", "system memory", last.ram, ram_color(last.ram), None, |ui| {
                    widgets::kv(ui, "In use", fmt_opt(last.ram_used_gb, 1, " GB"));
                    widgets::kv(ui, "Ping · router", fmt_opt(last.ping_gw, 0, " ms"));
                    widgets::kv(ui, "Ping · internet", fmt_opt(last.ping_net, 0, " ms"));
                    widgets::kv(ui, "Game process", fmt_opt(last.game_cpu, 1, "% CPU"));
                });
            }),
        ];
        for row in cards.chunks(cols) {
            ui.columns(cols, |c| {
                for (i, f) in row.iter().enumerate() {
                    f(&mut c[i]);
                }
            });
        }

        let mut show = self.show_charts;
        card(ui, |ui| {
            ui.horizontal(|ui| {
                section_title(ui, "Whole session so far");
                ui.add_space(12.0);
                charts::toggles(ui, &mut show);
            });
            charts::stack(ui, "live", &self.live, start, &show, &ChartOpts {
                link: "live", height: 120.0, max_points: 1200, interactive: false, markers: &[], y_max: None,
                clock_peak_mhz: self.live_summary.as_ref().and_then(|s| s.cpu_mhz_peak),
            });
        });
        self.show_charts = show;
    }
}

