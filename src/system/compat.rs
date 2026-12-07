//! Disabling fullscreen optimizations for the Rainbow Six executables.

use std::fs;
use std::path::{Path, PathBuf};

use super::run::run_default;
use crate::Log;
use crate::paths::Locations;

const LAYERS_KEY: &str = r"HKCU\Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers";
const FLAGS: &str = "~ DISABLEDXMAXIMIZEDWINDOWEDMODE HIGHDPIAWARE";
const EXECUTABLES: [&str; 2] = ["rainbowsix.exe", "rainbowsix_vulkan.exe"];
/// Launcher/Steam library folders put the game at depth 2; the cap keeps a Steam library full
/// of other games from being walked end to end.
const MAX_DEPTH: usize = 4;

fn search_roots(loc: &Locations) -> Vec<PathBuf> {
    let ubisoft = |base: &Path| base.join("Ubisoft").join("Ubisoft Game Launcher").join("games");
    let steam = |base: &Path| base.join("Steam").join("steamapps").join("common");
    vec![
        ubisoft(&loc.program_files_x86),
        ubisoft(&loc.program_files),
        steam(&loc.program_files_x86),
        steam(&loc.program_files),
    ]
}

fn walk(dir: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(read) = fs::read_dir(dir) else { return };
    for entry in read.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            if depth < MAX_DEPTH {
                walk(&path, depth + 1, found);
            }
        } else if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| EXECUTABLES.contains(&n.to_lowercase().as_str()))
        {
            found.push(path);
        }
    }
}

pub fn find_r6_executables(loc: &Locations) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for root in search_roots(loc) {
        walk(&root, 1, &mut found);
    }
    found.sort();
    found.dedup();
    found
}

pub fn disable_fullscreen_optimizations(loc: &Locations, log: Log) -> String {
    let executables = find_r6_executables(loc);
    if executables.is_empty() {
        return "No RainbowSix executable was found in common launcher directories".into();
    }
    let mut applied = 0;
    for exe in &executables {
        let exe_text = exe.to_string_lossy();
        let (ok, output) = run_default("reg", &["add", LAYERS_KEY, "/v", &exe_text, "/t", "REG_SZ", "/d", FLAGS, "/f"]);
        applied += usize::from(ok);
        if !output.is_empty() {
            log(&output);
        }
    }
    format!("Applied fullscreen optimization flags to {applied}/{} executable(s)", executables.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_game_executables_in_launcher_and_steam_libraries() {
        let tmp = tempfile::tempdir().unwrap();
        let loc = Locations {
            documents: tmp.path().join("d"),
            local_app_data: tmp.path().join("l"),
            program_data: tmp.path().join("pd"),
            program_files: tmp.path().join("pf"),
            program_files_x86: tmp.path().join("pf86"),
        };
        let touch = |p: PathBuf| {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, b"x").unwrap();
        };
        let ubisoft = loc.program_files_x86.join("Ubisoft/Ubisoft Game Launcher/games/Tom Clancy's Rainbow Six Siege");
        let steam = loc.program_files_x86.join("Steam/steamapps/common/Tom Clancy's Rainbow Six Siege");
        touch(ubisoft.join("RainbowSix.exe"));
        touch(ubisoft.join("RainbowSix_Vulkan.exe"));
        touch(ubisoft.join("RainbowSix_BE.exe")); // BattlEye launcher: not ours
        touch(steam.join("RainbowSix.exe"));
        touch(loc.program_files.join("Steam/steamapps/common/Other Game/game.exe"));

        assert_eq!(find_r6_executables(&loc).len(), 3);
    }
}
