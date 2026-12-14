//! One file per page. Each adds `impl App` methods; child modules can use App's private fields.

mod home;
mod library;
mod live;
mod sessions;
mod settings;

use crate::theme::*;
use eframe::egui::{self, RichText};

/// Page heading with an optional muted subtitle.
pub(crate) fn heading(ui: &mut egui::Ui, title: &str, sub: &str) {
    ui.label(RichText::new(title).size(28.0).strong().color(TEXT));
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
