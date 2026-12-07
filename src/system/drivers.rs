//! Graphics driver report and update helpers.

use std::time::Duration;

use super::run::{powershell, run_default};

/// Names and driver versions of the installed GPUs.
pub fn gpu_driver_report() -> String {
    // `wmic` was removed from recent Windows 11 builds, so ask PowerShell first.
    let (ok, report) = powershell(
        "Get-CimInstance Win32_VideoController | Select-Object Name,DriverVersion | Format-Table -HideTableHeaders",
        Duration::from_secs(25),
    );
    if ok && !report.trim().is_empty() {
        return report.trim().to_string();
    }
    let (ok_wmic, wmic) = run_default("wmic", &["path", "win32_VideoController", "get", "Name,DriverVersion"]);
    if ok_wmic && !wmic.trim().is_empty() && !wmic.contains("No Instance") {
        return wmic.trim().to_string();
    }
    "Unable to query GPU driver information".into()
}

/// Vendor pages worth opening for the GPUs named in `report`.
pub fn update_links(report: &str) -> Vec<(&'static str, &'static str)> {
    let report = report.to_lowercase();
    let mut links = Vec::new();
    if report.contains("nvidia") {
        links.push(("NVIDIA App", "https://www.nvidia.com/en-us/software/nvidia-app/"));
    }
    if report.contains("amd") || report.contains("radeon") {
        links.push(("AMD Driver Support", "https://www.amd.com/en/support"));
    }
    if report.contains("intel") {
        links.push(("Intel Driver Support", "https://www.intel.com/content/www/us/en/download-center/home.html"));
    }
    links
}

/// Open Windows Update and the vendor pages. Returns the names of what was opened.
pub fn open_update_helpers(report: &str) -> Vec<&'static str> {
    let mut opened = Vec::new();
    if open::that("ms-settings:windowsupdate").is_ok() {
        opened.push("Windows Update");
    }
    for (name, url) in update_links(report) {
        if open::that(url).is_ok() {
            opened.push(name);
        }
    }
    opened
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_vendor_pages_from_the_report() {
        let names = |r: &str| update_links(r).into_iter().map(|(n, _)| n).collect::<Vec<_>>();
        assert_eq!(names("NVIDIA GeForce RTX 4070 31.0.15"), ["NVIDIA App"]);
        assert_eq!(names("AMD Radeon RX 7800 XT"), ["AMD Driver Support"]);
        assert_eq!(names("Intel(R) UHD Graphics\nNVIDIA GeForce GTX 1660").len(), 2);
        assert!(names("Microsoft Basic Display Adapter").is_empty());
    }
}
