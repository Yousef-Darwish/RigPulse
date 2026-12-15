//! Home: recommended actions (from real findings, with one-click fixes), last session, live hardware bars.

use super::{heading, split};
use crate::theme::*;
use crate::{widgets, App, Tab};
use eframe::egui::{self, RichText};
use rigpulse_common::config::never_suggest_closing;
use rigpulse_common::{db, report::Severity};

enum Action {
    Install,
    AllowFps,
    OpenReport(Box<db::Session>),
    CloseApp(String),
}

struct Rec {
    severity: Severity,
    title: String,
    detail: String,
    button: &'static str,
    action: Action,
}

impl App {
    fn recommendations(&mut self) -> Vec<Rec> {
        let mut v = Vec::new();
        if !self.agent_running() {
            v.push(Rec {
                severity: Severity::Bad,
                title: "Start the background collector".into(),
                detail: "Nothing is recorded until it runs. It starts with Windows and uses about 7 MB while idle.".into(),
                button: "Install & start",
                action: Action::Install,
            });
        }
        if self.fps_missing() && !self.perm_done {
            v.push(Rec {
                severity: Severity::Warn,
                title: "Allow FPS capture".into(),
                detail: "One admin prompt and a sign-out let RigPulse read frame times. Everything else records already.".into(),
                button: "Allow",
                action: Action::AllowFps,
            });
        }
        let last = self.sessions.iter().find(|s| s.end_ms.is_some()).cloned();
        if let Some(s) = last {
            if let Some(sm) = self.summaries.get(&s.id) {
                for f in sm.findings.iter().filter(|f| f.severity >= Severity::Warn).take(3) {
                    v.push(Rec {
                        severity: f.severity,
                        title: f.title.clone(),
                        detail: f.fix.clone().unwrap_or_else(|| f.detail.clone()),
                        button: "View report",
                        action: Action::OpenReport(Box::new(s.clone())),
                    });
                }
            }
            // Busy background apps not already closed during games: one click adds them.
            if self.home_bg.as_ref().is_none_or(|(id, _)| *id != s.id) {
                let top = self.store.as_ref().and_then(|c| db::top_procs(c, s.id, 6).ok()).unwrap_or_default();
                self.home_bg = Some((s.id, top));
            }
            // Never Windows, launchers, anti-cheat or browsers: closing those breaks the game or loses work.
            if let Some((_, top)) = &self.home_bg {
                for (name, avg, _) in top.iter().filter(|(n, a, _)| *a >= 2.0 && !never_suggest_closing(n)).take(2) {
                    let exe = format!("{name}.exe");
                    if !self.cfg.close_during_game.iter().any(|c| c.eq_ignore_ascii_case(&exe)) {
                        v.push(Rec {
                            severity: Severity::Info,
                            title: format!("Close {name} during games"),
                            detail: format!("It used {avg:.1}% CPU in the background last session. RigPulse can close it when a game starts and reopen it after."),
                            button: "Add",
                            action: Action::CloseApp(exe),
                        });
                    }
                }
            }
        }
        v
    }

    pub(crate) fn home(&mut self, ui: &mut egui::Ui) {
        heading(ui, "Home", "");
        let recs = self.recommendations();
        let mut chosen: Option<Action> = None;
        let last = self.sessions.iter().find(|s| s.end_ms.is_some()).cloned();
        let last_sm = last.as_ref().and_then(|s| self.summaries.get(&s.id)).cloned();
        // Home's bars come from the live sampler (monitor), which reads only CPU, GPU and RAM while Home is open.
        let now = self.perf.as_ref().map(|s| (s.cpu, s.gpu, s.ram_pct, s.ram_used_gb, s.ram_total_gb)).unwrap_or_default();
        let (cpu_now, gpu_now, ram_now, ram_used, ram_total) = now;
        let recording = self.live_sid.is_some();
        let games = self.lib.games.iter().filter(|g| g.enabled).count();
        let mut go: Option<Tab> = None;
        let mut open_last = false;

        split(
            ui,
            0.62,
            |ui| {
                card(ui, |ui| {
                    ui.label(RichText::new("Recommended actions").size(17.0).strong());
                    ui.add_space(4.0);
                    if recs.is_empty() {
                        ui.label(RichText::new("All good").strong().color(GREEN));
                        ui.label(muted("Nothing needs attention. Play a game and RigPulse records it automatically."));
                    }
                    for r in recs {
                        egui::Frame::new().fill(CARD_HI).stroke(egui::Stroke::new(1.0, BORDER)).corner_radius(10).inner_margin(12).show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("•").size(20.0).color(severity_color(r.severity)));
                                ui.vertical(|ui| {
                                    ui.set_max_width(ui.available_width() - 130.0);
                                    ui.label(RichText::new(&r.title).strong());
                                    ui.label(muted(&r.detail));
                                });
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    // Setting up the collector is the one main action, so it gets the gold button.
                                    let primary = matches!(r.action, Action::Install);
                                    let clicked = if primary { widgets::gold_button(ui, r.button) } else { ui.add(egui::Button::new(r.button).min_size(egui::vec2(96.0, 30.0))) }.clicked();
                                    if clicked {
                                        chosen = Some(r.action);
                                    }
                                });
                            });
                        });
                    }
                });
            },
            |ui| {
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Last session").size(17.0).strong());
                        if last.is_some() {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                open_last = ui.button("View report").clicked();
                            });
                        }
                    });
                    match &last {
                        Some(s) => {
                            let sm = last_sm;
                            ui.label(RichText::new(&s.game).size(22.0).strong());
                            let d = s.end_ms.unwrap_or(s.start_ms) - s.start_ms;
                            ui.label(muted(format!("{} · {}", crate::fmt_date(s.start_ms), fmt_dur(d as f64 / 1000.0))));
                            ui.add_space(4.0);
                            ui.columns(3, |c| {
                                let sm = sm.clone().unwrap_or_default();
                                widgets::stat(&mut c[0], "Avg FPS", fmt_opt(sm.fps_avg, 0, ""), fps_color(sm.fps_avg), 22.0);
                                widgets::stat(&mut c[1], "1% low", fmt_opt(sm.low1, 0, ""), low_color(sm.low1), 22.0);
                                widgets::stat(&mut c[2], "Avg GPU", fmt_opt(sm.gpu_avg, 0, "%"), gpu_color(sm.gpu_avg), 22.0);
                            });
                            if let Some(sm) = sm {
                                // The limiter is a verdict, not a problem: neutral tag. Problems are listed on the left.
                                widgets::pill(ui, &sm.limiter.to_uppercase(), SLATE);
                            }
                        }
                        None => {
                            ui.label(muted("No sessions yet."));
                        }
                    }
                });
                card(ui, |ui| {
                    ui.label(RichText::new(if recording { "Right now (recording)" } else { "Right now" }).size(17.0).strong());
                    ui.add_space(4.0);
                    widgets::usage_bar(ui, "CPU", cpu_now, load_color(cpu_now));
                    widgets::usage_bar(ui, "RAM", ram_now, ram_color(ram_now));
                    widgets::usage_bar(ui, "GPU", gpu_now, gpu_color(gpu_now));
                    if ram_total > 0.0 {
                        ui.label(muted(format!("{ram_used:.1} of {ram_total:.0} GB memory in use")));
                    }
                });
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Library").size(17.0).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Open").clicked() {
                                go = Some(Tab::Library);
                            }
                        });
                    });
                    ui.label(muted(format!("{games} games recorded automatically")));
                });
            },
        );

        if open_last {
            if let Some(s) = last {
                self.open_report(&s);
            }
        }
        if let Some(t) = go {
            self.tab = t;
        }
        match chosen {
            Some(Action::Install) => self.run_agent("--install"),
            Some(Action::AllowFps) => self.request_fps_permission(),
            Some(Action::OpenReport(s)) => self.open_report(&s),
            Some(Action::CloseApp(exe)) => {
                self.cfg.close_during_game.push(exe.clone());
                self.cfg.save();
                self.toast(format!("{exe} will be closed during games (change it in Settings)"));
            }
            None => {}
        }
    }
}

