//! Sessions list (month groups, game filter, search, status tags) and the session report.

use super::{heading, split};
use super::live::limiter_card;
use crate::charts::{self, ChartOpts};
use crate::theme::*;
use crate::system::tidy_name;
use crate::{fmt_date, fmt_month, fmt_time, widgets, App, Report};
use eframe::egui::{self, RichText};
use rigpulse_common::db;
use rigpulse_common::report::{self, Severity};

impl App {
    pub(crate) fn sessions_page(&mut self, ui: &mut egui::Ui) {
        if self.report.is_some() {
            return self.report_view(ui);
        }
        heading(ui, "Sessions", "Every game session RigPulse recorded. Open one for the full report.");

        // Filters.
        let mut games: Vec<String> = self.sessions.iter().map(|s| s.game.clone()).collect();
        games.sort();
        games.dedup();
        ui.horizontal(|ui| {
            let label = if self.filter_game.is_empty() { "All games".to_string() } else { self.filter_game.clone() };
            egui::ComboBox::from_id_salt("game-filter").selected_text(label).width(220.0).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.filter_game, String::new(), "All games");
                for g in &games {
                    ui.selectable_value(&mut self.filter_game, g.clone(), g);
                }
            });
            ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Search findings, e.g. stutter").desired_width(260.0));
        });
        ui.add_space(6.0);

        let q = self.search.to_lowercase();
        let list: Vec<(&db::Session, Option<&report::Summary>)> = self
            .sessions
            .iter()
            .filter(|s| self.filter_game.is_empty() || s.game == self.filter_game)
            .map(|s| (s, self.summaries.get(&s.id)))
            .filter(|(s, sm)| {
                q.is_empty()
                    || s.game.to_lowercase().contains(&q)
                    || sm.as_ref().map_or(false, |sm| {
                        sm.limiter.to_lowercase().contains(&q) || sm.findings.iter().any(|f| f.title.to_lowercase().contains(&q))
                    })
            })
            .collect();
        if list.is_empty() {
            card(ui, |ui| {
                ui.label(muted("No sessions match. Play a game and it appears here."));
            });
        }
        let mut open = None;
        let mut month = String::new();
        for (s, sm) in &list {
            let m = fmt_month(s.start_ms);
            if m != month {
                ui.add_space(6.0);
                ui.label(RichText::new(&m).color(MUTED).strong());
                month = m;
            }
            let action = card(ui, |ui| {
                let mut action = None;
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&s.game).size(18.0).strong());
                    if let Some(sm) = sm {
                        let top = sm.findings.first();
                        let (tag, sev) = match top {
                            Some(f) if f.severity >= Severity::Warn => (f.title.clone(), f.severity),
                            _ => (sm.limiter.clone(), top.map_or(Severity::Info, |f| f.severity)),
                        };
                        widgets::pill(ui, &tag.to_uppercase(), severity_color(sev));
                    } else if s.end_ms.is_none() {
                        widgets::pill(ui, "RECORDING", CELADON);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Download").on_hover_text("Save the report as a text file in your Downloads folder").clicked() {
                            action = Some(RowAction::Save);
                        }
                        if ui.button("Copy").on_hover_text("Copy the report as text").clicked() {
                            action = Some(RowAction::Copy);
                        }
                        if ui.button("Open report").clicked() {
                            action = Some(RowAction::Open);
                        }
                        ui.label(muted(fmt_date(s.start_ms)));
                    });
                });
                let dur = s.end_ms.unwrap_or(rigpulse_common::now_ms()) - s.start_ms;
                let via = if s.detected_by.is_empty() { String::new() } else { format!(" · detected via {}", s.detected_by.replace("library:", "")) };
                ui.label(muted(format!("{}{}", fmt_dur(dur as f64 / 1000.0), via)));
                if let Some(sm) = sm {
                    ui.columns(4, |c| {
                        stat(&mut c[0], "Avg FPS", fmt_opt(sm.fps_avg, 0, ""), fps_color(sm.fps_avg));
                        stat(&mut c[1], "1% low", fmt_opt(sm.low1, 0, ""), low_color(sm.low1));
                        stat(&mut c[2], "Avg CPU", fmt_opt(sm.cpu_avg, 0, "%"), load_color(sm.cpu_avg));
                        stat(&mut c[3], "Avg GPU", fmt_opt(sm.gpu_avg, 0, "%"), gpu_color(sm.gpu_avg));
                    });
                }
                action
            });
            if let Some(a) = action {
                open = Some((a, (*s).clone()));
            }
        }
        drop(list);
        match open {
            Some((RowAction::Open, s)) => self.open_report(&s),
            Some((a, s)) => match self.load_report(&s).map(|r| report_text(&r)) {
                None => self.toast("Couldn't read this session"),
                Some(text) if a == RowAction::Copy => match copy_to_clipboard(&text) {
                    Ok(()) => self.toast("Report copied to the clipboard"),
                    Err(e) => self.toast(format!("Couldn't copy the report: {e}")),
                },
                Some(text) => match save_report(&s, &text) {
                    Ok(path) => {
                        let _ = std::process::Command::new("explorer").arg(format!("/select,{}", path.display())).spawn();
                        self.toast(format!("Report saved to {}", path.display()));
                    }
                    Err(e) => self.toast(format!("Couldn't save the report: {e}")),
                },
            },
            None => {}
        }
    }

    fn report_view(&mut self, ui: &mut egui::Ui) {
        let mut back = false;
        let mut delete = None;
        let mut ask_delete = false;
        let mut cancel_delete = false;
        let mut show = self.show_charts;
        {
            let r = self.report.as_ref().unwrap();
            let sm = &r.summary;
            let confirming = self.confirm_delete == Some(r.sid);
            ui.horizontal(|ui| {
                if ui.button("Back").clicked() {
                    back = true;
                }
                ui.label(RichText::new(format!("{} session report", r.session.game)).size(26.0).family(semibold_family()).color(CELADON));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // A session still recording has open files; it can be deleted once it ends.
                    if r.session.end_ms.is_some() {
                        if confirming {
                            if ui.button("Cancel").clicked() {
                                cancel_delete = true;
                            }
                            if ui.button(RichText::new("Yes, delete").color(RED)).clicked() {
                                delete = Some(r.sid);
                            }
                            ui.label(RichText::new("Delete this session permanently?").color(RED));
                        } else if ui.button(RichText::new("Delete").color(RED)).clicked() {
                            ask_delete = true;
                        }
                    }
                    ui.label(muted(fmt_date(r.session.start_ms)));
                });
            });
            ui.label(muted(format!(
                "{} · {} analysed (game in front, rendering) · {}",
                fmt_dur(sm.duration_s),
                fmt_dur(sm.analysed_s),
                pc_line(r)
            )));
            ui.add_space(6.0);
            limiter_card(ui, sm, "Session overview");

            // Compared with the previous session of the same game.
            if let Some((ps, psm)) = &r.previous {
                card(ui, |ui| {
                    ui.label(RichText::new(format!("Compared with your previous {} session ({})", r.session.game, fmt_date(ps.start_ms))).strong());
                    ui.columns(4, |c| {
                        delta(&mut c[0], "Avg FPS", sm.fps_avg, psm.fps_avg, true);
                        delta(&mut c[1], "1% low", sm.low1, psm.low1, true);
                        delta(&mut c[2], "0.1% low", sm.low01, psm.low01, true);
                        delta(&mut c[3], "Stutters", Some(sm.stutter_count as f64), Some(psm.stutter_count as f64), false);
                    });
                });
            }

            let t0 = r.samples.first().map_or(r.session.start_ms, |s| s.t);
            split(
                ui,
                0.64,
                |ui| {
                    card(ui, |ui| {
                        ui.horizontal(|ui| {
                            section_title(ui, "Session performance");
                            ui.add_space(12.0);
                            charts::toggles(ui, &mut show);
                        });
                        ui.label(muted("Lines turn green, orange or red at the same limits as the numbers (CPU clock: orange below 75% of its peak); a chart's second line is fainter · thin red bars = stutters · grey = game not in front · drag to pan, Ctrl+scroll to zoom, double-click to reset"));
                        charts::stack(ui, &format!("r{}", r.sid), &r.samples, t0, &show, &ChartOpts {
                            link: "report", height: 130.0, max_points: 1500, interactive: true, markers: &sm.stutter_times, y_max: None, threshold: None,
                        });
                    });
                },
                |ui| {
                    card(ui, |ui| {
                        section_title(ui, "Statistics");
                        ui.columns(2, |c| {
                            tile(&mut c[0], "Avg FPS", &fmt_opt(sm.fps_avg, 0, ""), Some(&format!("{} stutters", sm.stutter_count)), fps_color(sm.fps_avg));
                            tile(&mut c[1], "1% low", &fmt_opt(sm.low1, 0, ""), Some(if sm.lows_exact { "every frame" } else { "estimated" }), low_color(sm.low1));
                        });
                        ui.columns(2, |c| {
                            tile(&mut c[0], "Avg CPU", &fmt_opt(sm.cpu_avg, 0, "%"), Some(&format!("thread {}", fmt_opt(sm.game_thread_p90, 0, "%"))), load_color(sm.cpu_avg));
                            tile(&mut c[1], "Avg GPU", &fmt_opt(sm.gpu_avg, 0, "%"), Some(&format!("max {}", fmt_opt(sm.gpu_temp_max, 0, " °C"))), gpu_color(sm.gpu_avg));
                        });
                    });
                    card(ui, |ui| {
                        section_title(ui, "Alert history");
                        if sm.events.is_empty() {
                            ui.label(muted("No alerts in this session."));
                        }
                        // Grouped by kind: one card per kind with total time, then its time ranges.
                        let mut kinds: Vec<&str> = sm.events.iter().map(|e| e.title.as_str()).collect();
                        kinds.dedup();
                        kinds.sort();
                        kinds.dedup();
                        for k in kinds {
                            let group: Vec<_> = sm.events.iter().filter(|e| e.title == k).collect();
                            let total: i64 = group.iter().map(|e| e.end_t - e.start_t).sum();
                            let sev = group.iter().map(|e| e.severity).max().unwrap_or(Severity::Info);
                            egui::Frame::new().fill(CARD_HI).stroke(egui::Stroke::new(1.0, BORDER)).corner_radius(10).inner_margin(10).show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    widgets::pill(ui, &k.to_uppercase(), severity_color(sev));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.label(muted(format!("{}× · {} total", group.len(), fmt_dur(total as f64 / 1000.0))));
                                    });
                                });
                                ui.label(&group[0].detail);
                                for e in group.iter().take(6) {
                                    ui.label(muted(format!("{} – {}  ({})", fmt_time(e.start_t), fmt_time(e.end_t), fmt_dur((e.end_t - e.start_t) as f64 / 1000.0))));
                                }
                                if group.len() > 6 {
                                    ui.label(muted(format!("+{} more", group.len() - 6)));
                                }
                            });
                        }
                    });
                },
            );

            card(ui, |ui| {
                section_title(ui, "Full breakdown");
                ui.label(muted("Low and high are the 1st and 99th percentiles of analysed seconds, so a loading screen can't distort them."));
                for (title, items) in breakdown_rows(r) {
                    breakdown(ui, title, CELADON, &items);
                }
            });

            card(ui, |ui| {
                section_title(ui, "Findings");
                for f in &sm.findings {
                    egui::Frame::new().fill(CARD_HI).stroke(egui::Stroke::new(1.0, BORDER)).corner_radius(10).inner_margin(12).show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            widgets::severity_badge(ui, f.severity);
                            ui.label(RichText::new(&f.title).strong());
                        });
                        ui.label(&f.detail);
                        if let Some(fix) = &f.fix {
                            ui.label(RichText::new(format!("Fix: {fix}")).color(CELADON));
                        }
                    });
                }
            });
            if !r.top.is_empty() {
                card(ui, |ui| {
                    section_title(ui, "Background apps during the session");
                    egui::Grid::new("bg").num_columns(3).spacing([40.0, 6.0]).show(ui, |ui| {
                        ui.label(muted("App"));
                        ui.label(muted("Avg CPU"));
                        ui.label(muted("Peak CPU"));
                        ui.end_row();
                        for (n, a, m) in &r.top {
                            ui.label(n);
                            ui.label(format!("{a:.1}%"));
                            ui.label(format!("{m:.1}%"));
                            ui.end_row();
                        }
                    });
                });
            }
        }
        self.show_charts = show;
        if ask_delete {
            self.confirm_delete = self.report.as_ref().map(|r| r.sid);
        }
        if back || cancel_delete {
            self.confirm_delete = None;
        }
        if back {
            self.report = None;
        }
        if let (Some(sid), Some(c)) = (delete, &self.conn) {
            let _ = db::delete_session(c, sid);
            self.report = None;
            self.confirm_delete = None;
            self.last_poll = None;
            self.list_at = None;
            self.toast("Session deleted");
        }
    }
}

fn stat(ui: &mut egui::Ui, label: &str, value: String, c: egui::Color32) {
    ui.label(muted(label));
    ui.label(RichText::new(value).size(20.0).family(semibold_family()).color(c));
}

/// "+12 FPS" style comparison; green when better.
fn delta(ui: &mut egui::Ui, label: &str, now: Option<f64>, before: Option<f64>, higher_is_better: bool) {
    ui.label(muted(label));
    match (now, before) {
        (Some(n), Some(b)) => {
            let d = n - b;
            let good = if higher_is_better { d >= 0.0 } else { d <= 0.0 };
            ui.label(RichText::new(format!("{n:.0}")).size(20.0).strong());
            ui.label(RichText::new(format!("{}{d:.0} vs {b:.0}", if d >= 0.0 { "+" } else { "" })).color(if good { GREEN } else { RED }));
        }
        _ => {
            ui.label(RichText::new("–").size(20.0));
        }
    }
}

fn breakdown(ui: &mut egui::Ui, title: &str, c: egui::Color32, items: &[(&str, String)]) {
    egui::Frame::new().fill(CARD_HI).stroke(egui::Stroke::new(1.0, BORDER)).corner_radius(10).inner_margin(12).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        // Title in the text colour (the deeper measurement colours are too dark for small text); a dot carries the colour.
        ui.horizontal(|ui| {
            let (dot, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
            ui.painter().circle_filled(dot.center(), 4.0, c);
            ui.label(RichText::new(title).strong());
        });
        ui.columns(items.len(), |cols| {
            for (i, (k, v)) in items.iter().enumerate() {
                cols[i].label(muted(*k));
                cols[i].label(RichText::new(v).size(17.0).strong());
            }
        });
    });
}

/// "CPU · GPU" without (R)/(TM) marks, as the System page shows them.
fn pc_line(r: &Report) -> String {
    let pc = &r.session.pc;
    if pc.cpu.is_empty() { String::new() } else { format!("{} · {}", tidy_name(&pc.cpu), tidy_name(&pc.gpu)) }
}

/// The "Full breakdown" rows per component (1st/99th percentiles, so loading screens don't show up as "min 2 FPS").
/// Shared by the report page and the text export.
fn breakdown_rows(r: &Report) -> Vec<(&'static str, Vec<(&'static str, String)>)> {
    let sm = &r.summary;
    let a = report::analysed_samples(&r.samples);
    let (fps_avg, fps_lo, fps_hi) = report::stat(&a, |s| s.fps);
    let (cpu_avg, _, cpu_hi) = report::stat(&a, |s| s.cpu);
    let (thr_avg, _, thr_hi) = report::stat(&a, |s| s.game_thread);
    let (mhz_avg, mhz_lo, _) = report::stat(&a, |s| s.cpu_mhz);
    let (w_avg, _, w_hi) = report::stat(&a, |s| s.cpu_w);
    let (gpu_avg, _, gpu_hi) = report::stat(&a, |s| s.gpu);
    let (gt_avg, _, gt_hi) = report::stat(&a, |s| s.gpu_temp);
    let (gw_avg, _, gw_hi) = report::stat(&a, |s| s.gpu_w);
    let (ram_avg, _, ram_hi) = report::stat(&a, |s| s.ram);
    let (gb_avg, _, gb_hi) = report::stat(&a, |s| s.ram_used_gb);
    let ghz = |v: Option<f64>| fmt_opt(v.map(|m| m / 1000.0), 2, " GHz");
    vec![
        ("FPS", vec![
            ("Average", fmt_opt(fps_avg, 0, "")),
            ("Low (1st pct)", fmt_opt(fps_lo, 0, "")),
            ("High (99th pct)", fmt_opt(fps_hi, 0, "")),
            ("1% / 0.1% lows", format!("{} / {}", fmt_opt(sm.low1, 0, ""), fmt_opt(sm.low01, 0, ""))),
        ]),
        ("CPU", vec![
            ("Avg / high load", format!("{} / {}", fmt_opt(cpu_avg, 0, "%"), fmt_opt(cpu_hi, 0, "%"))),
            ("Game thread avg / high", format!("{} / {}", fmt_opt(thr_avg, 0, "%"), fmt_opt(thr_hi, 0, "%"))),
            ("Clock avg / low", format!("{} / {}", ghz(mhz_avg), ghz(mhz_lo))),
            ("Power avg / high", format!("{} / {}", fmt_opt(w_avg, 0, " W"), fmt_opt(w_hi, 0, " W"))),
        ]),
        ("GPU", vec![
            ("Avg / high load", format!("{} / {}", fmt_opt(gpu_avg, 0, "%"), fmt_opt(gpu_hi, 0, "%"))),
            ("Temp avg / high", format!("{} / {}", fmt_opt(gt_avg, 0, " °C"), fmt_opt(gt_hi, 0, " °C"))),
            ("Power avg / high", format!("{} / {}", fmt_opt(gw_avg, 0, " W"), fmt_opt(gw_hi, 0, " W"))),
            ("VRAM peak", fmt_opt(sm.gpu_vram_peak, 1, " GB")),
        ]),
        ("Memory and network", vec![
            ("RAM avg / high", format!("{} / {}", fmt_opt(ram_avg, 0, "%"), fmt_opt(ram_hi, 0, "%"))),
            ("RAM GB avg / high", format!("{} / {}", fmt_opt(gb_avg, 1, ""), fmt_opt(gb_hi, 1, " GB"))),
            ("Router ping typ. / 99th", format!("{} / {}", fmt_opt(sm.ping_gw_p50, 0, ""), fmt_opt(sm.ping_gw_p99, 0, " ms"))),
            ("Internet typ. / 99th", format!("{} / {}", fmt_opt(sm.ping_net_p50, 0, ""), fmt_opt(sm.ping_net_p99, 0, " ms"))),
        ]),
    ]
}

#[derive(Clone, Copy, PartialEq)]
enum RowAction {
    Open,
    Copy,
    Save,
}

/// The session report as plain text, for the clipboard or a file.
fn report_text(r: &Report) -> String {
    use std::fmt::Write;
    let sm = &r.summary;
    let mut t = String::new();
    let _ = writeln!(t, "RigPulse session report: {}", r.session.game);
    let _ = writeln!(t, "{} · {} long · {} analysed (game in front, rendering)", fmt_date(r.session.start_ms), fmt_dur(sm.duration_s), fmt_dur(sm.analysed_s));
    if !r.session.pc.cpu.is_empty() {
        let _ = writeln!(t, "PC: {}", pc_line(r));
    }
    let _ = writeln!(t, "Main limit: {}", sm.limiter);

    let _ = writeln!(t, "\nStatistics");
    let _ = writeln!(t, "  Avg FPS: {} ({} stutters)", fmt_opt(sm.fps_avg, 0, ""), sm.stutter_count);
    let _ = writeln!(t, "  1% / 0.1% lows: {} / {} ({})", fmt_opt(sm.low1, 0, ""), fmt_opt(sm.low01, 0, ""), if sm.lows_exact { "every frame" } else { "estimated" });
    let _ = writeln!(t, "  Avg CPU: {} (game thread {})", fmt_opt(sm.cpu_avg, 0, "%"), fmt_opt(sm.game_thread_p90, 0, "%"));
    let _ = writeln!(t, "  Avg GPU: {} (max {})", fmt_opt(sm.gpu_avg, 0, "%"), fmt_opt(sm.gpu_temp_max, 0, " °C"));
    let _ = writeln!(t, "  VRAM peak: {}", fmt_opt(sm.gpu_vram_peak, 1, " GB"));
    let _ = writeln!(t, "  RAM high: {}", fmt_opt(sm.ram_max, 0, "%"));
    let _ = writeln!(t, "  Router ping typ. / 99th: {} / {}", fmt_opt(sm.ping_gw_p50, 0, ""), fmt_opt(sm.ping_gw_p99, 0, " ms"));
    let _ = writeln!(t, "  Internet ping typ. / 99th: {} / {}", fmt_opt(sm.ping_net_p50, 0, ""), fmt_opt(sm.ping_net_p99, 0, " ms"));

    let _ = writeln!(t, "\nFull breakdown (low and high are the 1st and 99th percentiles of analysed seconds)");
    for (title, items) in breakdown_rows(r) {
        let _ = writeln!(t, "  {title}");
        for (k, v) in items {
            let _ = writeln!(t, "    {k}: {v}");
        }
    }

    if let Some((ps, psm)) = &r.previous {
        let _ = writeln!(t, "\nCompared with the previous session ({})", fmt_date(ps.start_ms));
        let _ = writeln!(t, "  Avg FPS: {} vs {}", fmt_opt(sm.fps_avg, 0, ""), fmt_opt(psm.fps_avg, 0, ""));
        let _ = writeln!(t, "  1% low: {} vs {}", fmt_opt(sm.low1, 0, ""), fmt_opt(psm.low1, 0, ""));
        let _ = writeln!(t, "  Stutters: {} vs {}", sm.stutter_count, psm.stutter_count);
    }

    let _ = writeln!(t, "\nFindings");
    for f in &sm.findings {
        let _ = writeln!(t, "  [{}] {}", severity_label(f.severity), f.title);
        let _ = writeln!(t, "    {}", f.detail);
        if let Some(fix) = &f.fix {
            let _ = writeln!(t, "    Fix: {fix}");
        }
    }

    let _ = writeln!(t, "\nAlert history");
    if sm.events.is_empty() {
        let _ = writeln!(t, "  No alerts in this session.");
    }
    for e in &sm.events {
        let _ = writeln!(t, "  {} – {}  [{}] {}: {}", fmt_time(e.start_t), fmt_time(e.end_t), severity_label(e.severity), e.title, e.detail);
    }

    if !r.top.is_empty() {
        let _ = writeln!(t, "\nBackground apps during the session (avg / peak CPU)");
        for (n, a, m) in &r.top {
            let _ = writeln!(t, "  {n}: {a:.1}% / {m:.1}%");
        }
    }
    t
}

/// Writes the report to the Downloads folder; returns the file path.
fn save_report(s: &db::Session, text: &str) -> std::io::Result<std::path::PathBuf> {
    let game: String = s.game.chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '_' }).collect();
    let when = fmt_date(s.start_ms).replace('/', "-").replace(':', "");
    let path = downloads_dir().join(format!("RigPulse {} {when}.txt", game.trim()));
    std::fs::write(&path, text)?;
    Ok(path)
}

/// The user's Downloads folder (follows a moved Downloads folder), or the profile's Downloads as a fallback.
fn downloads_dir() -> std::path::PathBuf {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KNOWN_FOLDER_FLAG};
    unsafe {
        if let Ok(p) = SHGetKnownFolderPath(&FOLDERID_Downloads, KNOWN_FOLDER_FLAG(0), None) {
            let dir = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const _));
            if let Some(d) = dir {
                return d.into();
            }
        }
    }
    std::path::PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default()).join("Downloads")
}

/// Puts text on the Windows clipboard as Unicode text.
fn copy_to_clipboard(text: &str) -> windows::core::Result<()> {
    use windows::Win32::Foundation::{GlobalFree, HANDLE};
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    const CF_UNICODETEXT: u32 = 13;
    let wide: Vec<u16> = text.replace("\r\n", "\n").replace('\n', "\r\n").encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        OpenClipboard(None)?;
        let result = (|| {
            EmptyClipboard()?;
            let mem = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2)?;
            let dst = GlobalLock(mem) as *mut u16;
            if dst.is_null() {
                let _ = GlobalFree(Some(mem));
                return Err(windows::core::Error::from_thread());
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
            let _ = GlobalUnlock(mem);
            // On success the clipboard owns the memory; free it only if handing it over failed.
            if let Err(e) = SetClipboardData(CF_UNICODETEXT, Some(HANDLE(mem.0))) {
                let _ = GlobalFree(Some(mem));
                return Err(e);
            }
            Ok(())
        })();
        let _ = CloseClipboard();
        result
    }
}
