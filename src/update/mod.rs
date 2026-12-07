//! Self-update from GitHub releases.
//!
//! * [`github`] asks the releases API what is newer than this build.
//! * [`apply`] downloads the matching asset, verifies its SHA-256 against the release's
//!   `SHA256SUMS.txt`, and swaps it in (or runs the installer it came from) before relaunching.
//!
//! Releases are published as three assets with predictable names (see [`Flavor`]); which one an
//! installation updates from depends on how it was installed.

pub mod apply;
pub mod github;
pub mod signature;

use std::fmt;
use std::path::PathBuf;

use semver::Version;

/// `owner/name` of the GitHub repository releases are published to.
pub const REPO: &str = "imluvvr/R6Fixer";
/// Name of the checksum file attached to every release.
pub const CHECKSUMS_ASSET: &str = "SHA256SUMS.txt";
/// Written next to the executable by the installers; absent for the standalone exe.
pub const INSTALL_MARKER: &str = ".install-type";

pub fn current_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo.toml version is valid semver")
}

/// How this copy of the app was installed, which decides how it updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavor {
    /// A loose `.exe`: replaced in place.
    Standalone,
    /// Installed by the `-setup-` installer: updated by running the new installer silently.
    Setup,
    /// Installed from the `.msi`: updated by installing the new `.msi` over it.
    Msi,
}

impl Flavor {
    pub fn from_marker(text: &str) -> Self {
        match text.trim() {
            "nsis" => Self::Setup,
            "msi" => Self::Msi,
            _ => Self::Standalone,
        }
    }

    pub fn detect() -> Self {
        std::env::current_exe()
            .ok()
            .and_then(|exe| std::fs::read_to_string(exe.parent()?.join(INSTALL_MARKER)).ok())
            .map(|text| Self::from_marker(&text))
            .unwrap_or(Self::Standalone)
    }

    /// Whether a release asset is the one this flavor updates from.
    pub fn matches_asset(self, name: &str) -> bool {
        let name = name.to_lowercase();
        match self {
            Self::Standalone => name.contains("-standalone-") && name.ends_with(".exe"),
            Self::Setup => name.contains("-setup-") && name.ends_with(".exe"),
            Self::Msi => name.ends_with(".msi"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

/// A newer release this installation can update to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub version: Version,
    pub tag: String,
    /// The release description (patch notes), as written on GitHub.
    pub notes: String,
    pub page_url: String,
    pub prerelease: bool,
    pub asset: Asset,
    pub checksums: Asset,
    pub flavor: Flavor,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateError {
    Network(String),
    /// GitHub's unauthenticated API limit was hit.
    RateLimited,
    BadResponse(String),
    /// The download does not match the published checksum.
    ChecksumMismatch {
        expected: String,
        actual: String,
    },
    /// The asset is missing from `SHA256SUMS.txt`.
    NoChecksum(String),
    /// The update's code signature is missing, invalid, or from a different publisher.
    BadSignature(String),
    /// A URL outside this project's GitHub releases.
    Untrusted(String),
    Io(String),
    Unsupported(&'static str),
    TooLarge,
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network(m) => write!(f, "network error: {m}"),
            Self::RateLimited => f.write_str("GitHub is rate limiting update checks; try again in a while"),
            Self::BadResponse(m) => write!(f, "unexpected response from GitHub: {m}"),
            Self::ChecksumMismatch { .. } => {
                f.write_str("the downloaded update does not match its published checksum, so it was discarded")
            }
            Self::NoChecksum(name) => write!(f, "the release has no checksum for {name}"),
            Self::BadSignature(m) => write!(f, "signature check failed: {m}"),
            Self::Untrusted(url) => write!(f, "refusing to download from {url}"),
            Self::Io(m) => write!(f, "could not write the update: {m}"),
            Self::Unsupported(m) => f.write_str(m),
            Self::TooLarge => f.write_str("the update is larger than expected, so it was discarded"),
        }
    }
}

impl std::error::Error for UpdateError {}

/// Where downloaded updates are staged.
pub fn staging_dir(version: &Version) -> PathBuf {
    staging_root().join(version.to_string())
}

/// Delete everything staged by earlier updates (downloads, helper scripts). Best effort: a file
/// still in use is simply left for next time.
pub fn cleanup_staging() {
    let _ = std::fs::remove_dir_all(staging_root());
}

fn staging_root() -> PathBuf {
    std::env::temp_dir().join("R6Fixer-update")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flavor_comes_from_the_marker_file_text() {
        assert_eq!(Flavor::from_marker("nsis\r\n"), Flavor::Setup);
        assert_eq!(Flavor::from_marker("msi"), Flavor::Msi);
        assert_eq!(Flavor::from_marker(""), Flavor::Standalone);
        assert_eq!(Flavor::from_marker("something else"), Flavor::Standalone);
    }

    #[test]
    fn each_flavor_updates_from_exactly_its_own_asset() {
        let names = [
            "R6Fixer-0.3.0-standalone-x64.exe",
            "R6Fixer-0.3.0-setup-x64.exe",
            "R6Fixer-0.3.0-x64.msi",
            "SHA256SUMS.txt",
        ];
        let pick = |flavor: Flavor| names.iter().filter(|n| flavor.matches_asset(n)).copied().collect::<Vec<_>>();
        assert_eq!(pick(Flavor::Standalone), [names[0]]);
        assert_eq!(pick(Flavor::Setup), [names[1]]);
        assert_eq!(pick(Flavor::Msi), [names[2]]);
    }
}
