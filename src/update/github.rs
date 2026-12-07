//! Asking GitHub which release is newest.

use std::time::Duration;

use semver::Version;
use serde::Deserialize;

use super::{Asset, CHECKSUMS_ASSET, Flavor, REPO, Update, UpdateError};

pub const API_BASE: &str = "https://api.github.com";

#[derive(Debug, Deserialize)]
pub struct GhAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

#[derive(Debug, Deserialize)]
pub struct GhRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

impl GhAsset {
    fn to_asset(&self) -> Asset {
        Asset { name: self.name.clone(), url: self.browser_download_url.clone(), size: self.size }
    }
}

/// `v1.2.3` or `1.2.3`.
fn parse_tag(tag: &str) -> Option<Version> {
    Version::parse(tag.trim().trim_start_matches(['v', 'V'])).ok()
}

/// The newest release that is newer than `current` and has everything this installation needs
/// (its flavor's asset and the checksum file). A release still being uploaded is skipped in
/// favour of the previous complete one.
pub fn select(
    releases: Vec<GhRelease>,
    current: &Version,
    include_prereleases: bool,
    flavor: Flavor,
) -> Option<Update> {
    let mut candidates: Vec<(Version, GhRelease)> = releases
        .into_iter()
        .filter(|r| !r.draft)
        .filter(|r| include_prereleases || !r.prerelease)
        .filter_map(|r| Some((parse_tag(&r.tag_name)?, r)))
        .filter(|(version, _)| version > current)
        .collect();
    candidates.sort_by(|a, b| b.0.cmp(&a.0));

    candidates.into_iter().find_map(|(version, release)| {
        let asset = release.assets.iter().find(|a| flavor.matches_asset(&a.name))?.to_asset();
        let checksums = release.assets.iter().find(|a| a.name == CHECKSUMS_ASSET)?.to_asset();
        Some(Update {
            prerelease: release.prerelease || !version.pre.is_empty(),
            tag: release.tag_name,
            notes: release.body.unwrap_or_default().trim().to_string(),
            page_url: release.html_url,
            version,
            asset,
            checksums,
            flavor,
        })
    })
}

pub struct Client {
    agent: ureq::Agent,
    api_base: String,
}

impl Client {
    pub fn new() -> Self {
        Self::with_api_base(API_BASE)
    }

    pub fn with_api_base(api_base: &str) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(20))
            .user_agent(concat!("R6Fixer/", env!("CARGO_PKG_VERSION")))
            .build();
        Self { agent, api_base: api_base.trim_end_matches('/').to_string() }
    }

    /// `Ok(None)` means this build is up to date.
    pub fn latest(
        &self,
        current: &Version,
        include_prereleases: bool,
        flavor: Flavor,
    ) -> Result<Option<Update>, UpdateError> {
        let url = format!("{}/repos/{REPO}/releases?per_page=30", self.api_base);
        let response = self
            .agent
            .get(&url)
            .set("Accept", "application/vnd.github+json")
            .set("X-GitHub-Api-Version", "2022-11-28")
            .call();
        let body = match response {
            Ok(response) => response.into_string().map_err(|e| UpdateError::Network(e.to_string()))?,
            Err(ureq::Error::Status(404, _)) => return Ok(None),
            Err(ureq::Error::Status(403 | 429, _)) => return Err(UpdateError::RateLimited),
            Err(ureq::Error::Status(code, _)) => return Err(UpdateError::BadResponse(format!("HTTP {code}"))),
            Err(ureq::Error::Transport(t)) => return Err(UpdateError::Network(t.to_string())),
        };
        let releases: Vec<GhRelease> =
            serde_json::from_str(&body).map_err(|e| UpdateError::BadResponse(e.to_string()))?;
        Ok(select(releases, current, include_prereleases, flavor))
    }
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{reply, serve};

    fn release(tag: &str, prerelease: bool, draft: bool, with_assets: bool) -> serde_json::Value {
        let v = tag.trim_start_matches('v');
        let mut assets = vec![];
        if with_assets {
            for name in [
                format!("R6Fixer-{v}-standalone-x64.exe"),
                format!("R6Fixer-{v}-setup-x64.exe"),
                format!("R6Fixer-{v}-x64.msi"),
                "SHA256SUMS.txt".to_string(),
            ] {
                assets.push(serde_json::json!({
                    "name": name,
                    "browser_download_url": format!("https://github.com/{REPO}/releases/download/{tag}/{name}"),
                    "size": 1234
                }));
            }
        }
        serde_json::json!({
            "tag_name": tag, "draft": draft, "prerelease": prerelease,
            "html_url": format!("https://github.com/{REPO}/releases/tag/{tag}"),
            "body": format!("  Notes for {tag}\n"), "assets": assets
        })
    }

    fn releases(items: Vec<serde_json::Value>) -> Vec<GhRelease> {
        serde_json::from_value(serde_json::Value::Array(items)).unwrap()
    }

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn picks_the_highest_newer_release_with_its_flavors_asset() {
        let list = releases(vec![
            release("v0.3.0", true, false, true),
            release("v0.4.1", true, false, true),
            release("v0.4.0", false, false, true),
            release("v0.2.0", false, false, true),
        ]);
        let update = select(list, &v("0.3.0"), true, Flavor::Msi).unwrap();
        assert_eq!(update.version, v("0.4.1"));
        assert_eq!(update.asset.name, "R6Fixer-0.4.1-x64.msi");
        assert_eq!(update.checksums.name, "SHA256SUMS.txt");
        assert!(update.prerelease);
        assert_eq!(update.notes, "Notes for v0.4.1");
    }

    #[test]
    fn stable_channel_ignores_prereleases_and_drafts() {
        let list = releases(vec![
            release("v0.5.0", true, false, true),
            release("v0.6.0", false, true, true),
            release("v0.4.0", false, false, true),
        ]);
        let update = select(list, &v("0.3.0"), false, Flavor::Standalone).unwrap();
        assert_eq!(update.version, v("0.4.0"));
        assert!(!update.prerelease);
    }

    #[test]
    fn nothing_newer_means_up_to_date() {
        let list = releases(vec![release("v0.3.0", true, false, true), release("v0.2.9", false, false, true)]);
        assert!(select(list, &v("0.3.0"), true, Flavor::Setup).is_none());
    }

    #[test]
    fn a_release_still_uploading_falls_back_to_the_previous_complete_one() {
        let list = releases(vec![release("v0.4.0", true, false, false), release("v0.3.5", true, false, true)]);
        assert_eq!(select(list, &v("0.3.0"), true, Flavor::Setup).unwrap().version, v("0.3.5"));
    }

    #[test]
    fn odd_tags_are_ignored_and_prerelease_versions_order_correctly() {
        let list = releases(vec![
            release("nightly", true, false, true),
            release("v1.0.0-beta.2", true, false, true),
            release("v1.0.0-beta.10", true, false, true),
        ]);
        let update = select(list, &v("0.9.0"), true, Flavor::Standalone).unwrap();
        assert_eq!(update.version, v("1.0.0-beta.10"));
        assert!(update.prerelease);
        assert!(parse_tag("V2.0.0").is_some());
    }

    #[test]
    fn client_asks_the_releases_endpoint_and_decodes_the_answer() {
        let body = serde_json::to_string(&vec![release("v0.4.0", true, false, true)]).unwrap();
        let (url, seen) = serve(vec![reply(200, &body)]);
        let update = Client::with_api_base(&url).latest(&v("0.3.0"), true, Flavor::Standalone).unwrap().unwrap();
        assert_eq!(update.version, v("0.4.0"));
        let request = seen.lock().unwrap()[0].to_lowercase();
        assert!(request.starts_with(&format!("get /repos/{}/releases?per_page=30 ", REPO.to_lowercase())), "{request}");
        assert!(request.contains("user-agent: r6fixer/"), "GitHub rejects requests without a User-Agent");
    }

    #[test]
    fn rate_limits_and_garbage_are_reported_not_misread_as_up_to_date() {
        let (url, _) = serve(vec![reply(403, r#"{"message":"API rate limit exceeded"}"#)]);
        assert_eq!(Client::with_api_base(&url).latest(&v("0.3.0"), true, Flavor::Setup), Err(UpdateError::RateLimited));
        let (url, _) = serve(vec![reply(200, "<html>")]);
        assert!(matches!(
            Client::with_api_base(&url).latest(&v("0.3.0"), true, Flavor::Setup),
            Err(UpdateError::BadResponse(_))
        ));
        let (url, _) = serve(vec![reply(404, "{}")]);
        assert_eq!(Client::with_api_base(&url).latest(&v("0.3.0"), true, Flavor::Setup), Ok(None));
    }
}
