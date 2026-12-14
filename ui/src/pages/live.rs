//! Live: what's happening in the running game, as component cards with ring gauges, then charts.

use super::heading;
use crate::charts::{self, ChartOpts};
use crate::theme::*;
use crate::{widgets, App};
use eframe::egui::{self, RichText, Stroke};
use rigpulse_common::now_ms;

impl App {
    pub(crate) fn banners(&mut self, ui: &mut egui::Ui) {
        if self.fps_missing() {
            card(ui, |ui| {
                if self.perm_done {
                    ui.label(RichText::new("FPS capture allowed").strong().color(GREEN));
                    ui.label(muted("Sign out of Windows and back in (or restart) once so it takes effect. Then FPS appears automatically."));
                    return;
                }
                ui.label(RichText::new("FPS isn't recorded on this account yet").strong().color(ORANGE));
                ui.label(muted(
                    "Windows only lets members of the built-in \"Performance Log Users\" group read frame-time events. \
                     Allowing it needs one admin prompt and a sign-out; RigPulse itself keeps running without admin. \
                     Everything else (CPU, GPU, RAM, ping) is recorded either way.",
                ));
                let busy = self.perm_rx.is_some();
                if ui.add_enabled(!busy, egui::Button::new(if busy { "Waiting for Windows…" } else { "Allow FPS capture" })).clicked() {
                    self.request_fps_permission();
                }
            });
        }
        if !self.agent_running() {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_max_width(ui.available_width() - 150.0);
                        ui.label(RichText::new("The background collector isn't running").strong().color(ORANGE));
                        ui.label(muted("It starts with Windows and records automatically when a game opens. It uses almost nothing while idle."));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::gold_button(ui, "Install & start").clicked() {
                            self.run_agent("--install");
                        }
                    });
                });
            });
        }
    }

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
            limiter_card(ui, sm, "Right now (last 2 minutes)");
        }

        let ghz = |m: Option<f64>| fmt_opt(m.map(|v| v / 1000.0), 2, " GHz");
        let cols = if ui.available_width() > 900.0 { 4 } else { 2 };
        let cards: Vec<Box<dyn Fn(&mut egui::Ui)>> = vec![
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
                widgets::gauge_card(ui, "CPU", "total load", last.cpu, &fmt_opt(last.cpu, 0, "%"), load_color(last.cpu), &[
                    ("Busiest game thread", fmt_opt(last.game_thread, 0, "%")),
                    ("Busiest core", fmt_opt(last.core_max, 0, "%")),
                    ("Clock", ghz(last.cpu_mhz)),
                    ("Power", fmt_opt(last.cpu_w, 0, " W")),
                ]);
            }),
            Box::new(|ui: &mut egui::Ui| {
                widgets::gauge_card(ui, "GPU", "3D load", last.gpu, &fmt_opt(last.gpu, 0, "%"), gpu_color(last.gpu), &[
                    ("Temperature", fmt_opt(last.gpu_temp, 0, " °C")),
                    ("Clock", ghz(last.gpu_mhz)),
                    ("Power", fmt_opt(last.gpu_w, 0, " W")),
                    ("VRAM", fmt_opt(last.gpu_vram_gb, 1, " GB")),
                ]);
            }),
            Box::new(|ui: &mut egui::Ui| {
                widgets::gauge_card(ui, "RAM", "system memory", last.ram, &fmt_opt(last.ram, 0, "%"), ram_color(last.ram), &[
                    ("In use", fmt_opt(last.ram_used_gb, 1, " GB")),
                    ("Ping · router", fmt_opt(last.ping_gw, 0, " ms")),
                    ("Ping · internet", fmt_opt(last.ping_net, 0, " ms")),
                    ("Game process", fmt_opt(last.game_cpu, 1, "% CPU")),
                ]);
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
                section_title(ui, "Last 10 minutes");
                ui.add_space(12.0);
                charts::toggles(ui, &mut show);
            });
            charts::stack(ui, "live", &self.live, start, &show, &ChartOpts {
                link: "live", height: 120.0, max_points: 600, interactive: false, markers: &[], y_max: None, threshold: None,
            });
        });
        self.show_charts = show;
    }
}

/// The "what limits you" callout used on Live and in reports. The card itself stays neutral; only the
/// left bar and each problem's badge carry a severity colour, so separate problems stay easy to tell apart.
pub(crate) fn limiter_card(ui: &mut egui::Ui, sm: &rigpulse_common::report::Summary, heading: &str) {
    use rigpulse_common::report::Severity;
    // No findings yet (too little gameplay) is neutral, not "good".
    let accent = sm.findings.iter().map(|f| f.severity).max().map_or(SLATE, severity_color);
    let issues: Vec<_> = sm.findings.iter().filter(|f| f.severity >= Severity::Warn).collect();
    let count = |s: Severity, one: &str, many: &str| match issues.iter().filter(|f| f.severity == s).count() {
        0 => None,
        1 => Some(format!("1 {one}")),
        n => Some(format!("{n} {many}")),
    };
    let tally: Vec<String> = [count(Severity::Bad, "problem", "problems"), count(Severity::Warn, "warning", "warnings")].into_iter().flatten().collect();
    let shown = egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(12)
        .inner_margin(egui::Margin { left: 22, right: 16, top: 16, bottom: 16 })
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(eyebrow(heading));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(muted(if tally.is_empty() { "No problems found".to_string() } else { tally.join(" · ") }));
                });
            });
            ui.label(eyebrow("What limited FPS"));
            ui.label(RichText::new(&sm.limiter).size(20.0).family(semibold_family()).color(CELADON));
            // Problems first, each with its own badge; the top one keeps its full explanation.
            let list: Vec<_> = if issues.is_empty() { sm.findings.iter().take(1).collect() } else { issues.into_iter().take(3).collect() };
            for (i, f) in list.iter().enumerate() {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    widgets::severity_badge(ui, f.severity);
                    ui.label(RichText::new(&f.title).strong().color(TEXT));
                });
                if i == 0 {
                    ui.label(RichText::new(&f.detail).color(MUTED));
                }
                if let Some(fix) = &f.fix {
                    ui.label(RichText::new(format!("Fix: {fix}")).color(CELADON));
                }
            }
        });
    // Severity bar down the left edge, coloured by the worst problem.
    let r = shown.response.rect;
    ui.painter().rect_filled(egui::Rect::from_min_size(r.min + egui::vec2(8.0, 16.0), egui::vec2(4.0, r.height() - 32.0)), 2.0, accent);
}
