//! Disabling fullscreen optimizations for the Rainbow Six executables.

use std::path::PathBuf;

use super::game;
use super::run::run_default;
use crate::Log;
use crate::paths::Locations;

const LAYERS_KEY: &str = r"HKCU\Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers";
const FLAGS: &str = "~ DISABLEDXMAXIMIZEDWINDOWEDMODE HIGHDPIAWARE";

/// `extra` are game folders the user added in Settings, beyond the ones found automatically.
pub fn disable_fullscreen_optimizations(loc: &Locations, extra: &[PathBuf], log: Log) -> String {
    let executables = game::executables(loc, extra);
    if executables.is_empty() {
        return "No RainbowSix executable was found in the known Ubisoft Connect/Steam folders (add the game folder in Game + Caches)".into();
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
