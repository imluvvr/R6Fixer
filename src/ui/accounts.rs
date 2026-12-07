//! The Accounts tab: discovered profiles, their ban status, and cleanup.

use egui::{Align, Layout, RichText, Sense};
use egui_extras::{Column, TableBuilder};
use r6fixer::bans::BanStatus;

use super::{App, theme, widgets};

impl App {
    pub(super) fn accounts_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            widgets::section_title(ui, "Discovered Ubisoft Users");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("{} user(s)", self.users.len())).weak());
            });
        });

        // Everything below the table has a fixed height, so the table gets what is left.
        let table_height = (ui.available_height() - 250.0).max(140.0);
        self.users_table(ui, table_height);

        ui.horizontal(|ui| {
            if ui.small_button("Select all").clicked() {
                self.selected = self.users.keys().cloned().collect();
            }
            if ui.small_button("Select none").clicked() {
                self.selected.clear();
            }
            ui.label(RichText::new(format!("{} selected", self.selected.len())).weak());
        });

        self.user_actions(ui);
        self.selected_details(ui);
    }

    fn users_table(&mut self, ui: &mut egui::Ui, height: f32) {
        let ids: Vec<String> = self.users.keys().cloned().collect();
        TableBuilder::new(ui)
            .striped(true)
            .sense(Sense::click())
            .max_scroll_height(height)
            .min_scrolled_height(height)
            .column(Column::exact(28.0))
            .column(Column::exact(300.0))
            .column(Column::initial(170.0).at_least(80.0))
            .column(Column::exact(70.0))
            .column(Column::remainder().at_least(150.0))
            .header(24.0, |mut header| {
                for title in ["", "User ID", "Username", "Sources", "Ban status"] {
                    header.col(|ui| {
                        ui.strong(title);
                    });
                }
            })
            .body(|body| {
                body.rows(26.0, ids.len(), |mut row| {
                    let id = &ids[row.index()];
                    let is_selected = self.selected.contains(id);
                    row.set_selected(is_selected);
                    let report = self.bans.get(id);
                    let status = report.map(|r| &r.status).unwrap_or(&BanStatus::Unknown);

                    row.col(|ui| {
                        let mut checked = is_selected;
                        if ui.checkbox(&mut checked, "").changed() {
                            if checked {
                                self.selected.insert(id.clone());
                            } else {
                                self.selected.remove(id);
                            }
                        }
                    });
                    row.col(|ui| {
                        ui.label(RichText::new(id).monospace());
                    });
                    row.col(|ui| {
                        ui.label(report.and_then(|r| r.username.as_deref()).unwrap_or("—"));
                    });
                    row.col(|ui| {
                        ui.label(self.users[id].len().to_string());
                    });
                    row.col(|ui| {
                        let color = if is_selected {
                            ui.visuals().selection.stroke.color // keep the text legible on the highlight
                        } else {
                            theme::status_color(ui, status)
                        };
                        let text = RichText::new(status.label()).color(color);
                        let response = ui.label(if status.is_banned() { text.strong() } else { text });
                        if let BanStatus::Failed(why) = status {
                            response.on_hover_text(why);
                        }
                    });
                    // Clicking anywhere else on the row selects just that account.
                    if row.response().clicked() {
                        self.selected.clear();
                        self.selected.insert(id.clone());
                    }
                });
            });
    }

    fn user_actions(&mut self, ui: &mut egui::Ui) {
        let idle = self.running.is_empty();
        let banned: Vec<String> =
            self.users.keys().filter(|id| self.bans.get(*id).is_some_and(|r| r.status.is_banned())).cloned().collect();
        let check_label =
            if self.selected.is_empty() { "Check all ban statuses" } else { "Check selected ban statuses" };

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(idle, egui::Button::new("Refresh users")).clicked() {
                self.refresh_users_and_bans();
            }
            if ui.add_enabled(idle && !self.users.is_empty(), egui::Button::new(check_label)).clicked() {
                self.check_bans();
            }
            let error_color = ui.visuals().error_fg_color;
            let danger = |text: &str| RichText::new(text.to_string()).color(error_color);
            if ui
                .add_enabled(idle && !self.selected.is_empty(), egui::Button::new(danger("Clean selected users")))
                .clicked()
            {
                let ids = self.selected.iter().cloned().collect();
                self.ask_to_clean("Cleaning selected users", ids, "selected user(s)");
            }
            if ui
                .add_enabled(idle && !banned.is_empty(), egui::Button::new(danger("Clean banned users")))
                .on_disabled_hover_text("No banned users are currently detected.")
                .clicked()
            {
                self.ask_to_clean("Cleaning banned users", banned, "banned user(s)");
            }
        });
    }

    fn selected_details(&self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut selected = self.selected.iter();
            let (Some(id), None) = (selected.next(), selected.next()) else {
                ui.label(RichText::new("Select one user to see where its ID was found.").weak());
                return;
            };
            ui.label(RichText::new(id).monospace().strong());
            if let Some(report) = self.bans.get(id) {
                if let BanStatus::Banned { since: Some(since), .. } = &report.status {
                    ui.label(format!("Banned since {since}"));
                }
                if let BanStatus::Failed(why) = &report.status {
                    ui.colored_label(ui.visuals().warn_fg_color, why);
                }
                if matches!(report.status, BanStatus::NotTracked) {
                    ui.label(
                        RichText::new("stats.cc has no record of this profile, so its ban status is unknown.").weak(),
                    );
                }
            }
            let mut sources = self.users.get(id).cloned().unwrap_or_default();
            sources.sort();
            ui.label(format!("Located in {} location(s):", sources.len()));
            egui::ScrollArea::vertical().max_height(70.0).show(ui, |ui| {
                for (i, source) in sources.iter().enumerate() {
                    ui.label(format!("{}. {source}", i + 1));
                }
            });
        });
    }
}
