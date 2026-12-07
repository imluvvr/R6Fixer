//! Applying the optimized `GameSettings.ini` template to every Rainbow Six profile.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::paths::Locations;
use crate::system::run;

pub const DEFAULT_REFRESH_RATE: u32 = 144;

/// Used when no `GameSettings.ini` sits next to the executable.
pub const EMBEDDED_TEMPLATE: &str = "\
[DISPLAY]
FPSLimit=(Active Monitor Refresh Rate - 2)
NVReflex=2
NVReflexIndicator=0

[DISPLAY_SETTINGS]
VSync=0
MaxGPUBufferedFrame=1

[QUALITY]
OverallQualityLevelName=Custom

[CUSTOM_QUALITY]
AntiAliasing=2
Atmospheric=-1
Geometry=5
Lighting=0
Shadow=1
Sharpness=10
Texture=0
VFX=0
TextureFiltering=4
Reflection=0
AO=1
LensEffects=0
DOF=0
AdaptiveRenderScalingTargetFPS=(Active Monitor Refresh Rate / 5)
RenderScalingFactor=15
DLSSPerfQual=0
FSR2PerfQual=0
FSRPerfQual=0
TextureStreaming=0
TextureVRAMLimit=5
TemporalUpscalerMode=0
Upscaler=0
";

/// A minimal ordered INI document: sections and `key=value` pairs, case-preserving.
/// Comments and blank lines are not kept (matching the Python tool this replaces).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Ini {
    sections: Vec<(String, Vec<(String, String)>)>,
}

impl Ini {
    pub fn parse(text: &str) -> Self {
        let mut ini = Ini::default();
        let mut current: Option<usize> = None;
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                current = Some(ini.section_index_or_insert(name.trim()));
            } else if let (Some(section), Some((key, value))) = (current, line.split_once('=')) {
                ini.set_at(section, key.trim(), value.trim());
            }
        }
        ini
    }

    fn section_index_or_insert(&mut self, name: &str) -> usize {
        match self.sections.iter().position(|(n, _)| n == name) {
            Some(i) => i,
            None => {
                self.sections.push((name.to_string(), Vec::new()));
                self.sections.len() - 1
            }
        }
    }

    fn set_at(&mut self, section: usize, key: &str, value: &str) {
        let entries = &mut self.sections[section].1;
        match entries.iter_mut().find(|(k, _)| k == key) {
            Some(entry) => entry.1 = value.to_string(),
            None => entries.push((key.to_string(), value.to_string())),
        }
    }

    pub fn set(&mut self, section: &str, key: &str, value: &str) {
        let index = self.section_index_or_insert(section);
        self.set_at(index, key, value);
    }

    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        let (_, entries) = self.sections.iter().find(|(n, _)| n == section)?;
        entries.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    pub fn entries(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        self.sections
            .iter()
            .flat_map(|(section, entries)| entries.iter().map(move |(k, v)| (section.as_str(), k.as_str(), v.as_str())))
    }

    pub fn render(&self) -> String {
        let mut out = String::new();
        for (name, entries) in &self.sections {
            out.push_str(&format!("[{name}]\n"));
            for (key, value) in entries {
                out.push_str(&format!("{key}={value}\n"));
            }
            out.push('\n');
        }
        out
    }
}

/// Turn the template's refresh-rate placeholders into numbers (never below 30).
pub fn resolve_value(value: &str, refresh_rate: u32) -> String {
    match value.trim().to_lowercase().as_str() {
        "(active monitor refresh rate - 2)" => refresh_rate.saturating_sub(2).max(30).to_string(),
        "(active monitor refresh rate / 5)" => (refresh_rate / 5).max(30).to_string(),
        _ => value.trim().to_string(),
    }
}

/// Overlay `template` onto `target`, leaving keys the template does not mention alone.
pub fn merge(target: &mut Ini, template: &Ini, refresh_rate: u32) {
    for (section, key, value) in template.entries() {
        target.set(section, key, &resolve_value(value, refresh_rate));
    }
}

/// Every `GameSettings.ini` under the Rainbow Six documents folder.
pub fn find_targets(loc: &Locations) -> Vec<PathBuf> {
    let Ok(read) = fs::read_dir(loc.r6_documents()) else {
        return Vec::new();
    };
    let mut targets: Vec<PathBuf> =
        read.flatten().map(|entry| entry.path().join("GameSettings.ini")).filter(|path| path.is_file()).collect();
    targets.sort();
    targets
}

/// The template to apply: `GameSettings.ini` beside the executable if present, else the built-in.
pub fn load_template(beside: &Path) -> (Ini, bool) {
    match fs::read_to_string(beside) {
        Ok(text) => (Ini::parse(&text), false),
        Err(_) => (Ini::parse(EMBEDDED_TEMPLATE), true),
    }
}

/// Merge the template into one file, keeping a one-time `.bak` of the original.
pub fn apply_to_file(path: &Path, template: &Ini, refresh_rate: u32) -> io::Result<()> {
    let mut target = Ini::parse(&fs::read_to_string(path).unwrap_or_default());
    merge(&mut target, template, refresh_rate);

    let mut backup = path.as_os_str().to_owned();
    backup.push(".bak");
    let backup = PathBuf::from(backup);
    if path.exists() && !backup.exists() {
        fs::copy(path, &backup)?;
    }
    fs::write(path, target.render())
}

/// Highest refresh rate among the video controllers, or [`DEFAULT_REFRESH_RATE`].
pub fn detect_refresh_rate() -> u32 {
    let script = "Get-CimInstance Win32_VideoController | ForEach-Object { $_.CurrentRefreshRate } | \
                  Where-Object { $_ -gt 0 } | Sort-Object -Descending | Select-Object -First 1";
    let (ok, output) = run::powershell(script, Duration::from_secs(20));
    if !ok {
        return DEFAULT_REFRESH_RATE;
    }
    output
        .lines()
        .find_map(|line| line.trim().parse::<u32>().ok().filter(|rate| *rate > 0))
        .unwrap_or(DEFAULT_REFRESH_RATE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_follow_the_refresh_rate_with_a_floor() {
        assert_eq!(resolve_value("(Active Monitor Refresh Rate - 2)", 144), "142");
        assert_eq!(resolve_value("(Active Monitor Refresh Rate / 5)", 144), "30");
        assert_eq!(resolve_value("(Active Monitor Refresh Rate / 5)", 360), "72");
        assert_eq!(resolve_value("(active monitor refresh rate - 2)", 24), "30");
        assert_eq!(resolve_value(" 5 ", 144), "5");
    }

    #[test]
    fn embedded_template_parses_and_resolves() {
        let template = Ini::parse(EMBEDDED_TEMPLATE);
        assert_eq!(template.get("DISPLAY", "NVReflex"), Some("2"));
        assert_eq!(template.get("CUSTOM_QUALITY", "Upscaler"), Some("0"));
        let mut target = Ini::default();
        merge(&mut target, &template, 240);
        assert_eq!(target.get("DISPLAY", "FPSLimit"), Some("238"));
        assert_eq!(target.get("CUSTOM_QUALITY", "AdaptiveRenderScalingTargetFPS"), Some("48"));
    }

    #[test]
    fn merge_overrides_only_template_keys_and_keeps_case() {
        let mut target = Ini::parse("[DISPLAY]\nFPSLimit=60\nMyCustomKey=keep\n\n[AUDIO]\nVolume=7\n");
        merge(&mut target, &Ini::parse("[DISPLAY]\nFPSLimit=(Active Monitor Refresh Rate - 2)\nVSync=0\n"), 100);
        assert_eq!(target.get("DISPLAY", "FPSLimit"), Some("98"));
        assert_eq!(target.get("DISPLAY", "VSync"), Some("0"));
        assert_eq!(target.get("DISPLAY", "MyCustomKey"), Some("keep"));
        assert_eq!(target.get("AUDIO", "Volume"), Some("7"));
        assert_eq!(target.render(), "[DISPLAY]\nFPSLimit=98\nMyCustomKey=keep\nVSync=0\n\n[AUDIO]\nVolume=7\n\n");
    }

    #[test]
    fn apply_to_file_writes_once_backs_up_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("GameSettings.ini");
        fs::write(&path, "[DISPLAY]\nVSync=1\n").unwrap();
        let template = Ini::parse("[DISPLAY]\nVSync=0\n");

        apply_to_file(&path, &template, 144).unwrap();
        assert_eq!(fs::read_to_string(dir.path().join("GameSettings.ini.bak")).unwrap(), "[DISPLAY]\nVSync=1\n");
        assert_eq!(Ini::parse(&fs::read_to_string(&path).unwrap()).get("DISPLAY", "VSync"), Some("0"));

        // A second run must not overwrite the pristine backup with already-modified settings.
        apply_to_file(&path, &template, 144).unwrap();
        assert_eq!(fs::read_to_string(dir.path().join("GameSettings.ini.bak")).unwrap(), "[DISPLAY]\nVSync=1\n");
    }
}
