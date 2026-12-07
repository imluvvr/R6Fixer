//! Discovering Ubisoft profile IDs on this machine and removing their local data.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::paths::Locations;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    /// Each profile is a sub-folder named after its ID.
    Dir,
    /// Each profile is a file whose name (or stem) is its ID.
    File,
}

#[derive(Debug, Clone)]
pub struct IdSource {
    pub label: &'static str,
    pub path: PathBuf,
    pub kind: SourceKind,
    /// Literal prefix stripped from names before parsing (the statistics cache uses `gear`).
    pub trim_prefix: &'static str,
}

pub fn sources(loc: &Locations) -> Vec<IdSource> {
    let launcher = loc.ubisoft_launcher_local();
    let launcher_data = loc.ubisoft_launcher_program_data();
    let src = |label, path, kind, trim_prefix| IdSource { label, path, kind, trim_prefix };
    vec![
        src("Documents profile folders", loc.r6_documents(), SourceKind::Dir, ""),
        src("Ubisoft launcher spool", launcher.join("spool"), SourceKind::Dir, ""),
        src("Ubisoft cache club", launcher.join("cache").join("club"), SourceKind::File, ""),
        src("Ubisoft cache ownership", launcher.join("cache").join("ownership"), SourceKind::File, ""),
        src("Ubisoft cache settings", launcher.join("cache").join("settings"), SourceKind::File, ""),
        src(
            "Ubisoft savegames",
            loc.program_files_x86.join("Ubisoft").join("Ubisoft Game Launcher").join("savegames"),
            SourceKind::Dir,
            "",
        ),
        src("Ubisoft statistics cache", launcher_data.join("cache").join("statistics"), SourceKind::File, "gear"),
        src("Ubisoft game stats cache", launcher_data.join("cache").join("game_stats"), SourceKind::File, ""),
    ]
}

/// `8-4-4-4-12` hex digits.
pub fn is_profile_id(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 36
        && b.iter().enumerate().all(
            |(i, &c)| {
                if matches!(i, 8 | 13 | 18 | 23) { c == b'-' } else { c.is_ascii_hexdigit() }
            },
        )
}

pub fn normalize_candidate(raw: &str, trim_prefix: &str) -> Option<String> {
    let mut candidate = raw.trim();
    if !trim_prefix.is_empty()
        && let Some(head) = candidate.get(..trim_prefix.len())
        && head.eq_ignore_ascii_case(trim_prefix)
    {
        candidate = &candidate[trim_prefix.len()..];
    }
    is_profile_id(candidate).then(|| candidate.to_string())
}

/// IDs a file or folder name could encode: the whole name, or the name without its extension.
pub fn ids_from_name(name: &str, trim_prefix: &str) -> BTreeSet<String> {
    let stem = Path::new(name).file_stem().and_then(|s| s.to_str()).unwrap_or(name);
    [name, stem].into_iter().filter_map(|raw| normalize_candidate(raw, trim_prefix)).collect()
}

fn child_entries(dir: &Path) -> Vec<(String, bool)> {
    let Ok(read) = fs::read_dir(dir) else {
        return Vec::new();
    };
    read.flatten()
        .filter_map(|entry| {
            let is_dir = entry.file_type().ok()?.is_dir();
            Some((entry.file_name().to_string_lossy().into_owned(), is_dir))
        })
        .collect()
}

/// Every profile ID found, with the places it was found in.
pub fn discover(loc: &Locations) -> BTreeMap<String, Vec<String>> {
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for source in sources(loc) {
        for (name, is_dir) in child_entries(&source.path) {
            let wanted = match source.kind {
                SourceKind::Dir => is_dir,
                SourceKind::File => !is_dir,
            };
            if !wanted {
                continue;
            }
            for id in ids_from_name(&name, source.trim_prefix) {
                found.entry(id).or_default().push(format!("{}: {}", source.label, name));
            }
        }
    }
    found
}

#[derive(Debug, Default)]
pub struct CleanupReport {
    pub removed: Vec<PathBuf>,
    pub skipped: Vec<PathBuf>,
}

/// Delete every folder and file that belongs to `user_id` in the known sources.
pub fn cleanup(loc: &Locations, user_id: &str) -> CleanupReport {
    let mut report = CleanupReport::default();
    let mut record = |path: PathBuf, result: std::io::Result<()>| match result {
        Ok(()) => report.removed.push(path),
        Err(_) => report.skipped.push(path),
    };

    for source in sources(loc) {
        match source.kind {
            SourceKind::Dir => {
                let target = source.path.join(user_id);
                if target.is_dir() {
                    let result = fs::remove_dir_all(&target);
                    record(target, result);
                }
            }
            SourceKind::File => {
                for (name, is_dir) in child_entries(&source.path) {
                    if !is_dir && ids_from_name(&name, source.trim_prefix).contains(user_id) {
                        let target = source.path.join(&name);
                        let result = fs::remove_file(&target);
                        record(target, result);
                    }
                }
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID_A: &str = "d9eb42a0-9054-4b22-adff-978e70bfc9d4";
    const ID_B: &str = "49c2bf13-d7de-4833-8394-336cf6ef8e9d";

    fn locations(root: &Path) -> Locations {
        Locations {
            documents: root.join("Documents"),
            local_app_data: root.join("Local"),
            program_data: root.join("ProgramData"),
            program_files: root.join("PF"),
            program_files_x86: root.join("PF86"),
        }
    }

    fn touch(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"x").unwrap();
    }

    #[test]
    fn profile_id_shape() {
        assert!(is_profile_id(ID_A));
        assert!(is_profile_id(&ID_A.to_uppercase()));
        assert!(!is_profile_id("d9eb42a0-9054-4b22-adff-978e70bfc9d"));
        assert!(!is_profile_id("d9eb42a0_9054_4b22_adff_978e70bfc9d4"));
        assert!(!is_profile_id("g9eb42a0-9054-4b22-adff-978e70bfc9d4"));
    }

    #[test]
    fn names_with_extensions_and_prefixes() {
        assert!(ids_from_name(&format!("{ID_A}.dat"), "").contains(ID_A));
        assert!(ids_from_name(&format!("gear{ID_A}"), "gear").contains(ID_A));
        assert!(ids_from_name(&format!("GEAR{ID_A}"), "gear").contains(ID_A));
        assert!(ids_from_name(&format!("gear{ID_A}"), "").is_empty());
        assert!(ids_from_name("notes.txt", "").is_empty());
    }

    #[test]
    fn discover_and_cleanup_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let loc = locations(tmp.path());

        // ID_A: documents folder + a cache file. ID_B: only a stats-cache file with the prefix.
        touch(&loc.r6_documents().join(ID_A).join("GameSettings.ini"));
        touch(&loc.ubisoft_launcher_local().join("cache").join("club").join(ID_A));
        touch(&loc.ubisoft_launcher_program_data().join("cache").join("statistics").join(format!("gear{ID_B}")));
        // A file where a folder is expected, and a folder where a file is expected, are ignored.
        touch(&loc.r6_documents().join(ID_B));
        fs::create_dir_all(loc.ubisoft_launcher_local().join("cache").join("ownership").join(ID_B)).unwrap();

        let found = discover(&loc);
        assert_eq!(found.keys().map(String::as_str).collect::<Vec<_>>(), [ID_B, ID_A]);
        assert_eq!(found[ID_A].len(), 2);
        assert_eq!(found[ID_B].len(), 1);

        let report = cleanup(&loc, ID_A);
        assert_eq!(report.removed.len(), 2);
        assert!(report.skipped.is_empty());
        assert!(!loc.r6_documents().join(ID_A).exists());

        let after = discover(&loc);
        assert!(!after.contains_key(ID_A));
        assert!(after.contains_key(ID_B), "other profiles are untouched");
    }
}
