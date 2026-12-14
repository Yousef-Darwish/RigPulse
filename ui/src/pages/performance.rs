//! Performance: live CPU / GPU / RAM cards (load, temperature, clocks, memory), every core on demand, and which
//! programs use the most CPU or memory, split into Apps and Background.

use super::heading;
use crate::monitor::{Group, Snapshot};
use crate::system::SystemInfo;
use crate::theme::*;
use crate::widgets::{kv, ring};
use crate::App;
use eframe::egui::{self, vec2, Align2, FontId, RichText, Sense, Stroke};

fn fmt_temp(t: Option<f64>) -> String {
    t.map_or("–".into(), |t| format!("{t:.0} °C"))
}

fn fmt_mem(gb: f64) -> String {
    if gb >= 1.0 {
        format!("{gb:.1} GB")
    } else {
        format!("{:.0} MB", gb * 1024.0)
    }
}

fn fmt_cpu(p: f64) -> String {
    if p < 0.05 {
        "0%".into()
    } else if p < 10.0 {
        format!("{p:.1}%")
    } else {
        format!("{p:.0}%")
    }
}

/// Intel and AMD CPUs start slowing down at about 100 °C.
const CPU_TEMP_LIMIT: f64 = 100.0;

impl App {
    pub(crate) fn performance_page(&mut self, ui: &mut egui::Ui) {
        heading(ui, "Performance", "Live, updated every second while this page is open.");
        let Some(s) = self.perf.clone() else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(muted("Reading sensors…"));
            });
            return;
        };
        let sys = self.system.clone().unwrap_or_default();

        // ---- Component cards: three side by side, stacked when the window is narrow ----
        let show_cores = self.show_cores;
        let mut cpu_clicked = false;
        if ui.available_width() >= 640.0 {
            ui.columns(3, |c| {
                cpu_clicked = cpu_card(&mut c[0], &s, &sys, show_cores).clicked();
                gpu_card(&mut c[1], &s, &sys);
                ram_card(&mut c[2], &s, &sys);
            });
        } else {
            cpu_clicked = cpu_card(ui, &s, &sys, show_cores).clicked();
            gpu_card(ui, &s, &sys);
            ram_card(ui, &s, &sys);
        }
        if cpu_clicked {
            self.show_cores = !self.show_cores;
        }

        if self.show_cores {
            ui.add_space(4.0);
            cores_card(ui, &s);
        }

        ui.add_space(4.0);
        self.processes_card(ui, &s);
    }

    fn processes_card(&mut self, ui: &mut egui::Ui, s: &Snapshot) {
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Processes").size(18.0).family(semibold_family()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.selectable_value(&mut self.proc_by_mem, true, "Memory");
                    ui.selectable_value(&mut self.proc_by_mem, false, "CPU");
                    ui.label(muted("Sort by"));
                });
            });
            ui.label(muted("Apps have a window open; everything else runs in the background. Programs with several processes are added together."));
            ui.add_space(4.0);
            let by_mem = self.proc_by_mem;
            let sorted = |v: &[Group]| {
                let mut v = v.to_vec();
                if by_mem {
                    v.sort_by(|a, b| b.mem_gb.total_cmp(&a.mem_gb));
                }
                v
            };
            let apps = sorted(&s.apps);
            let bg = sorted(&s.background);
            let two = ui.available_width() >= 760.0;
            let mut show_all = self.proc_show_all;
            let mut section = |ui: &mut egui::Ui, title: &str, list: &[Group]| {
                let total_cpu: f64 = list.iter().map(|g| g.cpu).sum();
                let total_mem: f64 = list.iter().map(|g| g.mem_gb).sum();
                let count: usize = list.iter().map(|g| g.count).sum();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(title).size(16.0).family(semibold_family()));
                    ui.label(muted(count.to_string()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let v = if by_mem { fmt_mem(total_mem) } else { fmt_cpu(total_cpu) };
                        ui.label(RichText::new(v).size(15.0).family(semibold_family()));
                    });
                });
                let n = if show_all { list.len() } else { list.len().min(10) };
                for g in &list[..n] {
                    self.proc_row(ui, g, by_mem);
                }
                if list.len() > 10 {
                    let label = if show_all { "Show fewer".to_string() } else { format!("Show all {}", list.len()) };
                    if ui.add(egui::Label::new(RichText::new(label).color(CELADON).size(13.0)).sense(Sense::click())).clicked() {
                        show_all = !show_all;
                    }
                }
            };
            if two {
                ui.columns(2, |c| {
                    section(&mut c[0], "Apps", &apps);
                    section(&mut c[1], "Background", &bg);
                });
            } else {
                section(ui, "Apps", &apps);
                ui.add_space(8.0);
                section(ui, "Background", &bg);
            }
            self.proc_show_all = show_all;
        });
    }

    /// Icon, name and process count on the left; the value on the right. The name is cut with "…" before it can
    /// reach the value.
    fn proc_row(&self, ui: &mut egui::Ui, g: &Group, by_mem: bool) {
        let w = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(rect, 6.0, HOVER);
        }
        let icon = egui::Rect::from_min_size(rect.left_center() - vec2(-4.0, 10.0), vec2(20.0, 20.0));
        match self.proc_icons.get(&g.path) {
            Some(t) => {
                p.image(t.id(), icon, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
            }
            None => {
                p.rect_filled(icon, 5.0, SLATE.gamma_multiply(0.25));
                let ch = g.name.chars().next().unwrap_or('?').to_ascii_uppercase().to_string();
                p.text(icon.center(), Align2::CENTER_CENTER, ch, FontId::proportional(12.0), MUTED);
            }
        }
        let value = if by_mem { fmt_mem(g.mem_gb) } else { fmt_cpu(g.cpu) };
        let value_w = 64.0;
        p.text(rect.right_center() - vec2(6.0, 0.0), Align2::RIGHT_CENTER, &value, FontId::proportional(14.0), TEXT);
        // Name and count, clipped to the space left of the value.
        let name_x = icon.right() + 10.0;
        let room = (rect.right() - value_w - name_x).max(10.0);
        let count = if g.count > 1 { format!("  {}", g.count) } else { String::new() };
        let mut job = egui::text::LayoutJob::default();
        job.append(&g.name, 0.0, egui::TextFormat { font_id: FontId::proportional(14.0), color: TEXT, ..Default::default() });
        job.append(&count, 0.0, egui::TextFormat { font_id: FontId::proportional(13.0), color: MUTED, ..Default::default() });
        job.wrap = egui::text::TextWrapping::truncate_at_width(room);
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        let y = rect.center().y - galley.size().y / 2.0;
        p.galley(egui::pos2(name_x, y), galley, TEXT);
        resp.on_hover_text(format!("{} · {} process{} · CPU {} · memory {}", g.name, g.count, if g.count == 1 { "" } else { "es" }, fmt_cpu(g.cpu), fmt_mem(g.mem_gb)));
    }

    /// Takes the latest reading from the sampler thread and turns new exe icons into textures.
    pub(crate) fn poll_perf(&mut self, ctx: &egui::Context) {
        let open = self.tab == crate::Tab::Performance;
        self.perf_active.store(open, std::sync::atomic::Ordering::Relaxed);
        if open && self.perf_rx.is_none() {
            self.perf_rx = Some(crate::monitor::start(self.perf_active.clone()));
        }
        let Some(rx) = &self.perf_rx else { return };
        let mut latest = None;
        while let Ok(s) = rx.try_recv() {
            for (path, w, px) in &s.icons {
                let img = egui::ColorImage::from_rgba_unmultiplied([*w, px.len() / 4 / w], px);
                let t = ctx.load_texture(format!("icon:{path}"), img, egui::TextureOptions::LINEAR);
                self.proc_icons.insert(path.clone(), t);
            }
            latest = Some(s);
        }
        if let Some(mut s) = latest {
            s.icons.clear();
            self.perf = Some(s);
        }
    }
}

fn cpu_card(ui: &mut egui::Ui, s: &Snapshot, sys: &SystemInfo, show_cores: bool) -> egui::Response {
    let name = crate::system::tidy_name(&sys.cpu);
    let temp = s.cpu_temp.map(|t| temp_color(Some(t), CPU_TEMP_LIMIT));
    component(ui, "CPU", &name, s.cpu, load_color(s.cpu), temp, |ui| {
        kv(ui, "Temp", fmt_temp(s.cpu_temp));
        kv(ui, "Clock speed", s.cpu_ghz.map_or("–".into(), |g| format!("{g:.2} GHz")));
        if sys.cpu_base_mhz > 0 {
            kv(ui, "Base clock", format!("{:.2} GHz", sys.cpu_base_mhz as f64 / 1000.0));
        }
        ui.add_space(2.0);
        ui.label(RichText::new(if show_cores { "Hide cores ▴" } else { "Show every core ▾" }).color(CELADON).size(13.0));
    })
    .on_hover_text("Click to see every core")
}

fn gpu_card(ui: &mut egui::Ui, s: &Snapshot, sys: &SystemInfo) {
    let name = sys.gpus.first().map(|g| g.name.clone()).unwrap_or_else(|| "Graphics".into());
    if let Some(limit) = s.gpu_slowdown {
        set_gpu_temp_limit(limit); // so the charts rate GPU °C against the same point
    }
    let temp = s.gpu_temp.map(|t| temp_color(Some(t), s.gpu_slowdown.unwrap_or(90.0)));
    component(ui, "GPU", &name, s.gpu, gpu_color(s.gpu), temp, |ui| {
        kv(ui, "Temp", fmt_temp(s.gpu_temp));
        if let Some(g) = s.gpu_ghz {
            kv(ui, "Clock speed", format!("{g:.2} GHz"));
        }
        if let Some(m) = s.gpu_mem_load {
            kv(ui, "Memory load", format!("{m:.0}%"));
        }
        let total = s.vram_total_gb.or_else(|| sys.gpus.first().map(|g| g.vram_gb).filter(|v| *v >= 0.5));
        match (s.vram_used_gb, total) {
            (Some(u), Some(t)) => kv(ui, "VRAM", format!("{u:.1} / {t:.1} GB")),
            (Some(u), None) => kv(ui, "VRAM used", format!("{u:.1} GB")),
            _ => {}
        }
    });
}

fn ram_card(ui: &mut egui::Ui, s: &Snapshot, sys: &SystemInfo) {
    let pct = (s.ram_total_gb > 0.0).then(|| 100.0 * s.ram_used_gb / s.ram_total_gb);
    let installed: f64 = sys.ram_sticks.iter().map(|m| m.size_gb).sum();
    let sub = if installed > 0.0 { format!("{installed:.0} GB installed") } else { format!("{:.0} GB", s.ram_total_gb) };
    component(ui, "RAM", &sub, pct, ram_color(pct), None, |ui| {
        kv(ui, "In use", format!("{:.1} / {:.1} GB", s.ram_used_gb, s.ram_total_gb));
        if let Some(c) = s.ram_cached_gb {
            kv(ui, "Cached", format!("{c:.1} GB"));
        }
        if let Some(speed) = sys.ram_sticks.iter().map(|m| m.speed_mts).filter(|v| *v > 0).min() {
            kv(ui, "Speed", format!("{speed} MT/s"));
        }
    });
}

/// A Hone-style component card: title, the part's name, a ring gauge, then detail rows. Returns the card's
/// response so the CPU card can be clicked. `temp` adds a small coloured dot when a temperature is known.
fn component(
    ui: &mut egui::Ui,
    title: &str,
    sub: &str,
    v: Option<f64>,
    c: egui::Color32,
    temp: Option<egui::Color32>,
    rows: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let inner = egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(12)
        .inner_margin(16)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(18.0).family(semibold_family()));
                if let Some(tc) = temp {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 4.0, tc);
                    });
                }
            });
            ui.add(egui::Label::new(muted(sub)).truncate());
            ui.vertical_centered(|ui| ring(ui, 120.0, v, 100.0, &fmt_opt(v, 0, "%"), c));
            rows(ui);
        });
    inner.response.interact(Sense::click())
}

fn cores_card(ui: &mut egui::Ui, s: &Snapshot) {
    card(ui, |ui| {
        let n = s.cores.len().max(1) as f64;
        let avg = s.cores.iter().map(|c| c.load).sum::<f64>() / n;
        let busiest = s.cores.iter().max_by(|a, b| a.load.total_cmp(&b.load));
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Cores ({})", s.cores.len())).size(18.0).family(semibold_family()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(b) = busiest {
                    ui.label(muted(format!("average {avg:.0}%  ·  busiest {} at {:.0}%", b.label, b.load)));
                }
            });
        });
        // What the spread says.
        use rigpulse_common::report::Severity::*;
        let max = busiest.map_or(0.0, |b| b.load);
        let (sev, text) = if max >= 90.0 && avg < 50.0 {
            (Warn, "One core is maxed out while the others have room. Whatever runs on it is limited by single-core speed: in a game this is a CPU bottleneck.")
        } else if avg >= 85.0 {
            (Warn, "Every core is busy: the CPU as a whole is the limit right now.")
        } else {
            (Good, "Load is spread out; no single core is maxed.")
        };
        ui.horizontal(|ui| {
            crate::widgets::severity_badge(ui, sev);
            ui.label(RichText::new(text).size(13.0));
        });
        if s.cores.iter().any(|c| !c.kind.is_empty()) {
            ui.label(muted("P = performance core (fast, used first by games) · E = efficient core (background work)."));
        }
        ui.add_space(4.0);
        let tile_w = 112.0;
        let per_row = ((ui.available_width() + 8.0) / (tile_w + 8.0)).floor().max(1.0) as usize;
        let tile_w = (ui.available_width() - 8.0 * (per_row as f32 - 1.0)) / per_row as f32;
        for row in s.cores.chunks(per_row) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for c in row {
                    core_tile(ui, c, tile_w);
                }
            });
        }
    });
}

fn core_tile(ui: &mut egui::Ui, c: &crate::monitor::Core, w: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(w, 62.0), Sense::hover());
    let p = ui.painter();
    p.rect_stroke(rect, 8.0, Stroke::new(1.0, BORDER), egui::StrokeKind::Inside);
    let pad = 10.0;
    p.text(rect.left_top() + vec2(pad, 8.0), Align2::LEFT_TOP, &c.label, FontId::proportional(12.0), MUTED);
    if !c.kind.is_empty() {
        p.text(rect.right_top() + vec2(-pad, 8.0), Align2::RIGHT_TOP, c.kind, FontId::proportional(12.0), if c.kind == "P" { CELADON } else { SLATE });
    }
    let col = load_color(Some(c.load));
    p.text(rect.left_top() + vec2(pad, 24.0), Align2::LEFT_TOP, format!("{:.0}%", c.load), FontId::new(16.0, semibold_family()), col);
    if c.ghz > 0.0 {
        p.text(rect.right_top() + vec2(-pad, 27.0), Align2::RIGHT_TOP, format!("{:.1} GHz", c.ghz), FontId::proportional(12.0), MUTED);
    }
    let bar = egui::Rect::from_min_size(rect.left_bottom() + vec2(pad, -12.0), vec2(w - 2.0 * pad, 4.0));
    p.rect_filled(bar, 2.0, BORDER);
    p.rect_filled(egui::Rect::from_min_size(bar.min, vec2(bar.width() * (c.load / 100.0).clamp(0.0, 1.0) as f32, 4.0)), 2.0, col);
}
