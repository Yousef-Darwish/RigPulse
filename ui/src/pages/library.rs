//! Library: games found in your launchers, as a grid of cards with play stats and a record switch.

use super::heading;
use crate::theme::*;
use crate::{fmt_date, widgets, App};
use eframe::egui::{self, vec2, RichText, Stroke};

impl App {
    pub(crate) fn library_page(&mut self, ui: &mut egui::Ui) {
        heading(ui, "Library", "Games found in Steam, Riot, Epic, EA, Ubisoft, Battle.net, GOG and Xbox. RigPulse records them automatically.");
        let mut changed = false;
        let mut cfg_changed = false;
        ui.horizontal(|ui| {
            let scanning = self.scan_rx.is_some();
            if ui.add_enabled(!scanning, egui::Button::new(if scanning { "Scanning…" } else { "Rescan now" })).clicked() {
                self.start_scan();
            }
            ui.add(egui::TextEdit::singleline(&mut self.lib_search).hint_text("Search games").desired_width(220.0));
            cfg_changed |= ui.checkbox(&mut self.cfg.auto_detect, "Record library games automatically").changed();
            if self.lib.scanned_ms > 0 {
                ui.label(muted(format!("Last scan {}", fmt_date(self.lib.scanned_ms))));
            }
        });
        ui.add_space(8.0);

        let q = self.lib_search.to_lowercase();
        let paths: Vec<String> = self.lib.games.iter().map(|g| g.art.clone()).collect();
        if self.load_art(ui.ctx(), &paths) {
            ui.ctx().request_repaint();
        }
        let art = &self.art;
        let sessions = &self.sessions;
        let stats = |name: &str| {
            let mine: Vec<_> = sessions.iter().filter(|s| s.game == name).collect();
            (mine.len(), mine.iter().map(|s| s.start_ms).max())
        };
        // Fixed-size cards in rows, as many per row as fit.
        let gap = 14.0;
        let cols = (((ui.available_width() + gap) / (175.0 + gap)).floor() as usize).max(1);
        let card_w = (ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32;
        let mut shown: Vec<&mut rigpulse_common::library::Game> =
            self.lib.games.iter_mut().filter(|g| q.is_empty() || g.name.to_lowercase().contains(&q)).collect();
        for row in shown.chunks_mut(cols) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for g in row.iter_mut() {
                    let (count, last) = stats(&g.name);
                    ui.allocate_ui_with_layout(vec2(card_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_width(card_w);
                        // Hone-style card: cover edge to edge on top (3:4), details underneath.
                        egui::Frame::new().fill(CARD).stroke(Stroke::new(1.0, BORDER)).corner_radius(12).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing.y = 4.0;
                            let w = ui.available_width();
                            let tex = art.get(&g.art).and_then(|t| t.as_ref());
                            let top = egui::CornerRadius { nw: 11, ne: 11, sw: 0, se: 0 };
                            widgets::art_tile(ui, &g.name, tex, &g.art_kind, vec2(w, w * 4.0 / 3.0), top);
                            egui::Frame::new().inner_margin(egui::Margin { left: 14, right: 12, top: 8, bottom: 12 }).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(egui::Label::new(RichText::new(&g.name).size(17.0).strong()).truncate());
                                ui.label(muted(match (count, last) {
                                    (0, _) => "Not played yet".to_string(),
                                    (n, Some(t)) => format!("{n} session{} · {}", if n == 1 { "" } else { "s" }, fmt_date(t)),
                                    (n, None) => format!("{n} sessions"),
                                }));
                                ui.add_space(2.0);
                                ui.horizontal(|ui| {
                                    widgets::pill(ui, &g.source.to_uppercase(), CELADON);
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        changed |= ui.checkbox(&mut g.enabled, "Record").on_hover_text("Record this game automatically").changed();
                                    });
                                });
                            });
                        });
                    });
                }
            });
            ui.add_space(gap - 10.0);
        }
        if self.lib.games.is_empty() {
            card(ui, |ui| {
                ui.label(muted("No games found. Press Rescan, or add a game by its exe name in Settings > Extra games."));
            });
        }
        if changed {
            self.lib.save();
            self.toast("Saved");
        }
        if cfg_changed {
            self.cfg.save();
            self.toast("Saved");
        }
    }
}
