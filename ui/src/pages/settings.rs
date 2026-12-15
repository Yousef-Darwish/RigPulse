//! Settings: collector, extra games/exclusions, what to track, game-time actions, storage.

use super::heading;
use crate::theme::*;
use crate::{App, Tab};
use eframe::egui::{self, RichText};
use rigpulse_common::db;
use std::time::{Duration, Instant};

impl App {
    pub(crate) fn settings_page(&mut self, ui: &mut egui::Ui) {
        heading(ui, "Settings", "");
        self.banners(ui);
        let mut changed = false;

        section_title(ui, "Background collector");
        card(ui, |ui| {
            let running = self.agent_running();
            ui.label(RichText::new(if running { "Running" } else { "Not running" }).strong().color(if running { GREEN } else { RED }));
            ui.label(muted("Starts at sign-in with normal user rights. While no game runs it checks once every 2 seconds and uses about 7 MB. No ads, no telemetry; data stays on this PC."));
            ui.horizontal(|ui| {
                if ui.button("Install / restart").clicked() {
                    self.run_agent("--install");
                }
                if ui.button("Remove").clicked() {
                    self.run_agent("--uninstall");
                }
                if ui.button("Open data folder").clicked() {
                    let _ = std::process::Command::new("explorer").arg(rigpulse_common::data_dir()).spawn();
                }
            });
            if let Some(c) = &self.caps {
                ui.label(muted(format!(
                    "This PC: {} · FPS capture {} · CPU power {}",
                    if c.gpu_name.is_empty() { "GPU unknown".to_string() } else { c.gpu_name.clone() },
                    if c.fps_ok { "on" } else { "needs permission" },
                    if c.cpu_power { "available" } else { "not reported" }
                )));
            }
        });

        section_title(ui, "Games");
        card(ui, |ui| {
            ui.horizontal(|ui| {
                changed |= ui.checkbox(&mut self.cfg.auto_detect, "Record games in my library automatically").changed();
                if ui.button("Open library").clicked() {
                    self.tab = Tab::Library;
                }
            });
            changed |= ui.checkbox(&mut self.cfg.download_covers, "Download missing game covers").changed();
            ui.label(muted(
                "      For games whose launcher keeps no cover on this PC, the window fetches one once from the Microsoft Store \
                 catalogue or Steam (only the game's name or Steam id is sent) and keeps it in RigPulse\\art.",
            ));
            changed |= ui.checkbox(&mut self.cfg.check_updates, "Check for RigPulse updates").changed();
            ui.label(muted(if self.update_note.is_empty() {
                "      Once a day the window asks GitHub whether a newer RigPulse is out; nothing about you or this PC is sent. Copies installed with RigPulse Setup only."
            } else {
                &self.update_note
            }));
            ui.add_space(4.0);
            ui.label(muted("Extra games outside any launcher (exe name). Also a fallback if a game's anti-cheat hides its install folder."));
            changed |= edit_list(ui, "games", &mut self.cfg.games, &mut self.new_game, "e.g. javaw.exe");
            ui.add_space(6.0);
            ui.label(muted("Never record these exe names, even inside a game folder."));
            changed |= edit_list(ui, "ignore", &mut self.cfg.ignore, &mut self.new_ignore, "e.g. LeagueClientUx.exe");
        });

        section_title(ui, "What to track");
        card(ui, |ui| {
            ui.label(muted("Anything turned off is not measured at all, so it costs nothing. Its columns stay empty."));
            let gpu_help = match self.caps.as_ref().map(|c| (c.gpu_source.as_str(), c.gpu_name.as_str())) {
                Some(("nvml", n)) => format!("{n}: usage, temperature, clocks, power, VRAM and throttle reasons."),
                Some(("pdh", n)) => format!("{n}: usage only (temperature and power need an NVIDIA card)."),
                _ => "NVIDIA: full detail. Other GPUs: usage only.".to_string(),
            };
            let f = &mut self.cfg.features;
            changed |= toggle(ui, &mut f.fps, "FPS, 1% / 0.1% lows and stutters", "Reads the frame events Windows already logs. Nothing is injected into the game.");
            changed |= toggle(ui, &mut f.game_threads, "Busiest game thread", "Shows whether one CPU thread is holding FPS back. Reads thread times once per sample.");
            changed |= toggle(ui, &mut f.gpu, "GPU", &gpu_help);
            changed |= toggle(ui, &mut f.ping, "Ping to router and internet", "Two tiny pings a second; separates local-network problems from ISP problems.");
            changed |= toggle(ui, &mut f.background_apps, "Background apps", "Top 6 apps by CPU every 5 seconds.");
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Sample every");
                for s in [1u64, 2, 5] {
                    changed |= ui.selectable_value(&mut self.cfg.sample_secs, s, format!("{s} s")).changed();
                }
                ui.label(muted("(FPS lows always use every frame)"));
            });
        });

        section_title(ui, "During games");
        card(ui, |ui| {
            ui.label(muted(
                "These apps are closed when a game starts and reopened when it ends. Apps with a window are asked to close \
                 first; if one stays open (for example to ask about unsaved work), it is left running.",
            ));
            changed |= edit_list(ui, "close", &mut self.cfg.close_during_game, &mut self.new_close, "e.g. Medal.exe");
            changed |= ui.checkbox(&mut self.cfg.reopen_after_game, "Reopen them after the game").changed();
        });

        section_title(ui, "Storage");
        card(ui, |ui| {
            if self.storage_at.is_none_or(|t| t.elapsed() > Duration::from_secs(10)) {
                if let Some(c) = &self.store {
                    self.storage = db::storage(c);
                }
                self.storage_at = Some(Instant::now());
            }
            let (bytes, n) = self.storage;
            ui.label(format!("{:.1} MB in {n} sessions (about 0.3 MB per hour of play at 1-second samples)", bytes as f64 / 1_048_576.0));
            ui.horizontal(|ui| {
                ui.label("Delete sessions older than");
                changed |= ui.add(egui::DragValue::new(&mut self.cfg.keep_days).range(0..=3650).suffix(" days")).changed();
                ui.label(muted("(0 = never)"));
            });
            ui.horizontal(|ui| {
                ui.label("Keep total under");
                changed |= ui.add(egui::DragValue::new(&mut self.cfg.max_storage_mb).range(0..=100_000).suffix(" MB")).changed();
                ui.label(muted("(0 = no limit; oldest deleted first)"));
            });
            if ui.button("Clean up now").clicked() {
                if let Some(c) = &self.store {
                    let n = db::prune(c, self.cfg.keep_days, self.cfg.max_storage_mb);
                    self.toast(format!("Removed {n} old sessions"));
                    self.storage_at = None;
                    self.last_poll = None;
                    self.list_at = None;
                }
            }
        });

        if changed {
            self.cfg.save();
            self.toast("Saved");
        }
    }
}

fn edit_list(ui: &mut egui::Ui, id: &str, list: &mut Vec<String>, input: &mut String, hint: &str) -> bool {
    let mut changed = false;
    let mut remove = None;
    egui::Grid::new(id).num_columns(2).spacing([24.0, 4.0]).show(ui, |ui| {
        for (i, g) in list.iter().enumerate() {
            ui.label(g);
            if ui.small_button("Remove").clicked() {
                remove = Some(i);
            }
            ui.end_row();
        }
    });
    if let Some(i) = remove {
        list.remove(i);
        changed = true;
    }
    ui.horizontal(|ui| {
        let r = ui.add(egui::TextEdit::singleline(input).hint_text(hint).desired_width(260.0));
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if (ui.button("Add").clicked() || enter) && !input.trim().is_empty() {
            let v = input.trim().to_string();
            if !list.iter().any(|g| g.eq_ignore_ascii_case(&v)) {
                list.push(v);
                changed = true;
            }
            input.clear();
        }
    });
    changed
}

fn toggle(ui: &mut egui::Ui, v: &mut bool, title: &str, help: &str) -> bool {
    let c = ui.checkbox(v, RichText::new(title).color(TEXT)).changed();
    ui.label(muted(format!("      {help}")));
    c
}
