//! Background jobs. Every action runs on its own thread and reports back over a channel, so
//! the window never blocks on PowerShell, the network or the disk.

use std::collections::{BTreeMap, HashMap};
use std::panic::{self, AssertUnwindSafe};
use std::sync::mpsc::Sender;
use std::thread;

use r6fixer::accounts;
use r6fixer::bans::statscc::{self, Client};
use r6fixer::bans::{BanReport, BanStatus};
use r6fixer::gamesettings;
use r6fixer::paths::Locations;
use r6fixer::system::network::{self, NetworkMode};
use r6fixer::system::{cache, compat, drivers, game, multiexe, power};
use r6fixer::update::{self, Flavor, Update, apply::Downloader, github};

pub enum Event {
    Log(String),
    /// The full set of discovered profiles (replaces the previous set).
    Users(BTreeMap<String, Vec<String>>),
    /// Ban results for some profiles (merged into what is shown).
    Bans(HashMap<String, BanReport>),
    Started(String),
    Finished(String),
    /// Result of an update check. `manual` checks report "up to date"; startup checks stay quiet.
    UpdateChecked {
        result: Result<Option<Update>, String>,
        manual: bool,
    },
    UpdateProgress {
        done: u64,
        total: u64,
    },
    UpdateFailed(String),
    /// The update is installed and the new version is starting: close this window.
    Quit,
}

/// Handle a job uses to talk to the UI.
#[derive(Clone)]
pub struct Ctx {
    tx: Sender<Event>,
    egui: egui::Context,
}

impl Ctx {
    pub fn new(tx: Sender<Event>, egui: egui::Context) -> Self {
        Self { tx, egui }
    }

    pub fn send(&self, event: Event) {
        let _ = self.tx.send(event);
        self.egui.request_repaint();
    }

    pub fn log(&self, message: &str) {
        self.send(Event::Log(message.trim().to_string()));
    }
}

/// Values a job needs, copied out of the UI at the moment the button was pressed.
#[derive(Clone)]
pub struct Snapshot {
    pub api_key: Option<String>,
    pub network_mode: NetworkMode,
    pub extra_game_dirs: Vec<std::path::PathBuf>,
}

/// Run `job` on a new thread, logging its start and its one-line summary.
pub fn spawn(ctx: &Ctx, title: &str, job: impl FnOnce(&Ctx) -> String + Send + 'static) {
    let ctx = ctx.clone();
    let title = title.to_string();
    ctx.send(Event::Started(title.clone()));
    thread::spawn(move || {
        ctx.log(&format!("[{title}] started"));
        let summary = match panic::catch_unwind(AssertUnwindSafe(|| job(&ctx))) {
            Ok(summary) if summary.is_empty() => "done".to_string(),
            Ok(summary) => summary,
            Err(_) => "failed unexpectedly (see the log above)".to_string(),
        };
        ctx.log(&format!("[{title}] {summary}"));
        ctx.send(Event::Finished(title));
    });
}

// ---------------------------------------------------------------------------------------------
// Jobs. Each returns the one-line summary shown in the log.
// ---------------------------------------------------------------------------------------------

pub fn refresh_users(ctx: &Ctx) -> (BTreeMap<String, Vec<String>>, String) {
    let users = accounts::discover(&Locations::from_env());
    ctx.send(Event::Users(users.clone()));
    let summary = format!("Found {} unique Ubisoft user IDs", users.len());
    (users, summary)
}

pub fn check_bans(ctx: &Ctx, ids: &[String], api_key: Option<String>) -> String {
    if ids.is_empty() {
        return "No users available to check".into();
    }
    let client = Client::new(api_key);
    let reports = statscc::check_all(&client, ids, statscc::DEFAULT_WORKERS, &|batch| {
        let mut lines: Vec<_> = batch.iter().map(|(id, r)| (id.clone(), r.status.label())).collect();
        lines.sort();
        for (id, label) in lines {
            ctx.log(&format!("Ban check {id}: {label}"));
        }
        ctx.send(Event::Bans(batch.clone()));
    });

    let count = |pred: fn(&BanStatus) -> bool| reports.values().filter(|r| pred(&r.status)).count();
    let banned = count(BanStatus::is_banned);
    let flagged = count(|s| matches!(s, BanStatus::Flagged { .. }));
    let untracked = count(|s| *s == BanStatus::NotTracked);
    let failed = count(|s| matches!(s, BanStatus::Failed(_)));
    let mut summary = format!(
        "Checked {} user(s): {banned} banned, {flagged} flagged, {untracked} not tracked by stats.cc",
        ids.len()
    );
    if failed > 0 {
        let reason = reports.values().find_map(|r| match &r.status {
            BanStatus::Failed(why) => Some(why.as_str()),
            _ => None,
        });
        summary.push_str(&format!("; {failed} failed: {}", reason.unwrap_or("unknown error")));
    }
    summary
}

pub fn refresh_users_and_bans(ctx: &Ctx, api_key: Option<String>) -> String {
    let (users, summary) = refresh_users(ctx);
    if users.is_empty() {
        return summary;
    }
    ctx.log("Auto-checking bans for detected accounts...");
    let ids: Vec<String> = users.into_keys().collect();
    format!("{summary}; {}", check_bans(ctx, &ids, api_key))
}

pub fn cleanup_users(ctx: &Ctx, ids: &[String], api_key: Option<String>) -> String {
    let loc = Locations::from_env();
    let (mut removed, mut skipped) = (0, 0);
    for id in ids {
        let report = accounts::cleanup(&loc, id);
        removed += report.removed.len();
        skipped += report.skipped.len();
        ctx.log(&format!(
            "Cleaned {id}: removed {} item(s), skipped {} item(s)",
            report.removed.len(),
            report.skipped.len()
        ));
    }
    refresh_users_and_bans(ctx, api_key);
    format!("Removed {removed} file/folder item(s), skipped {skipped} item(s) across {} user(s)", ids.len())
}

pub fn apply_gamesettings(ctx: &Ctx) -> String {
    let loc = Locations::from_env();
    let targets = gamesettings::find_targets(&loc);
    if targets.is_empty() {
        return "No GameSettings.ini files were found".into();
    }
    let beside_exe = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("GameSettings.ini")))
        .unwrap_or_default();
    let (template, embedded) = gamesettings::load_template(&beside_exe);
    let refresh_rate = gamesettings::detect_refresh_rate();

    let mut updated = 0;
    for path in &targets {
        match gamesettings::apply_to_file(path, &template, refresh_rate) {
            Ok(()) => {
                updated += 1;
                ctx.log(&format!("Updated: {}", path.display()));
            }
            Err(error) => ctx.log(&format!("Could not update {}: {error}", path.display())),
        }
    }
    let source = if embedded { "embedded defaults" } else { "GameSettings.ini beside the app" };
    format!(
        "Applied template to {updated}/{} file(s) using refresh rate {refresh_rate} Hz (source: {source})",
        targets.len()
    )
}

fn clear_one(path: &std::path::Path) -> String {
    let (files, dirs) = cache::clear_directory_contents(path);
    format!("Removed {files} files and {dirs} folders from {}", path.display())
}

pub fn clear_r6_shader_cache() -> String {
    clear_one(&cache::r6_shader_cache(&Locations::from_env()))
}

pub fn clear_ubisoft_cache() -> String {
    clear_one(&cache::ubisoft_launcher_cache(&Locations::from_env()))
}

pub fn clear_directx_cache() -> String {
    let (mut files, mut dirs) = (0, 0);
    for dir in cache::directx_cache_dirs(&Locations::from_env()) {
        let (f, d) = cache::clear_directory_contents(&dir);
        files += f;
        dirs += d;
    }
    format!("Removed {files} files and {dirs} folders across DirectX shader caches")
}

pub fn apply_network(ctx: &Ctx, mode: NetworkMode) -> String {
    network::apply(mode, &|line| ctx.log(line))
}

pub fn set_power_plan(ctx: &Ctx) -> String {
    if !r6fixer::system::admin::is_admin() {
        return "Admin rights are required for power plan changes. Relaunch as Administrator.".into();
    }
    power::set_high_performance(&|line| ctx.log(line))
}

pub fn disable_fullscreen_optimizations(ctx: &Ctx, extra_game_dirs: &[std::path::PathBuf]) -> String {
    compat::disable_fullscreen_optimizations(&Locations::from_env(), extra_game_dirs, &|line| ctx.log(line))
}

/// Reset what the `multiexe` launch error (QB Anti-Cheat 49666 and friends) comes from: close the
/// game, delete `<game folder>\\multiexe`, and empty `%LOCALAPPDATA%\\Ubisoft`, whose ini files point at
/// the staged executable. The game rebuilds all of it on its next start.
pub fn fix_multiexe(ctx: &Ctx, extra_game_dirs: &[std::path::PathBuf]) -> String {
    let loc = Locations::from_env();
    let dirs = game::game_dirs(&loc, extra_game_dirs);
    for dir in &dirs {
        ctx.log(&format!("Game folder: {}", dir.display()));
    }
    if dirs.is_empty() {
        ctx.log("No Rainbow Six Siege folder found; only the local Ubisoft folder can be reset");
    }
    let targets = multiexe::targets(&dirs, &loc.local_app_data);
    if targets.is_empty() {
        return if dirs.is_empty() {
            "Could not find a Rainbow Six Siege install. Enter the game folder in Game + Caches and try again".into()
        } else {
            format!("No multiexe folder found in {} game folder(s) and nothing to reset in AppData", dirs.len())
        };
    }
    multiexe::stop_game(&|line| ctx.log(line));
    let outcome = multiexe::fix(&targets, &multiexe::SystemUnlocker, &|line| ctx.log(line));
    let blockers = if outcome.failed.is_empty() { Vec::new() } else { multiexe::running_launchers() };
    multiexe::summary(&outcome, &blockers)
}

pub fn check_driver_updates(ctx: &Ctx) -> String {
    let report = drivers::gpu_driver_report();
    ctx.log(&format!("Current GPU drivers:\n{report}"));
    let opened = drivers::open_update_helpers(&report);
    if opened.is_empty() {
        "Could not open update helpers automatically".into()
    } else {
        format!("Opened update helpers: {}", opened.join(", "))
    }
}

pub fn full_optimization(ctx: &Ctx, snapshot: &Snapshot) -> String {
    type Step<'a> = (&'static str, Box<dyn Fn() -> String + 'a>);
    let steps: Vec<Step> = vec![
        ("Refresh users and bans", Box::new(|| refresh_users_and_bans(ctx, snapshot.api_key.clone()))),
        ("GameSettings", Box::new(|| apply_gamesettings(ctx))),
        ("Rainbow Six shader cache", Box::new(clear_r6_shader_cache)),
        ("Ubisoft launcher cache", Box::new(clear_ubisoft_cache)),
        ("DirectX shader cache", Box::new(clear_directx_cache)),
        ("Network", Box::new(|| apply_network(ctx, snapshot.network_mode))),
        ("Power plan", Box::new(|| set_power_plan(ctx))),
        ("Fullscreen optimizations", Box::new(|| disable_fullscreen_optimizations(ctx, &snapshot.extra_game_dirs))),
    ];
    for (name, step) in steps {
        let summary =
            panic::catch_unwind(AssertUnwindSafe(step)).unwrap_or_else(|_| format!("{name} failed unexpectedly"));
        ctx.log(&summary);
    }
    "Full optimization finished".into()
}

// ---------------------------------------------------------------------------------------------
// Updates
// ---------------------------------------------------------------------------------------------

/// The GitHub clients. The `e2e` test feature can point them at a local fake GitHub.
fn update_clients() -> (github::Client, Downloader) {
    #[cfg(feature = "e2e")]
    if let Ok(base) = std::env::var("R6FIXER_E2E_API") {
        return (github::Client::with_api_base(&base), Downloader::with_trusted_prefix(&base));
    }
    (github::Client::new(), Downloader::new())
}

pub fn check_for_update(ctx: &Ctx, include_prereleases: bool, manual: bool) -> String {
    let current = update::current_version();
    let result = update_clients().0.latest(&current, include_prereleases, Flavor::detect()).map_err(|e| e.to_string());
    let summary = match &result {
        Ok(Some(update)) => format!("Version {} is available (you have {current})", update.version),
        Ok(None) => format!("R6Fixer {current} is up to date"),
        Err(error) => format!("Could not check for updates: {error}"),
    };
    ctx.send(Event::UpdateChecked { result, manual });
    summary
}

/// Download, verify and install `update`, then ask the UI to close so the new version takes over.
pub fn install_update(ctx: &Ctx, update: &Update) -> String {
    let dir = update::staging_dir(&update.version);
    let progress = |done, total| ctx.send(Event::UpdateProgress { done, total });
    let staged = match update_clients().1.stage(update, &dir, &progress) {
        Ok(path) => path,
        Err(error) => {
            ctx.send(Event::UpdateFailed(error.to_string()));
            return format!("Update to {} failed: {error}", update.version);
        }
    };
    ctx.log("Update downloaded and verified; installing...");
    match update::apply::apply(update, &staged, &update::current_version()) {
        Ok(()) => {
            ctx.send(Event::Quit);
            format!("Installed {}; restarting", update.version)
        }
        Err(error) => {
            ctx.send(Event::UpdateFailed(error.to_string()));
            format!("Update to {} failed: {error}", update.version)
        }
    }
}
