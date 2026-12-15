//! Add-ons: optional extras, each off until the user turns it on. The collector does the work.

use super::heading;
use crate::theme::*;
use crate::{fmt_date, App};
use eframe::egui::{self, RichText};

impl App {
    pub(crate) fn addons_page(&mut self, ui: &mut egui::Ui) {
        heading(ui, "Add-ons", "Optional extras. Each one is off until you turn it on.");

        section_title(ui, "Wi-Fi auto-reset");
        card(ui, |ui| {
            if ui.checkbox(&mut self.cfg.addons.wifi_reset, RichText::new("Reset Wi-Fi when the connection drops").color(TEXT)).changed() {
                self.cfg.save();
            }
            ui.label(muted(
                "When nothing comes back from your router or the internet for 1.5 seconds, even while Windows still shows Wi-Fi \
                 as connected, RigPulse turns Wi-Fi off and on again, like the Wi-Fi switch in Settings. A reset takes about \
                 5 seconds offline, so short drops may last a little longer. \
                 It waits 30 seconds between resets and stops after 3 in a row that don't help, until the connection returns. \
                 Does nothing on a cable.",
            ));
            if self.cfg.addons.wifi_reset && !self.agent_running() {
                ui.label(RichText::new("The background collector is off, so this can't run. Start it in Settings.").color(RED));
            }
            let log = std::fs::read_to_string(rigpulse_common::data_dir().join("wifi-resets.log")).unwrap_or_default();
            let resets: Vec<&str> = log.lines().filter(|l| !l.trim().is_empty()).collect();
            match resets.last().and_then(|l| l.split_once(' ')) {
                Some((ms, network)) => {
                    let when = ms.parse().map(fmt_date).unwrap_or_default();
                    ui.label(muted(format!("Last reset: {when} ({network}) · {} in total", resets.len())));
                }
                None => {
                    ui.label(muted("No resets yet."));
                }
            }
        });
    }
}
