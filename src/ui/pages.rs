//! The Game, Network, System, Logs and Settings tabs.

use egui::{Align, Layout, RichText};
use r6fixer::secrets;
use r6fixer::system::network::NetworkMode;
use r6fixer::update::{self, Flavor};

use super::widgets::{action_card, section_title};
use super::{App, UpdateState, theme};
use crate::tasks;

impl App {
    pub(super) fn game_tab(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            self.multiexe_card(ui);
            if action_card(
                ui,
                "GameSettings Optimization",
                "Apply optimized GameSettings values to all discovered Rainbow Six user profiles. \
                 A one-time GameSettings.ini.bak backup is kept next to each file.",
                "Apply GameSettings To All Profiles",
            ) {
                tasks::spawn(&self.ctx, "Applying GameSettings template", tasks::apply_gamesettings);
            }
            if action_card(
                ui,
                "Rainbow Six Shader Cache",
                "Clear local Rainbow Six shader cache files to help with stutter after updates.",
                "Clear Rainbow Six Shader Cache",
            ) {
                tasks::spawn(&self.ctx, "Clearing Rainbow Six shader cache", |_| tasks::clear_r6_shader_cache());
            }
            if action_card(
                ui,
                "Ubisoft Launcher Cache",
                "Clear Ubisoft launcher cache under ProgramData.",
                "Clear Ubisoft Launcher Cache",
            ) {
                tasks::spawn(&self.ctx, "Clearing Ubisoft launcher cache", |_| tasks::clear_ubisoft_cache());
            }
            if action_card(
                ui,
                "DirectX Shader Cache",
                "Clear DirectX and common vendor shader caches (NVIDIA/AMD).",
                "Clear DirectX Shader Cache",
            ) {
                tasks::spawn(&self.ctx, "Clearing DirectX shader caches", |_| tasks::clear_directx_cache());
            }
        });
    }

    fn multiexe_card(&mut self, ui: &mut egui::Ui) {
        egui::Frame::group(ui.style()).inner_margin(14.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Fix multiexe launch error").strong().size(15.0));
            ui.label(
                RichText::new(
                    "If Siege will not launch (QB Anti-Cheat error 49666, \"move the current executable before \
                     staging\"), a stale multiexe copy is usually the cause. This closes the game, then deletes the \
                     multiexe folder in the game folder and empties %LOCALAPPDATA%\\Ubisoft (its ini files point at \
                     the staged copy), unlocking anything that resists. The game rebuilds what it needs on its next \
                     launch. Close Ubisoft Connect and Steam first if it keeps failing.",
                )
                .weak(),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let idle = self.running.is_empty();
                if ui.add_enabled(idle, egui::Button::new("Fix multiexe error")).clicked() {
                    self.ask_to_fix_multiexe();
                }
                ui.label(RichText::new("Game folder (only if not found automatically):").weak());
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut self.settings.game_dir)
                        .hint_text(r"e.g. D:\Games\Tom Clancy's Rainbow Six Siege")
                        .desired_width(300.0),
                );
                if edit.lost_focus() {
                    self.settings.save();
                }
            });
        });
        ui.add_space(6.0);
    }

    pub(super) fn network_tab(&mut self, ui: &mut egui::Ui) {
        egui::Frame::group(ui.style()).inner_margin(14.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Network Mode").strong().size(15.0));
            ui.label(
                RichText::new(
                    "Choose the profile, then apply. Cloudflare DNS and adapter-level tuning are applied to \
                     active Ethernet and Wi-Fi adapters. Lowest ping varies by router/ISP, so test both \
                     profiles if needed.",
                )
                .weak(),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                for mode in [NetworkMode::Latency, NetworkMode::Throughput] {
                    ui.radio_value(&mut self.network_mode, mode, mode.label());
                }
            });
        });
        ui.add_space(6.0);
        if ui.button("Apply Network Optimizations").clicked() {
            let mode = self.network_mode;
            tasks::spawn(&self.ctx, "Applying network optimizations", move |ctx| tasks::apply_network(ctx, mode));
        }
    }

    pub(super) fn system_tab(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            if action_card(
                ui,
                "Power Plan",
                "Set Ultimate or High Performance and disable sleep/hibernate timeouts.",
                "Set High Performance Power Plan",
            ) {
                tasks::spawn(&self.ctx, "Setting high performance power plan", tasks::set_power_plan);
            }
            if action_card(
                ui,
                "Fullscreen Compatibility",
                "Disable fullscreen optimizations for detected Rainbow Six executables.",
                "Disable Fullscreen Optimizations",
            ) {
                let extra = self.settings.extra_game_dirs();
                tasks::spawn(&self.ctx, "Disabling fullscreen optimizations", move |ctx| {
                    tasks::disable_fullscreen_optimizations(ctx, &extra)
                });
            }
            if action_card(
                ui,
                "Graphics Drivers",
                "Inspect current GPU driver versions and open update helpers.",
                "Check Graphics Driver Updates",
            ) {
                tasks::spawn(&self.ctx, "Checking graphics driver updates", tasks::check_driver_updates);
            }
            if action_card(
                ui,
                "One-Click Run",
                "Run all key optimization actions in sequence (users and bans, GameSettings, caches, \
                 network, power plan, fullscreen flags).",
                "Run Full Optimization",
            ) {
                let snapshot = self.snapshot();
                tasks::spawn(&self.ctx, "Running full optimization", move |ctx| {
                    tasks::full_optimization(ctx, &snapshot)
                });
            }
        });
    }

    pub(super) fn logs_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            section_title(ui, "Action Log");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Clear").clicked() {
                    self.log.clear();
                }
                if ui.button("Copy").clicked() {
                    ui.ctx().copy_text(self.log.join("\n"));
                }
            });
        });
        egui::ScrollArea::vertical().auto_shrink(false).stick_to_bottom(true).show(ui, |ui| {
            for line in &self.log {
                ui.label(RichText::new(line).monospace());
            }
        });
    }

    pub(super) fn settings_tab(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            self.credentials_card(ui);
            ui.add_space(8.0);
            self.updates_card(ui);
        });
    }

    fn credentials_card(&mut self, ui: &mut egui::Ui) {
        egui::Frame::group(ui.style()).inner_margin(14.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Ban status source: stats.cc API").strong().size(15.0));
            ui.label(
                RichText::new(
                    "Ban checks use the official stats.cc API, which looks accounts up by Ubisoft profile ID \
                     and answers for ten accounts per request. stats.cc currently answers without a key, with \
                     lower limits, and has announced that keys will become mandatory. Create a free key in the \
                     stats.cc developer dashboard and paste it here to be ready.",
                )
                .weak(),
            );
            ui.hyperlink_to("stats.cc developer dashboard", "https://developers.stats.cc");
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                ui.label("API key");
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut self.key_input)
                        .password(true)
                        .hint_text(if self.api_key.is_some() { "saved \u{2014} paste a new key to replace it" } else { "scc_..." })
                        .desired_width(340.0),
                );
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (ui.add_enabled(!self.key_input.trim().is_empty(), egui::Button::new("Save")).clicked() || enter)
                    && !self.key_input.trim().is_empty()
                {
                    self.save_api_key();
                }
                if ui.add_enabled(self.api_key.is_some(), egui::Button::new("Remove")).clicked() {
                    self.remove_api_key();
                }
            });

            let (text, color) = if self.api_key.is_some() {
                (format!("A key is saved in {} and sent with every ban check.", self.vault.describe()), theme::ok_color(ui))
            } else if let Some(why) = &self.migration_problem {
                (
                    format!("Your old plain-text key could not be moved into secure storage ({why}); it is still being used."),
                    ui.visuals().warn_fg_color,
                )
            } else if self.settings.legacy_key().is_some() {
                ("Using the key from the old settings file (it is only moved into Credential Manager on Windows).".to_string(), ui.visuals().weak_text_color())
            } else if std::env::var_os("STATSCC_API_KEY").is_some() {
                ("Using the STATSCC_API_KEY environment variable.".to_string(), theme::ok_color(ui))
            } else {
                ("No key set: requests are sent without one.".to_string(), ui.visuals().weak_text_color())
            };
            ui.colored_label(color, text);
            if let Some(notice) = &self.key_notice {
                ui.label(notice);
            }
            let storage = if self.vault.persistent() {
                format!("Stored encrypted in {} (entry \"{}/{}\"), never in a file.", self.vault.describe(), secrets::SERVICE, secrets::STATSCC_API_KEY)
            } else {
                "This platform has no secure store, so a key only lasts for this session.".to_string()
            };
            ui.label(RichText::new(storage).weak().small());
        });
    }

    fn save_api_key(&mut self) {
        let key = self.key_input.trim().to_string();
        match self.vault.set_statscc_key(&key) {
            Ok(()) => {
                self.api_key = Some(key);
                self.key_input.clear();
                self.key_notice = Some("Saved.".into());
                if self.settings.legacy_key().is_some() {
                    self.settings.forget_legacy_key();
                    self.migration_problem = None;
                    self.settings.save();
                }
            }
            Err(error) => self.key_notice = Some(format!("Could not save the key: {error}")),
        }
    }

    fn remove_api_key(&mut self) {
        match self.vault.clear_statscc_key() {
            Ok(()) => {
                self.api_key = None;
                self.key_notice = Some("Removed.".into());
            }
            Err(error) => self.key_notice = Some(format!("Could not remove the key: {error}")),
        }
    }

    fn updates_card(&mut self, ui: &mut egui::Ui) {
        egui::Frame::group(ui.style()).inner_margin(14.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Updates").strong().size(15.0));
            let how = match self.flavor {
                Flavor::Standalone => "standalone exe (updated in place)",
                Flavor::Setup => "installed with the setup program",
                Flavor::Msi => "installed from the MSI",
            };
            ui.label(RichText::new(format!("Version {} \u{2014} {how}", update::current_version())).weak());
            ui.add_space(4.0);

            let mut changed = false;
            changed |=
                ui.checkbox(&mut self.settings.check_for_updates, "Check for updates when R6Fixer starts").changed();
            changed |= ui
                .checkbox(&mut self.settings.include_prereleases, "Include pre-releases")
                .on_hover_text("Test builds published on GitHub before a version is declared stable.")
                .changed();
            if changed {
                self.settings.save();
            }

            ui.horizontal(|ui| {
                if ui.add_enabled(!self.busy_with_update(), egui::Button::new("Check for updates now")).clicked() {
                    self.check_for_update(true);
                }
                match &self.update {
                    UpdateState::Checking => {
                        ui.spinner();
                        ui.label("Checking...");
                    }
                    UpdateState::UpToDate => {
                        ui.colored_label(theme::ok_color(ui), "You are on the latest version.");
                    }
                    UpdateState::Available(update) => {
                        ui.label(format!("Version {} is available.", update.version));
                    }
                    _ => {}
                }
            });
        });
    }
}
