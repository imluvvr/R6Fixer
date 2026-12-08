//! Fixing the `multiexe` launch error.
//!
//! Siege stages a per-account copy of its executable in `<game folder>\multiexe` (QuickBoot / QB
//! Anti-Cheat). A copy left behind by another account, or a folder whose files are read-only,
//! owned by someone else, or held open by a stuck process, stops the next launch with errors such
//! as 49666 ("move the current executable before staging"). The game recreates the folder on its
//! next start, so the fix is to get rid of it: stop the game, clear whatever is locking the folder,
//! delete it.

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

/// The `multiexe` folders that exist inside the given game folders.
pub fn targets(game_dirs: &[PathBuf]) -> Vec<PathBuf> {
    game_dirs.iter().map(|dir| dir.join(FOLDER)).filter(|path| fs::symlink_metadata(path).is_ok()).collect()
}

/// Something that can lift the restrictions on a path so it can be deleted.
pub trait Unlocker {
    fn unlock(&self, path: &Path, log: Log);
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
        // Last resort: Windows' own recursive delete, which copes with cases the Rust one does not.
        ("cmd", with_path(&["/C", "rd", "/s", "/q"], &[])),
    ]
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

/// Delete `target`; if that fails, unlock it and try again.
pub fn remove(target: &Path, unlocker: &dyn Unlocker, log: Log) -> Result<(), String> {
    let Err(first) = delete(target) else { return Ok(()) };
    log(&format!("{} is locked ({first}); unlocking it", target.display()));
    unlocker.unlock(target, log);
    match delete(target) {
        Ok(()) => Ok(()),
        Err(_) => {
            // Whatever held it may need a moment to let go.
            thread::sleep(RETRY_DELAY);
            delete(target).map_err(|e| e.to_string())
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub removed: Vec<PathBuf>,
    pub failed: Vec<(PathBuf, String)>,
}

pub fn fix(targets: &[PathBuf], unlocker: &dyn Unlocker, log: Log) -> Outcome {
    let mut outcome = Outcome::default();
    for target in targets {
        match remove(target, unlocker, log) {
            Ok(()) => {
                log(&format!("Deleted {}", target.display()));
                outcome.removed.push(target.clone());
            }
            Err(reason) => outcome.failed.push((target.clone(), reason)),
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
            "Could not delete {} ({reason}); {} of {} folder(s) fixed.{hint}",
            path.display(),
            outcome.removed.len(),
            outcome.removed.len() + outcome.failed.len()
        );
    }
    format!("Deleted {} multiexe folder(s). Start the game again; it recreates the folder.", outcome.removed.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoUnlock;
    impl Unlocker for NoUnlock {
        fn unlock(&self, _: &Path, _: Log) {}
    }

    fn quiet(_: &str) {}

    fn make_multiexe(game: &Path) -> PathBuf {
        let dir = game.join(FOLDER);
        fs::create_dir_all(dir.join("nested")).unwrap();
        fs::write(dir.join("RainbowSix.exe"), b"staged copy").unwrap();
        fs::write(dir.join("nested").join("x.bin"), b"x").unwrap();
        dir
    }

    #[test]
    fn targets_are_only_the_multiexe_folders_that_exist() {
        let tmp = tempfile::tempdir().unwrap();
        let (with, without) = (tmp.path().join("a"), tmp.path().join("b"));
        fs::create_dir_all(&without).unwrap();
        make_multiexe(&with);
        assert_eq!(targets(&[with.clone(), without]), [with.join(FOLDER)]);
    }

    #[test]
    fn deletes_a_normal_folder_without_unlocking() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = make_multiexe(tmp.path());
        let outcome = fix(std::slice::from_ref(&dir), &NoUnlock, &quiet);
        assert_eq!(outcome, Outcome { removed: vec![dir.clone()], failed: vec![] });
        assert!(!dir.exists());
        assert!(summary(&outcome, &[]).starts_with("Deleted 1 multiexe folder"));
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

        fn running_as_root() -> bool {
            let probe = tempfile::tempdir().unwrap();
            fs::set_permissions(probe.path(), fs::Permissions::from_mode(0o500)).unwrap();
            let writable = fs::write(probe.path().join("x"), b"x").is_ok();
            fs::set_permissions(probe.path(), fs::Permissions::from_mode(0o700)).unwrap();
            writable
        }

        struct Chmod {
            calls: Cell<u32>,
        }
        impl Unlocker for Chmod {
            fn unlock(&self, path: &Path, _: Log) {
                self.calls.set(self.calls.get() + 1);
                fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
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
            let outcome = fix(std::slice::from_ref(&dir), &unlocker, &|l: &str| lines.borrow_mut().push(l.to_string()));
            assert_eq!(outcome.removed, std::slice::from_ref(&dir));
            assert_eq!(unlocker.calls.get(), 1, "unlocked exactly once");
            assert!(!dir.exists());
            assert!(lines.borrow().iter().any(|l| l.contains("is locked")));
        }

        #[test]
        fn a_folder_that_stays_locked_is_reported_not_hidden() {
            if running_as_root() {
                return;
            }
            let tmp = tempfile::tempdir().unwrap();
            let (locked, fine) = (make_multiexe(&tmp.path().join("a")), make_multiexe(&tmp.path().join("b")));
            lock(&locked);
            let outcome = fix(&[locked.clone(), fine.clone()], &NoUnlock, &quiet);
            assert_eq!(outcome.removed, [fine], "one failure does not stop the others");
            assert_eq!(outcome.failed.len(), 1);
            assert!(locked.exists());
            let line = summary(&outcome, &["UbisoftConnect.exe"]);
            assert!(line.contains("1 of 2 folder(s) fixed") && line.contains("Close UbisoftConnect.exe"), "{line}");
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
        }
    }

    #[test]
    fn unlock_steps_cover_attributes_ownership_and_permissions_recursively() {
        let commands = unlock_commands(Path::new(r"C:\Games\Siege\multiexe"));
        let programs: Vec<_> = commands.iter().map(|(p, _)| *p).collect();
        assert_eq!(programs, ["attrib", "attrib", "takeown", "icacls", "icacls", "cmd"]);
        // Attributes: once for everything inside (wildcard + /S), once for the folder itself.
        assert!(commands[0].1.contains(&r"C:\Games\Siege\multiexe\*".to_string()));
        assert!(commands[0].1.contains(&"/S".to_string()) && commands[0].1.contains(&"-R".to_string()));
        assert!(commands[1].1.contains(&r"C:\Games\Siege\multiexe".to_string()));
        for (_, args) in &commands[2..5] {
            assert!(args.iter().any(|a| a == r"C:\Games\Siege\multiexe"), "{args:?}");
        }
        assert!(commands[2].1.contains(&"/R".to_string()));
        assert!(commands[3].1.contains(&"/reset".to_string()) && commands[3].1.contains(&"/T".to_string()));
        assert!(commands[4].1.contains(&"*S-1-5-32-544:(OI)(CI)F".to_string()), "Administrators by SID");
        assert_eq!(commands[5].1, ["/C", "rd", "/s", "/q", r"C:\Games\Siege\multiexe"], "the last resort");
    }

    #[test]
    fn recognizes_running_programs_in_tasklist_output() {
        let csv = "\"System\",\"4\",\"Services\",\"0\",\"1,000 K\"\r\n\"UbisoftConnect.exe\",\"812\",\"Console\",\"1\",\"90,000 K\"\r\n\"steamwebhelper.exe\",\"9\",\"Console\",\"1\",\"5 K\"\r\n";
        assert_eq!(parse_running(csv, &LAUNCHER_PROCESSES), ["UbisoftConnect.exe", "steamwebhelper.exe"]);
        assert!(parse_running("", &LAUNCHER_PROCESSES).is_empty());
    }
}
