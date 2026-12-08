//! Test-only entry points (feature `e2e`) that drive the real update flow without a window, so
//! `packaging/e2e-update.sh` can run it end to end under Wine against a local fake GitHub.
//!
//! * `--e2e-update <base-url>`: check `<base-url>` for a newer release, download, verify and
//!   install it, exactly as the app does, then exit so the new version can take over.
//! * `--e2e-credential`: round-trip a secret through the real Credential Manager backend.
//! * `--e2e-multiexe <game folder> --e2e-local-app-data <dir>`: run the multiexe reset against fake folders.
//! * `--updated-from <old>`: what the relaunched new version sees; records it in
//!   `e2e-result.txt` next to the executable and exits.

use r6fixer::secrets::Vault;
use r6fixer::system::multiexe;
use r6fixer::update::{self, Flavor, apply, github};

pub fn run() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();

    if let Some(old) = value("--updated-from") {
        let line = format!("updated from {old} to {}\n", update::current_version());
        let result = std::env::current_exe().ok()?.with_file_name("e2e-result.txt");
        std::fs::write(result, line).ok()?;
        return Some(0);
    }

    if let Some(dir) = value("--e2e-multiexe") {
        let local = value("--e2e-local-app-data").unwrap_or_default();
        return Some(multiexe_fix(&dir, &local));
    }

    if args.iter().any(|a| a == "--e2e-credential") {
        return Some(credential_round_trip());
    }

    let base = value("--e2e-update")?;
    let flavor = Flavor::detect();
    let current = update::current_version();
    println!("running {current} as {flavor:?}");
    let found = github::Client::with_api_base(&base).latest(&current, true, flavor);
    let update = match found {
        Ok(Some(update)) => update,
        Ok(None) => {
            println!("no update found");
            return Some(3);
        }
        Err(error) => {
            println!("check failed: {error}");
            return Some(2);
        }
    };
    println!("found {} ({})", update.version, update.asset.name);
    let staged = match apply::Downloader::with_trusted_prefix(&base).stage(
        &update,
        &update::staging_dir(&update.version),
        &|_, _| {},
    ) {
        Ok(path) => path,
        Err(error) => {
            println!("download failed: {error}");
            return Some(4);
        }
    };
    println!("staged {}", staged.display());
    match apply::apply(&update, &staged, &current) {
        Ok(()) => {
            println!("applied; exiting so the new version can start");
            Some(0)
        }
        Err(error) => {
            println!("apply failed: {error}");
            Some(5)
        }
    }
}

fn credential_round_trip() -> i32 {
    let vault = Vault::system();
    println!("vault: {} (persistent: {})", vault.describe(), vault.persistent());
    let check = || -> Result<(), String> {
        vault.set_statscc_key("  scc_e2e_secret  ").map_err(|e| e.to_string())?;
        let stored = vault.statscc_key().map_err(|e| e.to_string())?;
        if stored.as_deref() != Some("scc_e2e_secret") {
            return Err(format!("read back {stored:?}"));
        }
        vault.clear_statscc_key().map_err(|e| e.to_string())?;
        vault.clear_statscc_key().map_err(|e| format!("second delete: {e}"))?;
        match vault.statscc_key().map_err(|e| e.to_string())? {
            None => Ok(()),
            Some(left) => Err(format!("still there after delete: {left}")),
        }
    };
    match check() {
        Ok(()) => {
            println!("credential round trip ok");
            0
        }
        Err(error) => {
            println!("credential round trip failed: {error}");
            6
        }
    }
}

fn multiexe_fix(game_dir: &str, local_app_data: &str) -> i32 {
    let dirs = vec![std::path::PathBuf::from(game_dir)];
    let local = std::path::PathBuf::from(local_app_data);
    let targets = multiexe::targets(&dirs, &local);
    println!("targets: {targets:?}");
    let outcome = multiexe::fix(&targets, &multiexe::SystemUnlocker, &|line| println!("  {line}"));
    println!("{}", multiexe::summary(&outcome, &[]));
    let folders_gone = targets.iter().all(|t| match t {
        multiexe::Target::Folder(p) => !p.exists(),
        multiexe::Target::Contents(p) => {
            p.is_dir() && std::fs::read_dir(p).map(|mut r| r.next().is_none()).unwrap_or(false)
        }
    });
    println!("reset complete: {folders_gone}");
    if outcome.failed.is_empty() && folders_gone && targets.len() == 2 { 0 } else { 7 }
}
