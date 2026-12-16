# Changelog

## 4.1.2

### Changed

- Accounts tab: the "Ban status" column is now just **Status**, and an account that is neither banned nor flagged
  reads **Clean** instead of "Not banned". Accounts stats.cc has never seen still say "Not tracked" and failed
  lookups say "Lookup failed", since neither is known to be clean.

### Files

| File | What |
| --- | --- |
| `R6Fixer-4.1.2-standalone-x64.exe` | Single executable, no install |
| `R6Fixer-4.1.2-setup-x64.exe` | Installer (per machine, Start menu shortcut, uninstaller). `/S` installs silently |
| `R6Fixer-4.1.2-x64.msi` | MSI package for managed installs (`msiexec /i ... /qn`) |
| `SHA256SUMS.txt` | Checksums for the three files above |

## 4.1.1

### Changed

- **Fix multiexe error** is now a flat reset. The staged copy in the game folder is only half of the problem:
  the ini files under `%LOCALAPPDATA%\Ubisoft` (in `r6s`) point at the correct multiexe instance and can disagree
  with it. Besides deleting `<game folder>\multiexe`, the button now also empties `%LOCALAPPDATA%\Ubisoft`
  (the folder stays; the separate `Ubisoft Game Launcher` folder is not touched). The confirmation lists what is
  in that folder first, because anything else stored there goes too. Locked entries are unlocked and, as a last
  resort, removed with Windows' own delete.

### Files

| File | What |
| --- | --- |
| `R6Fixer-4.1.1-standalone-x64.exe` | Single executable, no install |
| `R6Fixer-4.1.1-setup-x64.exe` | Installer (per machine, Start menu shortcut, uninstaller). `/S` installs silently |
| `R6Fixer-4.1.1-x64.msi` | MSI package for managed installs (`msiexec /i ... /qn`) |
| `SHA256SUMS.txt` | Checksums for the three files above |

## 4.1.0

### Added

- **Fix multiexe launch error** (Game + Caches). When Siege will not start with a QB Anti-Cheat error such as
  49666 ("move the current executable before staging"), a leftover `multiexe` folder in the game folder is
  usually the cause. One button closes the game if it is running, unlocks the folder (clears read-only/system
  attributes, takes ownership, resets permissions, with Windows' own `rd /s /q` as a last resort) and deletes it.
  The game recreates the folder on its next start. If something still holds it, the log names the launchers
  that are running so you know what to close.
- **Game folder** setting next to it, for installs that are not found automatically.

### Changed

- Finding the game is more thorough, which also benefits **Disable fullscreen optimizations**: besides the
  default folders it now checks the install locations Ubisoft Connect records, extra Steam libraries, and the
  game folder you enter.

### Files

| File | What |
| --- | --- |
| `R6Fixer-4.1.0-standalone-x64.exe` | Single executable, no install |
| `R6Fixer-4.1.0-setup-x64.exe` | Installer (per machine, Start menu shortcut, uninstaller). `/S` installs silently |
| `R6Fixer-4.1.0-x64.msi` | MSI package for managed installs (`msiexec /i ... /qn`) |
| `SHA256SUMS.txt` | Checksums for the three files above |

The files are not code-signed, so Windows SmartScreen may warn on first run. Installed copies update themselves
from Settings > Updates; the standalone exe replaces itself in place.

## 4.0.0

R6Fixer is now a native Windows app written in Rust. It replaces the Python version (1.x to 3.x) with a
faster, self-contained program that checks bans reliably, keeps your API key safe, looks right in light and
dark mode, and updates itself.

### Highlights

- **Rewritten in Rust** with a native [egui](https://github.com/emilk/egui) interface: one self-contained
  `.exe`, no Python or other runtime, and background tasks so the window never freezes while PowerShell, the
  network or the disk is busy.
- **Reliable ban checks.** Bans now come from the official stats.cc API, looked up by Ubisoft profile ID, ten
  accounts per request and several requests in parallel. No more scraping, simulated browsers, captchas or
  rate-limit lockouts.
- **Light, dark or follow-the-system theme**, switchable from the header and remembered between runs.
- **A new app icon**, used for the window, taskbar, shortcuts, installers and file properties.
- **Automatic updates** with one-click "Update and restart". Updates are checked on startup, downloaded from
  this repository's releases, verified against the published SHA-256 checksums, and the app relaunches itself
  into the new version.
- **Three ways to get it**: a standalone `.exe`, an installer `.exe`, and an `.msi` for managed installs. Each
  updates itself in the way that matches how it was installed.
- **Your stats.cc API key is stored in the Windows Credential Manager**, not in a file.
- **Open source under the MIT licence.**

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

### Updating

- **Standalone exe**: replaced in place, then relaunched.
- **Setup installer**: the new installer runs silently over the old one (Add/Remove Programs shows the new
  version), then the app relaunches.
- **MSI**: the new MSI is installed as a major upgrade, then the app relaunches.
- Settings: choose whether to check on startup, whether to include pre-releases (off by default), or check on
  demand.

### Other changes from the Python version

- Graphics driver check asks PowerShell first (`wmic` is missing on recent Windows 11 builds) and links to the
  NVIDIA App instead of GeForce Experience.
- Fullscreen-optimization search is limited to a few folder levels so large Steam libraries are not walked.
- Commands run without flashing console windows and are killed if they hang.
- `GameSettings.ini` changes keep a one-time `.bak` backup next to each file, as before.

### Known limitations

- **The files are not code-signed**, so Windows SmartScreen may warn on first run ("Windows protected your PC"
  > More info > Run anyway), and some antivirus programs may be suspicious of an unsigned program that changes
  network and power settings. The source is public, and every download is checked against `SHA256SUMS.txt`.
- Update integrity comes from HTTPS plus the SHA-256 checksums published with the release.
- Uninstalling removes the program only; your settings and saved stats.cc key are left in place.

### Files

| File | What |
| --- | --- |
| `R6Fixer-4.0.0-standalone-x64.exe` | Single executable, no install |
| `R6Fixer-4.0.0-setup-x64.exe` | Installer (per machine, Start menu shortcut, uninstaller). `/S` installs silently |
| `R6Fixer-4.0.0-x64.msi` | MSI package for managed installs (`msiexec /i ... /qn`) |
| `SHA256SUMS.txt` | Checksums for the three files above |
