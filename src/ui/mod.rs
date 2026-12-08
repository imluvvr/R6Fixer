//! The egui front end.

mod accounts;
mod pages;
mod theme;
mod widgets;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::mpsc::{self, Receiver};

use egui::{Align, Layout, RichText};
use r6fixer::APP_TITLE;
use r6fixer::bans::BanReport;
use r6fixer::secrets::{self, Vault};
use r6fixer::settings::{Migration, Settings, ThemeChoice};
use r6fixer::system::network::NetworkMode;
use r6fixer::update::{self, Flavor, Update};

use crate::tasks::{self, Ctx, Event, Snapshot};

const MAX_LOG_LINES: usize = 5_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Accounts,
    Game,
    Network,
    System,
    Logs,
    Settings,
}

impl Tab {
    const ALL: [Tab; 6] = [Tab::Accounts, Tab::Game, Tab::Network, Tab::System, Tab::Logs, Tab::Settings];

    fn label(self) -> &'static str {
        match self {
            Tab::Accounts => "Accounts",
            Tab::Game => "Game + Caches",
            Tab::Network => "Network",
            Tab::System => "System",
            Tab::Logs => "Logs",
            Tab::Settings => "Settings",
        }
    }
}

/// A destructive action waiting for the user's confirmation.
struct Confirm {
    message: String,
    /// Label of the button that goes ahead (the other one is always "Cancel").
    confirm_label: &'static str,
    /// Colour the confirm button as dangerous (deleting user data).
    destructive: bool,
    action: ConfirmAction,
}

enum ConfirmAction {
    CleanUsers { title: &'static str, ids: Vec<String> },
    FixMultiexe { extra_game_dirs: Vec<std::path::PathBuf> },
}

/// What the command line said about how this process was started.
#[derive(Default)]
pub struct Startup {
    /// Set by the previous version when it relaunched us after an update.
    pub updated_from: Option<String>,
}

enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available(Update),
    Downloading { version: String, done: u64, total: u64 },
    Failed(String),
}

pub struct App {
    ctx: Ctx,
    events: Receiver<Event>,
    settings: Settings,
    tab: Tab,

    vault: Vault,
    /// The stats.cc key held in the vault.
    api_key: Option<String>,
    key_input: String,
    key_notice: Option<String>,
    /// Why a legacy plain-text key could not be moved into the vault, if that happened.
    migration_problem: Option<String>,

    flavor: Flavor,
    update: UpdateState,
    show_notes: bool,

    users: BTreeMap<String, Vec<String>>,
    bans: HashMap<String, BanReport>,
    selected: BTreeSet<String>,

    log: Vec<String>,
    running: Vec<String>,
    network_mode: NetworkMode,
    confirm: Option<Confirm>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, startup: Startup) -> Self {
        update::cleanup_staging();
        let mut settings = Settings::load();
        let vault = Vault::system();
        let mut migration_problem = None;
        match settings.migrate_legacy_key(&vault) {
            Migration::Migrated => settings.save(), // rewrites the file without the plain-text key
            Migration::Failed(why) => migration_problem = Some(why),
            Migration::Skipped | Migration::NothingToMigrate => {}
        }
        let mut log = vec!["Administrator mode active. Use the tabs above to run actions by category.".to_string()];
        let api_key = match vault.statscc_key() {
            Ok(key) => key,
            Err(error) => {
                log.push(format!("Could not read the saved stats.cc key: {error}"));
                None
            }
        };
        if let Some(old) = &startup.updated_from {
            log.push(format!("Updated from {old} to {}.", update::current_version()));
        }
        theme::configure_style(&cc.egui_ctx);
        theme::apply(&cc.egui_ctx, settings.theme);

        let (tx, events) = mpsc::channel();
        let ctx = Ctx::new(tx, cc.egui_ctx.clone());
        let check_on_start = settings.check_for_updates;
        let mut app = Self {
            ctx,
            events,
            settings,
            tab: Tab::Accounts,
            vault,
            api_key,
            key_input: String::new(),
            key_notice: None,
            migration_problem,
            flavor: Flavor::detect(),
            update: UpdateState::Idle,
            show_notes: false,
            users: BTreeMap::new(),
            bans: HashMap::new(),
            selected: BTreeSet::new(),
            log,
            running: Vec::new(),
            network_mode: NetworkMode::default(),
            confirm: None,
        };
        app.refresh_users_and_bans();
        if check_on_start {
            app.check_for_update(false);
        }
        app
    }

    /// The key to send to stats.cc: the vault's, else a legacy plain-text one that could not be
    /// migrated, else the `STATSCC_API_KEY` environment variable.
    fn effective_key(&self) -> Option<String> {
        secrets::effective_statscc_key(self.api_key.as_deref().or(self.settings.legacy_key()))
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            api_key: self.effective_key(),
            network_mode: self.network_mode,
            extra_game_dirs: self.settings.extra_game_dirs(),
        }
    }

    // --- updates -----------------------------------------------------------------------------

    fn busy_with_update(&self) -> bool {
        matches!(self.update, UpdateState::Checking | UpdateState::Downloading { .. })
    }

    fn check_for_update(&mut self, manual: bool) {
        if self.busy_with_update() {
            return;
        }
        self.update = UpdateState::Checking;
        let include_prereleases = self.settings.include_prereleases;
        tasks::spawn(&self.ctx, "Checking for updates", move |ctx| {
            tasks::check_for_update(ctx, include_prereleases, manual)
        });
    }

    fn install_update(&mut self) {
        let UpdateState::Available(update) = std::mem::replace(&mut self.update, UpdateState::Idle) else {
            return;
        };
        self.update = UpdateState::Downloading { version: update.version.to_string(), done: 0, total: 0 };
        tasks::spawn(&self.ctx, "Installing update", move |ctx| tasks::install_update(ctx, &update));
    }

    // --- actions -----------------------------------------------------------------------------

    fn refresh_users_and_bans(&self) {
        let key = self.snapshot().api_key;
        tasks::spawn(&self.ctx, "Refreshing discovered users", move |ctx| tasks::refresh_users_and_bans(ctx, key));
    }

    /// Check the selected accounts, or every account when none is selected.
    fn check_bans(&self) {
        let ids: Vec<String> = if self.selected.is_empty() {
            self.users.keys().cloned().collect()
        } else {
            self.selected.iter().cloned().collect()
        };
        let key = self.snapshot().api_key;
        tasks::spawn(&self.ctx, "Checking ban status", move |ctx| tasks::check_bans(ctx, &ids, key));
    }

    fn run_confirmed(&self, action: ConfirmAction) {
        match action {
            ConfirmAction::CleanUsers { title, ids } => {
                let key = self.snapshot().api_key;
                tasks::spawn(&self.ctx, title, move |ctx| tasks::cleanup_users(ctx, &ids, key));
            }
            ConfirmAction::FixMultiexe { extra_game_dirs } => {
                tasks::spawn(&self.ctx, "Fixing multiexe error", move |ctx| tasks::fix_multiexe(ctx, &extra_game_dirs));
            }
        }
    }

    fn ask_to_clean(&mut self, title: &'static str, ids: Vec<String>, what: &str) {
        let message = format!("Delete all discovered local data for {} {what}?\n\nThis cannot be undone.", ids.len());
        self.confirm = Some(Confirm {
            message,
            confirm_label: "Delete",
            destructive: true,
            action: ConfirmAction::CleanUsers { title, ids },
        });
    }

    fn ask_to_fix_multiexe(&mut self) {
        let local = r6fixer::paths::Locations::from_env().local_app_data;
        let entries = r6fixer::system::multiexe::local_entries(&local);
        let contents = if entries.is_empty() { "currently empty".to_string() } else { entries.join(", ") };
        let message = format!(
            "This closes Rainbow Six Siege if it is running, then resets its multiexe state:\n\n\
             \u{2022} deletes the multiexe folder inside the game folder\n\
             \u{2022} deletes everything inside %LOCALAPPDATA%\\Ubisoft ({contents}), including the ini files that \
             point at the staged executable. Anything else stored there is deleted too.\n\n\
             The \"Ubisoft Game Launcher\" folder is not touched. The game rebuilds what it needs on its next start."
        );
        self.confirm = Some(Confirm {
            message,
            confirm_label: "Reset",
            destructive: true,
            action: ConfirmAction::FixMultiexe { extra_game_dirs: self.settings.extra_game_dirs() },
        });
    }

    // --- events ------------------------------------------------------------------------------

    fn drain_events(&mut self, egui_ctx: &egui::Context) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Log(line) => {
                    self.log.push(line);
                    if self.log.len() > MAX_LOG_LINES {
                        self.log.drain(..self.log.len() - MAX_LOG_LINES);
                    }
                }
                Event::Users(users) => {
                    self.bans.retain(|id, _| users.contains_key(id));
                    self.selected.retain(|id| users.contains_key(id));
                    self.users = users;
                }
                Event::Bans(reports) => {
                    for (id, report) in reports {
                        if self.users.contains_key(&id) {
                            self.bans.insert(id, report);
                        }
                    }
                }
                Event::UpdateChecked { result, manual } => {
                    self.update = match result {
                        Ok(Some(update)) => UpdateState::Available(update),
                        Ok(None) if manual => UpdateState::UpToDate,
                        Err(error) if manual => UpdateState::Failed(error),
                        Ok(None) | Err(_) => UpdateState::Idle,
                    }
                }
                Event::UpdateProgress { done, total } => {
                    if let UpdateState::Downloading { done: d, total: t, .. } = &mut self.update {
                        (*d, *t) = (done, total);
                    }
                }
                Event::UpdateFailed(error) => self.update = UpdateState::Failed(error),
                Event::Quit => egui_ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                Event::Started(title) => self.running.push(title),
                Event::Finished(title) => {
                    if let Some(i) = self.running.iter().position(|t| *t == title) {
                        self.running.remove(i);
                    }
                }
            }
        }
    }

    // --- layout ------------------------------------------------------------------------------

    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading(RichText::new("R6Fixer Control Center").strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let before = self.settings.theme;
                egui::ComboBox::from_id_salt("theme").selected_text(self.settings.theme.label()).width(90.0).show_ui(
                    ui,
                    |ui| {
                        for choice in ThemeChoice::ALL {
                            ui.selectable_value(&mut self.settings.theme, choice, choice.label());
                        }
                    },
                );
                ui.label(RichText::new("Theme").weak());
                if self.settings.theme != before {
                    theme::apply(ui.ctx(), self.settings.theme);
                    self.settings.save();
                }
            });
        });
        ui.label(
            RichText::new(
                "Discover Ubisoft user IDs, check their ban status, clean cached data, apply optimized \
                 GameSettings values, and run Windows performance/network actions.",
            )
            .weak(),
        );
    }

    fn update_banner(&mut self, ui: &mut egui::Ui) {
        let mut dismiss = false;
        let mut install = false;
        match &self.update {
            UpdateState::Available(update) => {
                ui.horizontal_wrapped(|ui| {
                    let kind = if update.prerelease { " (pre-release)" } else { "" };
                    ui.label(
                        RichText::new(format!(
                            "R6Fixer {}{kind} is available. You have {}.",
                            update.version,
                            update::current_version()
                        ))
                        .strong(),
                    );
                    install = ui.button("Update and restart").clicked();
                    if !update.notes.is_empty() {
                        ui.toggle_value(&mut self.show_notes, "What's new");
                    }
                    dismiss = ui.button("Later").clicked();
                });
                if self.show_notes {
                    egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                        ui.label(RichText::new(&update.notes).monospace());
                    });
                }
            }
            UpdateState::Downloading { version, done, total } => {
                ui.horizontal(|ui| {
                    ui.label(format!("Downloading {version}..."));
                    let fraction = if *total > 0 { *done as f32 / *total as f32 } else { 0.0 };
                    ui.add(egui::ProgressBar::new(fraction).desired_width(260.0).show_percentage());
                });
            }
            UpdateState::Failed(error) => {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(ui.visuals().warn_fg_color, format!("Update problem: {error}"));
                    dismiss = ui.button("Dismiss").clicked();
                });
            }
            UpdateState::Idle | UpdateState::Checking | UpdateState::UpToDate => {}
        }
        if install {
            self.install_update();
        }
        if dismiss {
            self.update = UpdateState::Idle;
            self.show_notes = false;
        }
    }

    fn has_update_banner(&self) -> bool {
        matches!(self.update, UpdateState::Available(_) | UpdateState::Downloading { .. } | UpdateState::Failed(_))
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if self.running.is_empty() {
                ui.label(RichText::new(self.log.last().map(String::as_str).unwrap_or("Ready")).weak());
            } else {
                ui.spinner();
                ui.label(self.running.join(" · "));
            }
        });
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(confirm) = &self.confirm else { return };
        let mut decision = None;
        let modal = egui::Modal::new(egui::Id::unique("confirm")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(RichText::new(APP_TITLE).strong().size(16.0));
            ui.add_space(6.0);
            ui.label(&confirm.message);
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let mut label = RichText::new(confirm.confirm_label);
                if confirm.destructive {
                    label = label.color(ui.visuals().error_fg_color);
                }
                if ui.button(label).clicked() {
                    decision = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    decision = Some(false);
                }
            });
        });
        if modal.should_close() {
            decision = Some(false); // Esc or a click outside the dialog
        }
        if let Some(confirmed) = decision {
            let confirm = self.confirm.take().expect("checked above");
            if confirmed {
                self.run_confirmed(confirm.action);
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.drain_events(&ctx);

        egui::Panel::top("header").show(ui, |ui| {
            ui.add_space(6.0);
            self.header(ui);
            ui.add_space(6.0);
        });
        if self.has_update_banner() {
            egui::Panel::top("update").show(ui, |ui| {
                ui.add_space(4.0);
                self.update_banner(ui);
                ui.add_space(4.0);
            });
        }
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.add_space(3.0);
            self.status_bar(ui);
            ui.add_space(3.0);
        });
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                for tab in Tab::ALL {
                    ui.selectable_value(&mut self.tab, tab, tab.label());
                }
            });
            ui.separator();
            match self.tab {
                Tab::Accounts => self.accounts_tab(ui),
                Tab::Game => self.game_tab(ui),
                Tab::Network => self.network_tab(ui),
                Tab::System => self.system_tab(ui),
                Tab::Logs => self.logs_tab(ui),
                Tab::Settings => self.settings_tab(ui),
            }
        });
        self.confirm_dialog(&ctx);
    }
}
