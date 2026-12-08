//! Finding Rainbow Six Siege installs: default Ubisoft Connect / Steam folders, custom install
//! locations recorded by Ubisoft Connect (registry) and Steam (extra libraries), and any folder the
//! user points us at.

use std::fs;
use std::path::{Path, PathBuf};

use crate::paths::Locations;

pub const EXECUTABLES: [&str; 2] = ["rainbowsix.exe", "rainbowsix_vulkan.exe"];
#[cfg(windows)]
const SIEGE_FOLDER: &str = "Tom Clancy's Rainbow Six Siege";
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

fn is_game_exe(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|n| EXECUTABLES.contains(&n.to_lowercase().as_str()))
}

fn walk(dir: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(read) = fs::read_dir(dir) else { return };
    for entry in read.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            // `multiexe` holds a staged copy of the game exe; that is not an install folder.
            let staging = path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case("multiexe"));
            if depth < MAX_DEPTH && !staging {
                walk(&path, depth + 1, found);
            }
        } else if is_game_exe(&path) {
            found.push(path);
        }
    }
}

/// `InstallDir` values from `reg query ... /s /v InstallDir` output, e.g.
/// `    InstallDir    REG_SZ    C:\Games\Tom Clancy's Rainbow Six Siege\`.
pub fn parse_ubisoft_install_dirs(reg_output: &str) -> Vec<PathBuf> {
    reg_output
        .lines()
        .filter_map(|line| {
            let (name, value) = line.split_once("REG_SZ")?;
            (name.trim() == "InstallDir").then(|| PathBuf::from(value.trim().trim_end_matches(['\\', '/'])))
        })
        .filter(|p| !p.as_os_str().is_empty())
        .collect()
}

/// The `"path"` entries of Steam's `libraryfolders.vdf` (backslashes are escaped in the file).
pub fn parse_steam_library_paths(vdf: &str) -> Vec<PathBuf> {
    vdf.lines()
        .filter_map(|line| {
            let line = line.trim();
            line.starts_with("\"path\"").then_some(())?;
            let value = line.split('"').nth(3)?;
            Some(PathBuf::from(value.replace("\\\\", "\\")))
        })
        .collect()
}

#[cfg(windows)]
fn registry_value_lines(args: &[&str]) -> String {
    let (_, output) = super::run::run_default("reg", args);
    output
}

/// Folders Ubisoft Connect and Steam know about, beyond the default locations.
#[cfg(windows)]
fn launcher_dirs() -> Vec<PathBuf> {
    let mut dirs = parse_ubisoft_install_dirs(&registry_value_lines(&[
        "query",
        r"HKLM\SOFTWARE\WOW6432Node\Ubisoft\Launcher\Installs",
        "/s",
        "/v",
        "InstallDir",
    ]));

    let steam_root =
        registry_value_lines(&["query", r"HKCU\Software\Valve\Steam", "/v", "SteamPath"]).lines().find_map(|line| {
            line.split_once("REG_SZ").filter(|(n, _)| n.trim() == "SteamPath").map(|(_, v)| v.trim().to_string())
        });
    if let Some(root) = steam_root {
        let root = PathBuf::from(root);
        let vdf = fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf")).unwrap_or_default();
        let libraries = std::iter::once(root).chain(parse_steam_library_paths(&vdf));
        dirs.extend(libraries.map(|lib| lib.join("steamapps").join("common").join(SIEGE_FOLDER)));
    }
    dirs
}

#[cfg(not(windows))]
fn launcher_dirs() -> Vec<PathBuf> {
    Vec::new()
}

/// Every game executable found, sorted and de-duplicated. `extra` are folders the user added
/// (a game folder or a library holding it).
pub fn executables(loc: &Locations, extra: &[PathBuf]) -> Vec<PathBuf> {
    executables_from(loc, &launcher_dirs(), extra)
}

fn executables_from(loc: &Locations, launcher_dirs: &[PathBuf], extra: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for root in search_roots(loc).iter().chain(launcher_dirs).chain(extra) {
        walk(root, 1, &mut found);
    }
    found.sort();
    found.dedup();
    found
}

/// The folders that contain a game executable: what the game considers its install directory.
pub fn game_dirs(loc: &Locations, extra: &[PathBuf]) -> Vec<PathBuf> {
    dirs_of(&executables(loc, extra))
}

fn dirs_of(executables: &[PathBuf]) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = executables.iter().filter_map(|e| e.parent().map(Path::to_path_buf)).collect();
    dirs.sort();
    dirs.dedup();
    dirs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn locations(root: &Path) -> Locations {
        Locations {
            documents: root.join("d"),
            local_app_data: root.join("l"),
            program_data: root.join("pd"),
            program_files: root.join("pf"),
            program_files_x86: root.join("pf86"),
        }
    }

    fn touch(path: PathBuf) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"x").unwrap();
    }

    #[test]
    fn finds_game_executables_in_launcher_and_steam_libraries() {
        let tmp = tempfile::tempdir().unwrap();
        let loc = locations(tmp.path());
        let ubisoft = loc.program_files_x86.join("Ubisoft/Ubisoft Game Launcher/games/Tom Clancy's Rainbow Six Siege");
        let steam = loc.program_files_x86.join("Steam/steamapps/common/Tom Clancy's Rainbow Six Siege");
        touch(ubisoft.join("RainbowSix.exe"));
        touch(ubisoft.join("RainbowSix_Vulkan.exe"));
        touch(ubisoft.join("RainbowSix_BE.exe")); // BattlEye launcher: not ours
        touch(steam.join("RainbowSix.exe"));
        touch(loc.program_files.join("Steam/steamapps/common/Other Game/game.exe"));

        assert_eq!(executables_from(&loc, &[], &[]).len(), 3);
        assert_eq!(dirs_of(&executables_from(&loc, &[], &[])), [steam, ubisoft]);
    }

    #[test]
    fn the_staged_copy_inside_multiexe_is_not_a_game_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let loc = locations(tmp.path());
        let game = tmp.path().join("G/Siege");
        touch(game.join("RainbowSix.exe"));
        touch(game.join("multiexe").join("RainbowSix.exe"));
        let found = executables_from(&loc, &[], std::slice::from_ref(&game.parent().unwrap().to_path_buf()));
        assert_eq!(found, [game.join("RainbowSix.exe")]);
    }

    #[test]
    fn custom_install_locations_are_found_through_launcher_dirs_and_user_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let loc = locations(tmp.path());
        let registry_game = tmp.path().join("D/Games/Siege");
        let user_game = tmp.path().join("E/R6");
        touch(registry_game.join("RainbowSix.exe"));
        touch(user_game.join("RainbowSix.exe"));

        let found =
            dirs_of(&executables_from(&loc, std::slice::from_ref(&registry_game), std::slice::from_ref(&user_game)));
        assert_eq!(found, [registry_game, user_game]);
    }

    #[test]
    fn reads_ubisoft_install_dirs_from_reg_output() {
        let out = "\r\nHKEY_LOCAL_MACHINE\\SOFTWARE\\WOW6432Node\\Ubisoft\\Launcher\\Installs\\635\r\n    \
InstallDir    REG_SZ    D:\\Games\\Tom Clancy's Rainbow Six Siege\\\r\n\r\nHKEY_LOCAL_MACHINE\\...\\Installs\\1234\r\n    InstallDir    REG_SZ    C:\\Other Game/\r\n    Other    REG_SZ    nope\r\n";
        assert_eq!(
            parse_ubisoft_install_dirs(out),
            [PathBuf::from(r"D:\Games\Tom Clancy's Rainbow Six Siege"), PathBuf::from(r"C:\Other Game")]
        );
    }

    #[test]
    fn reads_steam_library_paths_from_the_vdf() {
        let vdf = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"C:\\\\Program Files (x86)\\\\Steam\"\n\t\t\"label\"\t\t\"\"\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\SteamLibrary\"\n\t}\n}\n";
        assert_eq!(
            parse_steam_library_paths(vdf),
            [PathBuf::from(r"C:\Program Files (x86)\Steam"), PathBuf::from(r"D:\SteamLibrary")]
        );
    }
}
