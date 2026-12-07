# Changelog

## 0.3.0 (pre-release)

R6Fixer is now a native Windows app written in Rust, with a new ban-check source, secure key storage,
a light/dark theme and an automatic updater. This is the first release of the rewrite and is published as
a **pre-release** while it gets real-world testing.

### Highlights

- **Rewritten in Rust** with a native [egui](https://github.com/emilk/egui) interface: one self-contained
  `.exe`, no Python or other runtime, background tasks so the window never freezes while PowerShell, the
  network or the disk is busy.
- **Reliable ban checks.** Bans now come from the official stats.cc API, looked up by Ubisoft profile ID, ten
  accounts per request and several requests in parallel. No more scraping, simulated browsers, captchas or
  rate-limit lockouts.
- **Light, dark or follow-the-system theme**, switchable from the header and remembered between runs.
- **Automatic updates** with one-click "Update and restart". Updates are checked on startup, downloaded from
  this repository's releases, verified against the published SHA-256 checksums and the app relaunches itself
  into the new version.
- **Three ways to get it**: a standalone `.exe`, an installer `.exe`, and an `.msi` for managed/enterprise
  installs. Each updates itself in the way that matches how it was installed.
- **Your stats.cc API key is stored in the Windows Credential Manager**, not in a file.
- **Open source under the MIT licence**, with releases built, tested and (once signing is approved) code-signed
  by GitHub Actions on Windows.

### Accounts and ban status

- Banned / Not banned / Flagged (banned by a third-party provider only) / Not tracked (stats.cc has never seen
  the profile), with the ban reason and date, and each account's current username next to its ID.
- Failed lookups say why (bad or expired key, quota used up, network error) instead of being shown as "not
  banned". After a bad key or exhausted quota the remaining requests are not sent.
- Optional stats.cc API key in **Settings**. stats.cc answers without one today but has announced that keys
  will become mandatory. `STATSCC_API_KEY` in the environment also works.
- Multi-select with checkboxes; **Clean selected users** now requires an explicit selection (the old app
  silently used every account when nothing was selected). Cleanup always asks for confirmation.
- Cleanup, caches and settings now find the real Documents folder even when OneDrive has moved it.

### Security and storage

- The stats.cc API key lives in the Windows Credential Manager (entry `R6Fixer/stats.cc API key`). A key saved
  in plain text by an earlier build is moved there automatically on first start and removed from the settings
  file. If it cannot be moved, it is left in place rather than lost, and the Settings tab says so.
- Updates are only downloaded from this project's GitHub release assets, verified against `SHA256SUMS.txt`,
  and discarded if they do not match. A download that fails verification is deleted, not run.

### Build and signing pipeline

- Tagged releases are built with MSVC on GitHub's Windows runners, tested, packaged, and published with these
  notes (`.github/workflows/release.yml`). Pull requests and pushes run formatting, clippy and tests.
- The pipeline signs the exe and both installers through SignPath Foundation's free open-source program as soon
  as the project is approved (see `docs/signing.md`); until then it publishes unsigned files and says so.
- After the first signed release, the updater only accepts updates signed by the same publisher as the running
  app, in addition to the SHA-256 check. Unsigned builds, like this one, can still update to the first signed
  release.

### Updating

- **Standalone exe**: replaced in place, then relaunched.
- **Setup installer**: the new installer runs silently over the old one (Add/Remove Programs shows the new
  version), then the app relaunches.
- **MSI**: the new MSI is installed as a major upgrade, then the app relaunches.
- Settings: choose whether to check on startup, whether to include pre-releases, or check on demand.

### Other changes from the Python version

- Graphics driver check asks PowerShell first (`wmic` is missing on recent Windows 11 builds) and links to the
  NVIDIA App instead of GeForce Experience.
- Fullscreen-optimization search is limited to a few folder levels so large Steam libraries are not walked.
- Commands run without flashing console windows and are killed if they hang.
- `GameSettings.ini` changes keep a one-time `.bak` backup next to each file, as before.

### Known limitations

- **The files are not code-signed yet** (signing is being set up, see above), so Windows SmartScreen may warn on
  first run ("Windows protected your PC" > More info > Run anyway). Even signed files get that warning until
  they have built up reputation.
- This pre-release has been verified by unit tests, by running the real update flow for all three install types
  under Wine, and by checking the live stats.cc API. It has not yet had broad testing on physical Windows
  machines. Please report anything odd.
- Update integrity comes from HTTPS plus SHA-256 checksums published with the release. They are not yet signed
  with a separate key.
- Uninstalling removes the program only; your settings and saved stats.cc key are left in place.

### Files

| File | What |
| --- | --- |
| `R6Fixer-0.3.0-standalone-x64.exe` | Single executable, no install |
| `R6Fixer-0.3.0-setup-x64.exe` | Installer (per machine, Start menu shortcut, uninstaller). `/S` installs silently |
| `R6Fixer-0.3.0-x64.msi` | MSI package for managed installs (`msiexec /i ... /qn`) |
| `SHA256SUMS.txt` | Checksums for the three files above |
