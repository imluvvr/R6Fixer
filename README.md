<p align="center"><img src="assets/icon-256.png" alt="R6Fixer icon" width="128"></p>

# R6Fixer

A Windows tool for Rainbow Six Siege: find the Ubisoft accounts on this PC, see which are banned,
clean their local data, and apply GameSettings, cache, network, power and compatibility fixes.

Written in Rust with [egui](https://github.com/emilk/egui). Light, dark or follow-the-system theme.

## Install

Download from the [Releases](https://github.com/imluvvr/R6Fixer/releases) page: a standalone `.exe`, an
installer `.exe`, or an `.msi`. The app updates itself from the same page (Settings > Updates).

## License

[MIT](LICENSE).

## Privacy

R6Fixer has no telemetry or analytics and sends nothing to any server of its own. The
network requests it makes are:

- ban checks: the Ubisoft profile IDs found on this PC are sent to the stats.cc API (`api.stats.cc`), when
  you press *Check ban status* and also automatically when the app starts or refreshes the user list;
- update checks: a request to the GitHub releases API on startup (switch off in Settings), and a download
  from this repository's releases when you choose to update.

The stats.cc API key, if you set one, is kept in the Windows Credential Manager and is only sent to stats.cc.

## Build and run

```sh
cargo run --release          # on Windows; the app asks for Administrator rights
cargo test                   # platform-independent logic is covered by unit tests
cargo run --example check_bans -- <profile-id> [<profile-id> ...]   # live ban lookup from a terminal
```

The actions that change the system (network, power plan, registry) only do something on Windows.
On other platforms the app still starts, which is handy for UI work.

## Layout

| Path | What |
| --- | --- |
| `src/accounts.rs` | Discover profile IDs on disk; delete a profile's local data |
| `src/bans/` | Ban status: `statscc.rs` is the stats.cc API client (batching, retries, key handling) |
| `src/gamesettings.rs` | `GameSettings.ini` template merge, refresh-rate detection |
| `src/system/` | Caches, network, power plan, fullscreen flags, drivers, elevation, command runner |
| `src/settings.rs` | Saved preferences (`%APPDATA%\R6Fixer\settings.json`) |
| `src/secrets.rs` | Secret storage: Windows Credential Manager (session-only memory elsewhere) |
| `src/update/` | Auto-updater: GitHub release lookup, verified download, per-install-type apply + relaunch |
| `packaging/` | `build.sh` (all release artifacts), `installer.nsi`, `r6fixer.wxs`, `e2e-update.sh` |
| `src/tasks.rs` | Background jobs that report to the UI over a channel |
| `src/ui/` | The egui front end |

## Ban status

Bans come from the official [stats.cc API](https://developers.stats.cc), looked up by profile ID, ten
profiles per request. stats.cc answers without a key today but has announced that keys will become
mandatory: create a key in their developer dashboard and paste it in **Settings** (or set the
`STATSCC_API_KEY` environment variable).

The **Status** column shows **Banned** when a profile has an active (unexpired) Ubisoft ban, **Flagged** when only a
third-party provider has banned it, and **Clean** when neither applies. **Not tracked** means stats.cc has never
seen the profile, so nothing is known about it.

## Releasing

1. Bump `version` in `Cargo.toml` (plain `x.y.z`, the MSI cannot carry pre-release tags) and add a
   `## x.y.z` section to `CHANGELOG.md`. Put `(pre-release)` in the heading for a pre-release.
2. Push a tag: `git tag vX.Y.Z && git push origin vX.Y.Z`. `.github/workflows/release.yml` builds with MSVC,
   runs the tests, packages the three files plus `SHA256SUMS.txt`, and publishes the release with the
   CHANGELOG section as its notes.

To build locally instead (cross-compiled from Linux; needs `gcc-mingw-w64-x86-64 nsis msitools wixl
librsvg2-bin` and `rustup target add x86_64-pc-windows-gnu`):

```sh
packaging/build.sh        # -> dist/: standalone exe, setup exe, MSI, SHA256SUMS.txt
packaging/publish.sh      # upload dist/ as a GitHub release (uses GH_TOKEN or `gh auth login`)
```

The updater expects the asset names `R6Fixer-<v>-standalone-x64.exe`, `R6Fixer-<v>-setup-x64.exe`,
`R6Fixer-<v>-x64.msi` and `SHA256SUMS.txt`. The icon is generated from `assets/icon.svg` by
`assets/make-icons.sh`.

`xvfb-run -a packaging/e2e-update.sh` runs the real update flow under Wine for all three install types
against a local fake GitHub (needs `wine` with 32-bit support, `xvfb`, `python3`).

## Secrets

The stats.cc API key is kept in the Windows Credential Manager (`R6Fixer/stats.cc API key`), never in a file.

## multiexe error

If Siege will not start with a QB Anti-Cheat error like 49666, use **Game + Caches > Fix multiexe error**. The
game keeps a staged copy of its executable in `<game folder>\multiexe`, and ini files under
`%LOCALAPPDATA%\Ubisoft` that point at the right copy; a stale or locked copy blocks the next launch. The fix
closes the game, deletes the `multiexe` folder and empties `%LOCALAPPDATA%\Ubisoft` (not `Ubisoft Game
Launcher`), unlocking whatever resists, and the game rebuilds what it needs. The game is
found automatically (default folders, Ubisoft Connect's recorded install folders, Steam libraries); if yours is
somewhere else, enter its folder next to the button.

## GameSettings template

If a `GameSettings.ini` sits next to the executable it is used as the template; otherwise the built-in
defaults in `src/gamesettings.rs` apply. The first time a profile's file is changed, the original is kept
as `GameSettings.ini.bak`.
