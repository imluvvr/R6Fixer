//! Fixing the `multiexe` launch error.
//!
//! Siege stages a per-account copy of its executable in `<game folder>\multiexe` (QuickBoot / QB
//! Anti-Cheat), and keeps ini files under `%LOCALAPPDATA%\Ubisoft` that point at the right staged
//! copy. A stale copy, or those ini files disagreeing with it, stops the next launch with errors
//! such as 49666 ("move the current executable before staging"). The game recreates all of it on its
//! next start, so the fix is a flat reset: stop the game, clear whatever is locking things, delete
//! the game's `multiexe` folder and empty the local `Ubisoft` folder (the separate `Ubisoft Game
//! Launcher` folder is left alone).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use super::run::run_default;
use crate::Log;

pub const FOLDER: &str = "multiexe";

/// Processes of the game itself, closed before deleting (a stuck one from a failed launch is a
/// common thing holding the folder).
pub const GAME_PROCESSES: [&str; 3] = ["RainbowSix.exe", "RainbowSix_Vulkan.exe", "RainbowSix_BE.exe"];
/// Programs that may hold files in the game folder. They are not closed for you (that would log
/// you out or interrupt a download); they are named if the folder still cannot be deleted.
pub const LAUNCHER_PROCESSES: [&str; 6] =
    ["UbisoftConnect.exe", "upc.exe", "UplayWebCore.exe", "UbisoftGameLauncher.exe", "steam.exe", "steamwebhelper.exe"];

const RETRY_DELAY: Duration = Duration::from_millis(400);

/// What gets reset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Delete this folder (a game's `multiexe`).
    Folder(PathBuf),
    /// Delete everything inside this folder, keeping the folder (`%LOCALAPPDATA%\Ubisoft`).
    Contents(PathBuf),
}

impl Target {
    pub fn path(&self) -> &Path {
        match self {
            Target::Folder(p) | Target::Contents(p) => p,
        }
    }
}

/// `%LOCALAPPDATA%\Ubisoft`: holds `r6s` (the ini files that name the staged executable) and the
/// Rainbow Six shader cache. Not `Ubisoft Game Launcher`, which is a different folder.
pub fn ubisoft_local_dir(local_app_data: &Path) -> PathBuf {
    local_app_data.join("Ubisoft")
}

/// Names of the entries directly inside the local Ubisoft folder, sorted, for telling the user
/// what is about to be removed.
pub fn local_entries(local_app_data: &Path) -> Vec<String> {
    let Ok(read) = fs::read_dir(ubisoft_local_dir(local_app_data)) else { return Vec::new() };
    let mut names: Vec<String> = read.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// The `multiexe` folders that exist inside the given game folders, plus the local Ubisoft folder
/// if it has anything in it.
pub fn targets(game_dirs: &[PathBuf], local_app_data: &Path) -> Vec<Target> {
    let mut targets: Vec<Target> = game_dirs
        .iter()
        .map(|dir| dir.join(FOLDER))
        .filter(|path| fs::symlink_metadata(path).is_ok())
        .map(Target::Folder)
        .collect();
    if !local_entries(local_app_data).is_empty() {
        targets.push(Target::Contents(ubisoft_local_dir(local_app_data)));
    }
    targets
}

/// Something that can lift the restrictions on a path so it can be deleted.
pub trait Unlocker {
    fn unlock(&self, path: &Path, log: Log);
    /// Last resort for something that still will not delete: Windows' own delete.
    fn force_remove(&self, _path: &Path, _log: Log) {}
}

/// Clears read-only/system/hidden attributes, takes ownership, resets the ACLs and gives
/// Administrators full control, recursively. Each step is best effort; the delete that follows is
/// the judge of whether it worked.
pub struct SystemUnlocker;

/// The commands [`SystemUnlocker`] runs for `path`, as `(program, args)`.
pub fn unlock_commands(path: &Path) -> Vec<(&'static str, Vec<String>)> {
    let p = path.to_string_lossy().into_owned();
    let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let with_path = |before: &[&str], after: &[&str]| {
        let mut v = args(before);
        v.push(p.clone());
        v.extend(args(after));
        v
    };
    // `attrib` treats a folder name as just that folder; the contents need a wildcard.
    let contents = format!("{}\\*", p.trim_end_matches(['\\', '/']));
    vec![
        ("attrib", args(&["-R", "-S", "-H", &contents, "/S", "/D"])),
        ("attrib", with_path(&["-R", "-S", "-H"], &["/D"])),
        ("takeown", with_path(&["/F"], &["/R", "/D", "Y"])),
        ("icacls", with_path(&[], &["/reset", "/T", "/C", "/Q"])),
        // *S-1-5-32-544 is the Administrators group in every language.
        ("icacls", with_path(&[], &["/grant", "*S-1-5-32-544:(OI)(CI)F", "/T", "/C", "/Q"])),
    ]
}

/// The command for [`Unlocker::force_remove`]: Windows' own recursive delete, which copes with cases
/// the Rust one does not.
pub fn force_remove_command(path: &Path, is_dir: bool) -> (&'static str, Vec<String>) {
    let p = path.to_string_lossy().into_owned();
    let words: &[&str] = if is_dir { &["/C", "rd", "/s", "/q"] } else { &["/C", "del", "/f", "/q"] };
    let mut args: Vec<String> = words.iter().map(|w| w.to_string()).collect();
    args.push(p);
    ("cmd", args)
}

impl Unlocker for SystemUnlocker {
    fn unlock(&self, path: &Path, log: Log) {
        for (program, args) in unlock_commands(path) {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let (ok, output) = run_default(program, &args);
            if !ok {
                log(&format!("{program} did not fully succeed: {}", output.lines().next().unwrap_or("no output")));
            }
        }
    }

    fn force_remove(&self, path: &Path, log: Log) {
        let is_dir = fs::symlink_metadata(path).map(|m| m.is_dir()).unwrap_or(false);
        let (program, args) = force_remove_command(path, is_dir);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let (ok, output) = run_default(program, &args);
        if !ok {
            log(&format!("{program} did not fully succeed: {}", output.lines().next().unwrap_or("no output")));
        }
    }
}

/// Close the game's own processes. Returns the ones that were running.
pub fn stop_game(log: Log) -> Vec<&'static str> {
    let mut stopped = Vec::new();
    for name in GAME_PROCESSES {
        // taskkill exits non-zero when the process is not running, which is the usual case.
        if run_default("taskkill", &["/F", "/IM", name]).0 {
            log(&format!("Closed {name}"));
            stopped.push(name);
        }
    }
    stopped
}

/// Names from `names` that appear in `tasklist /FO CSV /NH` output.
pub fn parse_running(tasklist_csv: &str, names: &[&'static str]) -> Vec<&'static str> {
    let lower = tasklist_csv.to_lowercase();
    names.iter().copied().filter(|n| lower.contains(&format!("\"{}\"", n.to_lowercase()))).collect()
}

/// Launchers currently running that may be holding files in the game folder.
pub fn running_launchers() -> Vec<&'static str> {
    let (ok, output) = run_default("tasklist", &["/FO", "CSV", "/NH"]);
    if ok { parse_running(&output, &LAUNCHER_PROCESSES) } else { Vec::new() }
}

/// Delete a folder or file. Already gone counts as deleted (an unlock step may have done it).
fn delete(path: &Path) -> io::Result<()> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let result = if meta.is_dir() {
        fs::remove_dir_all(path)
    } else {
        // A read-only file cannot be deleted on Windows until the attribute is cleared.
        let mut permissions = meta.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        let _ = fs::set_permissions(path, permissions);
        fs::remove_file(path)
    };
    match result {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Delete `path` (a file or folder); if that fails, unlock it and try again, then fall back to
/// Windows' own delete.
pub fn remove(path: &Path, unlocker: &dyn Unlocker, log: Log) -> Result<(), String> {
    let Err(first) = delete(path) else { return Ok(()) };
    log(&format!("{} is locked ({first}); unlocking it", path.display()));
    unlocker.unlock(path, log);
    if delete(path).is_ok() {
        return Ok(());
    }
    // Whatever held it may need a moment to let go.
    thread::sleep(RETRY_DELAY);
    if delete(path).is_ok() {
        return Ok(());
    }
    unlocker.force_remove(path, log);
    delete(path).map_err(|e| e.to_string())
}

/// Delete everything inside `dir`, keeping `dir`. Returns the entries that could not be deleted.
fn clear_contents(dir: &Path, unlocker: &dyn Unlocker, log: Log) -> Vec<(PathBuf, String)> {
    let Ok(read) = fs::read_dir(dir) else { return Vec::new() };
    let mut failed = Vec::new();
    let mut cleared = 0usize;
    for entry in read.flatten() {
        match remove(&entry.path(), unlocker, log) {
            Ok(()) => cleared += 1,
            Err(reason) => failed.push((entry.path(), reason)),
        }
    }
    log(&format!("Cleared {cleared} item(s) from {}", dir.display()));
    failed
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub removed: Vec<PathBuf>,
    pub failed: Vec<(PathBuf, String)>,
}

pub fn fix(targets: &[Target], unlocker: &dyn Unlocker, log: Log) -> Outcome {
    let mut outcome = Outcome::default();
    for target in targets {
        let failures = match target {
            Target::Folder(path) => match remove(path, unlocker, log) {
                Ok(()) => {
                    log(&format!("Deleted {}", path.display()));
                    Vec::new()
                }
                Err(reason) => vec![(path.clone(), reason)],
            },
            Target::Contents(path) => clear_contents(path, unlocker, log),
        };
        if failures.is_empty() {
            outcome.removed.push(target.path().to_path_buf());
        } else {
            outcome.failed.extend(failures);
        }
    }
    outcome
}

/// One line for the log. `blockers` names launchers still running, to suggest closing them.
pub fn summary(outcome: &Outcome, blockers: &[&str]) -> String {
    if let Some((path, reason)) = outcome.failed.first() {
        let hint =
            if blockers.is_empty() { String::new() } else { format!(" Close {} and try again.", blockers.join(", ")) };
        return format!(
            "Could not delete {} ({reason}); {} location(s) reset, {} item(s) left.{hint}",
            path.display(),
            outcome.removed.len(),
            outcome.failed.len()
        );
    }
    format!("Reset {} location(s). Start the game again; it recreates what it needs.", outcome.removed.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoUnlock;
    impl Unlocker for NoUnlock {
        fn unlock(&self, _: &Path, _: Log) {}
    }

    fn quiet(_: &str) {}

    fn touch(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"x").unwrap();
    }

    fn make_multiexe(game: &Path) -> PathBuf {
        let dir = game.join(FOLDER);
        touch(&dir.join("RainbowSix.exe"));
        touch(&dir.join("nested").join("x.bin"));
        dir
    }

    /// A fake `%LOCALAPPDATA%` with the local Ubisoft folder filled in, next to a launcher folder
    /// that must survive.
    fn make_local_app_data(root: &Path) -> PathBuf {
        let local = root.join("Local");
        touch(&local.join("Ubisoft").join("r6s").join("R6Status.ini"));
        touch(&local.join("Ubisoft").join("r6s").join("multiexe").join("RainbowSix.exe"));
        touch(&local.join("Ubisoft").join("Rainbow Six - Siege").join("cache.bin"));
        touch(&local.join("Ubisoft").join("loose.txt"));
        touch(&local.join("Ubisoft Game Launcher").join("cache").join("keep.me"));
        local
    }

    #[test]
    fn targets_are_the_game_multiexe_folders_and_the_local_ubisoft_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let (with, without) = (tmp.path().join("a"), tmp.path().join("b"));
        fs::create_dir_all(&without).unwrap();
        make_multiexe(&with);
        let local = make_local_app_data(tmp.path());
        assert_eq!(
            targets(&[with.clone(), without.clone()], &local),
            [Target::Folder(with.join(FOLDER)), Target::Contents(local.join("Ubisoft"))]
        );
        // Nothing to reset: no multiexe folder, and an empty or missing local Ubisoft folder.
        let empty_local = tmp.path().join("EmptyLocal");
        fs::create_dir_all(empty_local.join("Ubisoft")).unwrap();
        assert!(targets(&[without], &empty_local).is_empty());
        assert!(targets(&[], &tmp.path().join("nowhere")).is_empty());
    }

    #[test]
    fn lists_what_is_in_the_local_ubisoft_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let local = make_local_app_data(tmp.path());
        assert_eq!(local_entries(&local), ["Rainbow Six - Siege", "loose.txt", "r6s"]);
    }

    #[test]
    fn deletes_the_game_folder_and_empties_the_local_folder_but_nothing_else() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        let multiexe = make_multiexe(&game);
        touch(&game.join("RainbowSix.exe"));
        let local = make_local_app_data(tmp.path());
        let found = targets(std::slice::from_ref(&game), &local);

        let lines = std::cell::RefCell::new(Vec::<String>::new());
        let outcome = fix(&found, &NoUnlock, &|l: &str| lines.borrow_mut().push(l.to_string()));

        assert_eq!(outcome.removed, [multiexe.clone(), local.join("Ubisoft")]);
        assert!(outcome.failed.is_empty());
        assert!(!multiexe.exists(), "the game's multiexe folder is gone");
        assert!(game.join("RainbowSix.exe").exists(), "the game itself is untouched");
        assert!(local.join("Ubisoft").is_dir(), "the Ubisoft folder itself stays");
        assert_eq!(fs::read_dir(local.join("Ubisoft")).unwrap().count(), 0, "but it is empty: a flat reset");
        assert!(
            local.join("Ubisoft Game Launcher").join("cache").join("keep.me").exists(),
            "the launcher folder stays"
        );
        assert!(lines.borrow().iter().any(|l| l.starts_with("Cleared 3 item(s)")));
        assert!(summary(&outcome, &[]).starts_with("Reset 2 location(s)"));
    }

    #[test]
    fn a_plain_file_named_multiexe_is_removed_too() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join(FOLDER);
        fs::write(&file, b"x").unwrap();
        assert!(remove(&file, &NoUnlock, &quiet).is_ok());
        assert!(!file.exists());
    }

    #[cfg(unix)]
    mod locked {
        use std::cell::Cell;
        use std::os::unix::fs::PermissionsExt;

        use super::*;

        /// A folder that cannot be emptied (no write permission), standing in for Windows ACLs or
        /// read-only attributes. Skipped when running as root, who ignores permissions.
        fn lock(dir: &Path) {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o500)).unwrap();
        }

        fn unlock(dir: &Path) {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
        }

        fn running_as_root() -> bool {
            let probe = tempfile::tempdir().unwrap();
            lock(probe.path());
            let writable = fs::write(probe.path().join("x"), b"x").is_ok();
            unlock(probe.path());
            writable
        }

        struct Chmod {
            calls: Cell<u32>,
        }
        impl Unlocker for Chmod {
            fn unlock(&self, path: &Path, _: Log) {
                self.calls.set(self.calls.get() + 1);
                unlock(path);
            }
        }

        #[test]
        fn a_locked_folder_is_unlocked_then_deleted() {
            if running_as_root() {
                return;
            }
            let tmp = tempfile::tempdir().unwrap();
            let dir = make_multiexe(tmp.path());
            lock(&dir);
            let unlocker = Chmod { calls: Cell::new(0) };
            let lines = std::cell::RefCell::new(Vec::<String>::new());
            let outcome =
                fix(&[Target::Folder(dir.clone())], &unlocker, &|l: &str| lines.borrow_mut().push(l.to_string()));
            assert_eq!(outcome.removed, std::slice::from_ref(&dir));
            assert_eq!(unlocker.calls.get(), 1, "unlocked exactly once");
            assert!(!dir.exists());
            assert!(lines.borrow().iter().any(|l| l.contains("is locked")));
        }

        #[test]
        fn a_locked_entry_inside_the_local_folder_is_unlocked_and_the_rest_still_cleared() {
            if running_as_root() {
                return;
            }
            let tmp = tempfile::tempdir().unwrap();
            let local = make_local_app_data(tmp.path());
            lock(&local.join("Ubisoft").join("r6s"));
            let unlocker = Chmod { calls: Cell::new(0) };
            let outcome = fix(&[Target::Contents(local.join("Ubisoft"))], &unlocker, &quiet);
            assert!(outcome.failed.is_empty(), "{outcome:?}");
            assert_eq!(unlocker.calls.get(), 1, "only the locked entry needed unlocking");
            assert_eq!(fs::read_dir(local.join("Ubisoft")).unwrap().count(), 0);
        }

        #[test]
        fn what_stays_locked_is_reported_and_the_rest_is_still_done() {
            if running_as_root() {
                return;
            }
            let tmp = tempfile::tempdir().unwrap();
            let (locked, fine) = (make_multiexe(&tmp.path().join("a")), make_multiexe(&tmp.path().join("b")));
            lock(&locked);
            let outcome = fix(&[Target::Folder(locked.clone()), Target::Folder(fine.clone())], &NoUnlock, &quiet);
            assert_eq!(outcome.removed, [fine], "one failure does not stop the others");
            assert_eq!(outcome.failed.len(), 1);
            assert!(locked.exists());
            let line = summary(&outcome, &["UbisoftConnect.exe"]);
            assert!(
                line.contains("1 location(s) reset, 1 item(s) left") && line.contains("Close UbisoftConnect.exe"),
                "{line}"
            );
            unlock(&locked);
        }
    }

    #[test]
    fn unlock_steps_cover_attributes_ownership_and_permissions_recursively() {
        let commands = unlock_commands(Path::new(r"C:\Games\Siege\multiexe"));
        let programs: Vec<_> = commands.iter().map(|(p, _)| *p).collect();
        assert_eq!(programs, ["attrib", "attrib", "takeown", "icacls", "icacls"]);
        // Attributes: once for everything inside (wildcard + /S), once for the folder itself.
        assert!(commands[0].1.contains(&r"C:\Games\Siege\multiexe\*".to_string()));
        assert!(commands[0].1.contains(&"/S".to_string()) && commands[0].1.contains(&"-R".to_string()));
        assert!(commands[1].1.contains(&r"C:\Games\Siege\multiexe".to_string()));
        for (_, args) in &commands[2..] {
            assert!(args.iter().any(|a| a == r"C:\Games\Siege\multiexe"), "{args:?}");
        }
        assert!(commands[2].1.contains(&"/R".to_string()));
        assert!(commands[3].1.contains(&"/reset".to_string()) && commands[3].1.contains(&"/T".to_string()));
        assert!(commands[4].1.contains(&"*S-1-5-32-544:(OI)(CI)F".to_string()), "Administrators by SID");
    }

    #[test]
    fn the_last_resort_uses_windows_own_delete() {
        let dir = force_remove_command(Path::new(r"C:\x\r6s"), true);
        assert_eq!(dir, ("cmd", ["/C", "rd", "/s", "/q", r"C:\x\r6s"].map(String::from).to_vec()));
        let file = force_remove_command(Path::new(r"C:\x\a.ini"), false);
        assert_eq!(file, ("cmd", ["/C", "del", "/f", "/q", r"C:\x\a.ini"].map(String::from).to_vec()));
    }

    #[test]
    fn recognizes_running_programs_in_tasklist_output() {
        let csv = "\"System\",\"4\",\"Services\",\"0\",\"1,000 K\"\r\n\"UbisoftConnect.exe\",\"812\",\"Console\",\"1\",\"90,000 K\"\r\n\"steamwebhelper.exe\",\"9\",\"Console\",\"1\",\"5 K\"\r\n";
        assert_eq!(parse_running(csv, &LAUNCHER_PROCESSES), ["UbisoftConnect.exe", "steamwebhelper.exe"]);
        assert!(parse_running("", &LAUNCHER_PROCESSES).is_empty());
    }
}
