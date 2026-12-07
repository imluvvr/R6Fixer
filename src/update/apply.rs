//! Downloading, verifying and installing an update.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use semver::Version;
use sha2::{Digest, Sha256};

use super::{Flavor, REPO, Update, UpdateError};

/// Installers are a few MB; anything near this is not our update.
const MAX_DOWNLOAD_BYTES: u64 = 200 * 1024 * 1024;
const MAX_CHECKSUMS_BYTES: u64 = 64 * 1024;

/// Releases are only ever downloaded from this project's GitHub release assets.
pub fn default_trusted_prefix() -> String {
    format!("https://github.com/{REPO}/releases/download/")
}

/// `sha256sum` output: `<hex>  <file>` (or `<hex> *<file>`). Returns the hash for `file`.
pub fn parse_checksums(text: &str, file: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (hash, name) = line.trim().split_once(char::is_whitespace)?;
        let name = name.trim().trim_start_matches('*');
        (name == file && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit())).then(|| hash.to_lowercase())
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub struct Downloader {
    agent: ureq::Agent,
    trusted_prefix: String,
}

impl Downloader {
    pub fn new() -> Self {
        Self::with_trusted_prefix(&default_trusted_prefix())
    }

    pub fn with_trusted_prefix(prefix: &str) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(20))
            .timeout_read(Duration::from_secs(60))
            .user_agent(concat!("R6Fixer/", env!("CARGO_PKG_VERSION")))
            .build();
        Self { agent, trusted_prefix: prefix.to_string() }
    }

    fn check_trusted(&self, url: &str) -> Result<(), UpdateError> {
        if url.starts_with(&self.trusted_prefix) { Ok(()) } else { Err(UpdateError::Untrusted(url.to_string())) }
    }

    fn open(&self, url: &str) -> Result<(Box<dyn Read + Send + Sync>, Option<u64>), UpdateError> {
        self.check_trusted(url)?;
        let response = self.agent.get(url).call().map_err(|e| UpdateError::Network(e.to_string()))?;
        let length = response.header("content-length").and_then(|v| v.parse().ok());
        Ok((response.into_reader(), length))
    }

    fn expected_hash(&self, update: &Update) -> Result<String, UpdateError> {
        let (reader, _) = self.open(&update.checksums.url)?;
        let mut text = String::new();
        reader.take(MAX_CHECKSUMS_BYTES).read_to_string(&mut text).map_err(|e| UpdateError::Network(e.to_string()))?;
        parse_checksums(&text, &update.asset.name).ok_or_else(|| UpdateError::NoChecksum(update.asset.name.clone()))
    }

    /// Download the update's asset into `dir`, verify it, and return its path. A file that
    /// fails verification is deleted. `progress(done, total)` is called as bytes arrive.
    pub fn stage(&self, update: &Update, dir: &Path, progress: &dyn Fn(u64, u64)) -> Result<PathBuf, UpdateError> {
        // Reject unsafe asset names before using them as a path.
        if update.asset.name.contains(['/', '\\']) || update.asset.name.contains("..") {
            return Err(UpdateError::Untrusted(update.asset.name.clone()));
        }
        let expected = self.expected_hash(update)?;

        fs::create_dir_all(dir).map_err(|e| UpdateError::Io(e.to_string()))?;
        let final_path = dir.join(&update.asset.name);
        let partial = dir.join(format!("{}.part", update.asset.name));

        let (mut reader, header_length) = self.open(&update.asset.url)?;
        let total = header_length.or(Some(update.asset.size).filter(|s| *s > 0)).unwrap_or(0);
        if total > MAX_DOWNLOAD_BYTES {
            return Err(UpdateError::TooLarge);
        }

        let result = (|| {
            let mut file = fs::File::create(&partial).map_err(|e| UpdateError::Io(e.to_string()))?;
            let mut hasher = Sha256::new();
            let mut buffer = [0u8; 64 * 1024];
            let mut done = 0u64;
            loop {
                let n = reader.read(&mut buffer).map_err(|e| UpdateError::Network(e.to_string()))?;
                if n == 0 {
                    break;
                }
                done += n as u64;
                if done > MAX_DOWNLOAD_BYTES {
                    return Err(UpdateError::TooLarge);
                }
                hasher.update(&buffer[..n]);
                file.write_all(&buffer[..n]).map_err(|e| UpdateError::Io(e.to_string()))?;
                progress(done, total.max(done));
            }
            file.flush().map_err(|e| UpdateError::Io(e.to_string()))?;
            let actual = hex(&hasher.finalize());
            if actual != expected {
                return Err(UpdateError::ChecksumMismatch { expected: expected.clone(), actual });
            }
            Ok(())
        })();

        match result {
            Ok(()) => {
                fs::rename(&partial, &final_path).map_err(|e| UpdateError::Io(e.to_string()))?;
                Ok(final_path)
            }
            Err(error) => {
                let _ = fs::remove_file(&partial);
                Err(error)
            }
        }
    }
}

impl Default for Downloader {
    fn default() -> Self {
        Self::new()
    }
}

/// A Windows batch script that waits for the app to exit, runs the installer silently, and
/// starts the app again. It starts the app even if the installer failed, so a failed update
/// still leaves the user with a working (old) app.
pub fn installer_script(
    flavor: Flavor,
    installer: &Path,
    app: &Path,
    old_version: &Version,
) -> Result<String, UpdateError> {
    let quote = |path: &Path| -> Result<String, UpdateError> {
        let text = path.to_string_lossy();
        if text.contains('"') {
            return Err(UpdateError::Untrusted(text.into_owned()));
        }
        Ok(format!("\"{}\"", text.replace('%', "%%")))
    };
    let (installer_q, app_q) = (quote(installer)?, quote(app)?);
    let install = match flavor {
        Flavor::Setup => format!("start \"\" /wait {installer_q} /S"),
        Flavor::Msi => format!("start \"\" /wait msiexec /i {installer_q} /qn /norestart"),
        Flavor::Standalone => {
            return Err(UpdateError::Unsupported("the standalone exe is replaced in place, not installed"));
        }
    };
    // Waiting: a running executable cannot be opened for writing, so retry opening the app for
    // append until that works (the app has exited) or ~30 s pass, instead of guessing a delay.
    // The script and installer are left in the staging directory; the app clears it on next start.
    Ok(format!(
        "@echo off\r\n\
         rem R6Fixer update helper: wait for the app to exit, install, relaunch.\r\n\
         set /a tries=0\r\n\
         :wait\r\n\
         2>nul ( >>{app_q} (call ) ) && goto install\r\n\
         set /a tries+=1\r\n\
         if %tries% geq 30 goto install\r\n\
         ping -n 2 127.0.0.1 >nul\r\n\
         goto wait\r\n\
         :install\r\n\
         {install}\r\n\
         start \"\" {app_q} --updated-from {old_version}\r\n"
    ))
}

#[cfg(windows)]
pub fn apply(update: &Update, staged: &Path, old_version: &Version) -> Result<(), UpdateError> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    let app = std::env::current_exe().map_err(|e| UpdateError::Io(e.to_string()))?;
    match update.flavor {
        Flavor::Standalone => {
            self_replace::self_replace(staged).map_err(|e| UpdateError::Io(e.to_string()))?;
            let _ = fs::remove_file(staged);
            Command::new(&app)
                .arg("--updated-from")
                .arg(old_version.to_string())
                .spawn()
                .map_err(|e| UpdateError::Io(e.to_string()))?;
        }
        Flavor::Setup | Flavor::Msi => {
            let script = installer_script(update.flavor, staged, &app, old_version)?;
            let script_path = staged.with_extension("update.cmd");
            fs::write(&script_path, script).map_err(|e| UpdateError::Io(e.to_string()))?;
            Command::new("cmd")
                .arg("/C")
                .arg(&script_path)
                // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP: invisible, and outlives this process.
                .creation_flags(0x0800_0200)
                .spawn()
                .map_err(|e| UpdateError::Io(e.to_string()))?;
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn apply(_update: &Update, _staged: &Path, _old_version: &Version) -> Result<(), UpdateError> {
    Err(UpdateError::Unsupported("installing updates is only supported on Windows"))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;
    use crate::testutil::{reply, serve};
    use crate::update::Asset;

    const PAYLOAD: &[u8] = b"pretend this is an executable";

    fn sha(bytes: &[u8]) -> String {
        hex(&Sha256::digest(bytes))
    }

    fn update_at(base: &str, checksum_name: &str) -> Update {
        let asset =
            |name: &str| Asset { name: name.into(), url: format!("{base}/dl/{name}"), size: PAYLOAD.len() as u64 };
        Update {
            version: Version::new(0, 4, 0),
            tag: "v0.4.0".into(),
            notes: String::new(),
            page_url: String::new(),
            prerelease: true,
            asset: asset("R6Fixer-0.4.0-standalone-x64.exe"),
            checksums: asset(checksum_name),
            flavor: Flavor::Standalone,
        }
    }

    #[test]
    fn parses_sha256sum_output() {
        let good = "a".repeat(64);
        let text = format!(
            "{good}  R6Fixer-0.4.0-x64.msi\n{}  *R6Fixer-0.4.0-standalone-x64.exe\nnot a line\n",
            "B".repeat(64)
        );
        assert_eq!(parse_checksums(&text, "R6Fixer-0.4.0-x64.msi"), Some(good));
        assert_eq!(parse_checksums(&text, "R6Fixer-0.4.0-standalone-x64.exe"), Some("b".repeat(64)));
        assert_eq!(parse_checksums(&text, "missing.exe"), None);
        assert_eq!(parse_checksums("abc  file.exe", "file.exe"), None, "a short hash is not a checksum");
    }

    #[test]
    fn downloads_verifies_and_reports_progress() {
        let sums = format!("{}  R6Fixer-0.4.0-standalone-x64.exe\n", sha(PAYLOAD));
        let (url, seen) = serve(vec![
            reply(200, &sums),
            crate::testutil::Reply { status: 200, headers: vec![], body: PAYLOAD.to_vec() },
        ]);
        let dir = tempfile::tempdir().unwrap();
        let downloader = Downloader::with_trusted_prefix(&url);
        let last = AtomicU64::new(0);
        let path = downloader
            .stage(&update_at(&url, "SHA256SUMS.txt"), dir.path(), &|done, total| {
                assert!(done <= total);
                last.store(done, Ordering::SeqCst);
            })
            .unwrap();
        assert_eq!(fs::read(&path).unwrap(), PAYLOAD);
        assert_eq!(last.load(Ordering::SeqCst), PAYLOAD.len() as u64);
        assert!(!dir.path().join("R6Fixer-0.4.0-standalone-x64.exe.part").exists());
        assert_eq!(seen.lock().unwrap().len(), 2);
    }

    #[test]
    fn a_tampered_download_is_deleted_and_rejected() {
        let sums = format!("{}  R6Fixer-0.4.0-standalone-x64.exe\n", sha(PAYLOAD));
        let tampered = crate::testutil::Reply { status: 200, headers: vec![], body: b"malware".to_vec() };
        let (url, _) = serve(vec![reply(200, &sums), tampered]);
        let dir = tempfile::tempdir().unwrap();
        let error = Downloader::with_trusted_prefix(&url)
            .stage(&update_at(&url, "SHA256SUMS.txt"), dir.path(), &|_, _| {})
            .unwrap_err();
        assert!(matches!(error, UpdateError::ChecksumMismatch { .. }), "{error:?}");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0, "nothing is left behind to run");
    }

    #[test]
    fn a_release_without_a_checksum_for_the_asset_is_refused() {
        let (url, _) = serve(vec![reply(200, &format!("{}  other.exe\n", "c".repeat(64)))]);
        let dir = tempfile::tempdir().unwrap();
        let error = Downloader::with_trusted_prefix(&url)
            .stage(&update_at(&url, "SHA256SUMS.txt"), dir.path(), &|_, _| {})
            .unwrap_err();
        assert!(matches!(error, UpdateError::NoChecksum(_)), "{error:?}");
    }

    #[test]
    fn only_this_projects_release_assets_are_trusted() {
        let downloader = Downloader::new();
        let dir = tempfile::tempdir().unwrap();
        let mut update = update_at("https://evil.example", "SHA256SUMS.txt");
        let error = downloader.stage(&update, dir.path(), &|_, _| {}).unwrap_err();
        assert!(matches!(error, UpdateError::Untrusted(_)));

        // A look-alike repository path must not pass the prefix check either.
        update.checksums.url = format!("https://github.com/{REPO}-evil/releases/download/v1/SHA256SUMS.txt");
        assert!(downloader.check_trusted(&update.checksums.url).is_err());
        assert!(downloader.check_trusted(&format!("https://github.com/{REPO}/releases/download/v1/x.exe")).is_ok());
    }

    #[test]
    fn asset_names_cannot_escape_the_staging_directory() {
        let dir = tempfile::tempdir().unwrap();
        let mut update = update_at("http://127.0.0.1:1", "SHA256SUMS.txt");
        update.asset.name = "..\\..\\evil.exe".into();
        let error =
            Downloader::with_trusted_prefix("http://127.0.0.1:1").stage(&update, dir.path(), &|_, _| {}).unwrap_err();
        assert!(matches!(error, UpdateError::Untrusted(_)));
    }

    #[test]
    fn installer_scripts_wait_install_silently_and_relaunch() {
        let installer = Path::new(r"C:\Users\Me\AppData\Local\Temp\R6Fixer-update\0.4.0\R6Fixer-0.4.0-setup-x64.exe");
        let app = Path::new(r"C:\Program Files\R6Fixer\r6fixer.exe");
        let old = Version::new(0, 3, 0);

        let nsis = installer_script(Flavor::Setup, installer, app, &old).unwrap();
        assert!(nsis.contains(
            r#"start "" /wait "C:\Users\Me\AppData\Local\Temp\R6Fixer-update\0.4.0\R6Fixer-0.4.0-setup-x64.exe" /S"#
        ));
        assert!(nsis.contains(r#"start "" "C:\Program Files\R6Fixer\r6fixer.exe" --updated-from 0.3.0"#));
        assert!(
            nsis.contains(r#">>"C:\Program Files\R6Fixer\r6fixer.exe" (call )"#),
            "waits until the app can be written to"
        );
        assert!(nsis.find(":wait").unwrap() < nsis.find("/S").unwrap(), "waits for the app to exit first");
        assert!(nsis.find("/S").unwrap() < nsis.find("--updated-from").unwrap(), "relaunches after installing");
        assert!(nsis.contains("\r\n") && nsis.ends_with("\r\n"));

        let msi = installer_script(Flavor::Msi, Path::new(r"C:\t\R6Fixer.msi"), app, &old).unwrap();
        assert!(msi.contains(r#"msiexec /i "C:\t\R6Fixer.msi" /qn /norestart"#));
    }

    #[test]
    fn script_paths_are_quoted_safely() {
        let app = Path::new(r"C:\x\r6fixer.exe");
        let old = Version::new(0, 3, 0);
        let percent = installer_script(Flavor::Setup, Path::new(r"C:\100%\s.exe"), app, &old).unwrap();
        assert!(percent.contains(r#""C:\100%%\s.exe""#), "percent signs are escaped for cmd");
        assert!(installer_script(Flavor::Setup, Path::new("C:\\a\"b.exe"), app, &old).is_err());
        assert!(installer_script(Flavor::Standalone, Path::new("x"), app, &old).is_err());
    }
}
