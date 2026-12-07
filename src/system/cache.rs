//! Deleting cache folders.

use std::fs;
use std::path::{Path, PathBuf};

use crate::paths::Locations;

/// Delete everything inside `path` (not `path` itself). Entries that are locked or protected
/// are skipped. Returns `(files_removed, folders_removed)`.
pub fn clear_directory_contents(path: &Path) -> (usize, usize) {
    let Ok(read) = fs::read_dir(path) else {
        return (0, 0);
    };
    let (mut files, mut dirs) = (0, 0);
    for entry in read.flatten() {
        let child = entry.path();
        // `file_type` does not follow symlinks, so a link is unlinked rather than traversed.
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        if is_dir {
            if fs::remove_dir_all(&child).is_ok() {
                dirs += 1;
            }
        } else if fs::remove_file(&child).is_ok() {
            files += 1;
        }
    }
    (files, dirs)
}

pub fn r6_shader_cache(loc: &Locations) -> PathBuf {
    loc.local_app_data.join("Ubisoft").join("Rainbow Six - Siege")
}

pub fn ubisoft_launcher_cache(loc: &Locations) -> PathBuf {
    loc.ubisoft_launcher_program_data().join("cache")
}

pub fn directx_cache_dirs(loc: &Locations) -> Vec<PathBuf> {
    let local = &loc.local_app_data;
    vec![
        local.join("D3DSCache"),
        local.join("NVIDIA").join("DXCache"),
        local.join("NVIDIA").join("GLCache"),
        local.join("AMD").join("DxCache"),
        local.join("AMD").join("GLCache"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clears_contents_but_keeps_the_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("cache");
        fs::create_dir_all(root.join("a").join("b")).unwrap();
        fs::write(root.join("a").join("b").join("deep.bin"), b"x").unwrap();
        fs::write(root.join("top.bin"), b"x").unwrap();

        assert_eq!(clear_directory_contents(&root), (1, 1));
        assert!(root.is_dir());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
        assert_eq!(clear_directory_contents(&tmp.path().join("missing")), (0, 0));
    }
}
