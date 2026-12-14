//! System: this PC's exact hardware, how RigPulse rates numbers on it, and setup tips found from it.

use super::{heading, split};
use crate::system::SystemInfo;
use crate::theme::*;
use crate::widgets::kv;
use crate::App;
use eframe::egui::{self, RichText};

impl App {
    pub(crate) fn system_page(&mut self, ui: &mut egui::Ui) {
        heading(ui, "System", "Read from Windows on this PC. Nothing is sent anywhere.");
        ui.horizontal(|ui| {
            if ui.add_enabled(self.system_rx.is_none(), egui::Button::new("Detect again")).clicked() {
                self.detect_system();
            }
            if self.system_rx.is_some() {
                ui.spinner();
                ui.label(muted("Reading hardware…"));
            }
        });
        ui.add_space(6.0);
        let Some(s) = self.system.clone() else { return };

        split(
            ui,
            0.55,
            |ui| {
                section_title(ui, "PC");
                card(ui, |ui| {
                    if !s.pc_model.is_empty() {
                        kv(ui, "Model", s.pc_model.clone());
                    }
                    kv(ui, "Windows", s.os.clone());
                });
                section_title(ui, "Processor");
                card(ui, |ui| {
                    ui.label(RichText::new(crate::system::tidy_name(&s.cpu)).size(16.0).strong());
                    let cores = if s.p_cores > 0 {
                        format!("{} ({} performance + {} efficient)", s.cores, s.p_cores, s.e_cores)
                    } else {
                        s.cores.to_string()
                    };
                    kv(ui, "Cores", cores);
                    kv(ui, "Threads", s.threads.to_string());
                    if s.cpu_base_mhz > 0 {
                        kv(ui, "Base clock", format!("{:.2} GHz", s.cpu_base_mhz as f64 / 1000.0));
                    }
                });
                section_title(ui, "Memory");
                card(ui, |ui| {
                    // Installed = the sticks' total; Windows reports a bit less because some is reserved for hardware.
                    let installed: f64 = s.ram_sticks.iter().map(|m| m.size_gb).sum();
                    let label = if installed > 0.0 { format!("{installed:.0} GB installed  ({:.1} GB usable)", s.ram_gb) } else { format!("{:.0} GB", s.ram_gb.round()) };
                    ui.label(RichText::new(label).size(16.0).strong());
                    if s.ram_slots > 0 {
                        kv(ui, "Slots used", format!("{} of {}", s.ram_sticks.len(), s.ram_slots));
                    }
                    if let Some(speed) = s.ram_sticks.iter().map(|m| m.speed_mts).filter(|v| *v > 0).min() {
                        kv(ui, "Speed", format!("{speed} MT/s"));
                    }
                    for m in &s.ram_sticks {
                        let what = [m.maker.as_str(), m.part.as_str()].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(" ");
                        kv(ui, if m.slot.is_empty() { "Stick" } else { &m.slot }, format!("{:.0} GB  {}", m.size_gb, what));
                    }
                });
                section_title(ui, "Graphics");
                card(ui, |ui| {
                    for (i, g) in s.gpus.iter().enumerate() {
                        if i > 0 {
                            ui.add_space(6.0);
                        }
                        ui.label(RichText::new(&g.name).size(16.0).strong());
                        // Integrated GPUs report the system RAM they may borrow, not memory of their own.
                        if g.vram_gb >= s.ram_gb * 0.4 {
                            kv(ui, "Video memory", "shared with system RAM".into());
                        } else if g.vram_gb >= 0.5 {
                            kv(ui, "Video memory", format!("{:.0} GB", g.vram_gb.round()));
                        }
                        if !g.driver.is_empty() {
                            kv(ui, "Driver", g.driver.clone());
                        }
                    }
                    if s.gpus.is_empty() {
                        ui.label(muted("No graphics card found."));
                    }
                });
                section_title(ui, "Storage");
                card(ui, |ui| {
                    for d in &s.drives {
                        let used = 100.0 * (1.0 - d.free_gb / d.total_gb.max(0.001));
                        crate::widgets::usage_bar(ui, &d.letter, Some(used), load_color(Some(used)));
                        ui.label(muted(format!("      {:.0} GB free of {:.0} GB", d.free_gb, d.total_gb)));
                    }
                });
            },
            |ui| {
                section_title(ui, "How RigPulse rates this PC");
                card(ui, |ui| {
                    let l = limits();
                    ui.label(muted("Colours on every page are worked out from this hardware, not fixed numbers."));
                    ui.add_space(4.0);
                    kv(ui, "Screen", format!("{:.0} Hz", l.hz));
                    kv(ui, "Average FPS", format!("green {:.0}+  ·  red under {:.0}", l.fps_good(), l.fps_bad()));
                    kv(ui, "1% low FPS", format!("green {:.0}+  ·  red under {:.0}", l.low_good(), l.low_bad()));
                    if l.ram_gb > 0.0 {
                        kv(
                            ui,
                            "RAM",
                            format!("orange from {:.0}%  ·  red from {:.0}%", l.ram_warn_pct(), l.ram_bad_pct()),
                        );
                    }
                    kv(ui, "CPU", "orange from 60%  ·  red from 90%".into());
                    kv(ui, "GPU", "no warning colour (busy is normal)".into());
                    ui.add_space(4.0);
                    ui.label(muted(
                        "FPS: green from 90% of your screen's refresh rate, red under 40% of it (and always under 30). \
                         RAM: orange when under 20% (at least 2 GB) is free, red under 8% (at least 1 GB).",
                    ));
                });
                let tips = tips(&s);
                if !tips.is_empty() {
                    section_title(ui, "Worth checking");
                    card(ui, |ui| {
                        for (sev, title, fix) in tips {
                            ui.horizontal(|ui| {
                                crate::widgets::severity_badge(ui, sev);
                                ui.label(RichText::new(title).strong());
                            });
                            ui.label(RichText::new(fix).color(CELADON).size(13.0));
                            ui.add_space(6.0);
                        }
                    });
                }
                section_title(ui, "Displays");
                card(ui, |ui| {
                    for d in &s.displays {
                        let tags = [(d.primary, "main"), (d.internal, "built-in")].iter().filter(|t| t.0).map(|t| t.1).collect::<Vec<_>>().join(", ");
                        ui.label(RichText::new(if tags.is_empty() { d.name.clone() } else { format!("{}  ({tags})", d.name) }).size(16.0).strong());
                        kv(ui, "Resolution", format!("{} × {}", d.width, d.height));
                        kv(ui, "Refresh rate", format!("{:.0} Hz", d.hz));
                        if d.max_hz > 0 {
                            kv(ui, "Highest available", format!("{} Hz", d.max_hz));
                        }
                        if d.bits > 0 {
                            kv(ui, "Colour depth", format!("{}-bit", d.bits));
                        }
                        ui.add_space(6.0);
                    }
                });
                section_title(ui, "Input devices");
                card(ui, |ui| {
                    for (label, list) in [("Mouse", &s.mice), ("Keyboard", &s.keyboards), ("Controller", &s.controllers)] {
                        for d in list {
                            kv(ui, label, if d.id.is_empty() { d.name.clone() } else { format!("{}  ({})", d.name, d.id) });
                        }
                    }
                    ui.label(muted("Mouse polling rate and DPI aren't reported to Windows, so they can't be read here."));
                });
                section_title(ui, "Network");
                card(ui, |ui| {
                    for n in &s.network {
                        kv(ui, n.kind, n.name.clone());
                        kv(ui, "Link speed", format!("{} Mb/s", n.link_mbps));
                    }
                    if let Some(w) = &s.wifi {
                        kv(ui, "Wi-Fi network", w.ssid.clone());
                        if !w.band.is_empty() {
                            kv(ui, "Band", format!("{} (channel {})", w.band, w.channel));
                        }
                        if !w.standard.is_empty() {
                            kv(ui, "Standard", w.standard.into());
                        }
                        kv(ui, "Signal", format!("{}%", w.signal_pct));
                    }
                    if s.network.is_empty() {
                        ui.label(muted("Not connected."));
                    }
                });
                if let Some(p) = &s.power {
                    section_title(ui, "Power");
                    card(ui, |ui| {
                        kv(ui, "Source", if p.on_ac { "Plugged in".into() } else { "Battery".to_string() });
                        if let Some(b) = p.battery_pct {
                            kv(ui, "Battery", format!("{b}%"));
                        }
                    });
                }
            },
        );
    }

    pub(crate) fn detect_system(&mut self) {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(SystemInfo::detect());
        });
        self.system_rx = Some(rx);
    }

    /// Takes the finished hardware read and updates the rating limits every page uses.
    pub(crate) fn poll_system(&mut self) {
        let Some(rx) = &self.system_rx else { return };
        if let Ok(s) = rx.try_recv() {
            set_limits(Limits { hz: s.main_hz().unwrap_or(60.0), ram_gb: s.ram_gb });
            self.system = Some(s);
            self.system_rx = None;
        }
    }
}

/// Setup problems the hardware read shows directly.
fn tips(s: &SystemInfo) -> Vec<(rigpulse_common::report::Severity, String, String)> {
    use rigpulse_common::report::Severity::*;
    let mut v = Vec::new();
    for d in &s.displays {
        if d.max_hz as f64 > d.hz + 1.5 {
            v.push((
                Warn,
                format!("{} runs at {:.0} Hz but supports {} Hz", d.name, d.hz, d.max_hz),
                "Fix: Settings › System › Display › Advanced display › Choose a refresh rate.".into(),
            ));
        }
    }
    if s.ram_sticks.len() == 1 && s.ram_slots >= 2 {
        v.push((
            Info,
            "One memory stick (single channel)".into(),
            "A second matching stick doubles memory bandwidth, which helps CPU-heavy games.".into(),
        ));
    }
    if let Some(p) = &s.power {
        if !p.on_ac && p.battery_pct.is_some() {
            v.push((Warn, "Running on battery".into(), "Laptops cut CPU and GPU power on battery. Plug in for games.".into()));
        }
    }
    if let Some(w) = &s.wifi {
        if w.band == "2.4 GHz" {
            v.push((Warn, "Wi-Fi on 2.4 GHz".into(), "5 GHz (or Ethernet) gives lower, steadier ping.".into()));
        }
        if w.signal_pct < 50 {
            v.push((Warn, format!("Weak Wi-Fi signal ({}%)", w.signal_pct), "Move closer to the router, or use Ethernet.".into()));
        }
    }
    for d in &s.drives {
        if d.total_gb > 0.0 && d.free_gb / d.total_gb < 0.1 {
            v.push((Warn, format!("{} is almost full ({:.0} GB free)", d.letter, d.free_gb), "Low space slows Windows and game updates.".into()));
        }
    }
    v
}
