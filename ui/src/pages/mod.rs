//! One file per page. Each adds `impl App` methods; child modules can use App's private fields.

mod addons;
mod home;
mod library;
mod performance;
mod live;
mod sessions;
mod settings;
mod system;

pub(crate) use sessions::breakdown_rows;

use crate::theme::*;
use eframe::egui::{self, RichText};

/// Page heading with an optional muted subtitle.
pub(crate) fn heading(ui: &mut egui::Ui, title: &str, sub: &str) {
    // Celadon headline with a short gold rule under it (the brand reference's "touch of gold").
    ui.label(RichText::new(title).size(28.0).family(semibold_family()).color(CELADON));
    let (rule, _) = ui.allocate_exact_size(egui::vec2(40.0, 2.0), egui::Sense::hover());
    ui.painter().rect_filled(rule, 1.0, GOLD);
    if !sub.is_empty() {
        ui.label(muted(sub));
    }
    ui.add_space(8.0);
}

/// Two columns with a fixed share for the left one (Hone-style 62/38 split).
pub(crate) fn split(ui: &mut egui::Ui, left_share: f32, left: impl FnOnce(&mut egui::Ui), right: impl FnOnce(&mut egui::Ui)) {
    let w = ui.available_width();
    if w < 820.0 {
        // Narrow window: stack instead of side by side.
        left(ui);
        right(ui);
        return;
    }
    let lw = w * left_share - 8.0;
    let rw = w - lw - 16.0;
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(lw);
            left(ui);
        });
        ui.add_space(8.0);
        ui.vertical(|ui| {
            ui.set_width(rw);
            right(ui);
        });
    });
}

/// Setup banners shown at the top of Live and Settings: FPS capture not allowed yet, collector not running.
impl crate::App {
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
                        if crate::widgets::gold_button(ui, "Install & start").clicked() {
                            self.run_agent("--install");
                        }
                    });
                });
            });
        }
    }
}
