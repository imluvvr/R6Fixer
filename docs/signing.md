# Code signing

Releases are built and signed by GitHub Actions (`.github/workflows/release.yml`), using
[SignPath Foundation](https://signpath.org/)'s free signing for open-source projects. Until the project is
approved and the repository is configured, the same workflow still runs and publishes **unsigned** files
(and says so in the release notes).

## What gets signed

| File | When | How |
| --- | --- | --- |
| `r6fixer.exe` | right after the Windows (MSVC) build | SignPath artifact configuration `exe` |
| `R6Fixer-<v>-setup-x64.exe`, `R6Fixer-<v>-x64.msi` | after packaging around the *signed* exe | SignPath artifact configuration `installers` |
| `R6Fixer-<v>-standalone-x64.exe` | is the signed `r6fixer.exe` | (already signed) |
| `SHA256SUMS.txt` | last, over the files exactly as published | not signed (hashes, not code) |

The installers are built *after* the exe is signed so the installed program carries the signature too.
Checksums are computed *after* signing because the in-app updater verifies downloads against them.

## One-time setup (needs you)

1. **Meet the requirements** ([SignPath conditions](https://signpath.org/terms.html)): OSI-approved licence
   (MIT, done), public repository (done), documented functionality (README), an existing release in the form
   to be signed (publish the first pre-release, unsigned), automated builds (the release workflow), and
   **MFA on both your GitHub and SignPath accounts**.
2. **Apply** at <https://signpath.org/apply> and wait for approval (typically a few days). The README's
   *Code signing policy* section is what they ask for.
3. **In SignPath** (app.signpath.io), once approved:
   - add the predefined trusted build system **GitHub.com** to the organization and link it to the project;
   - create the project with slug `R6Fixer` (or set the `SIGNPATH_PROJECT_SLUG` variable to whatever you used);
   - create two artifact configurations from `.signpath/artifact-configurations/`: `exe.xml` with slug `exe`
     and `installers.xml` with slug `installers`;
   - create signing policies `test-signing` and `release-signing` (use `release-signing` for tags; it can
     require your manual approval of each request);
   - create an API token for a user with *submitter* rights on the project.
4. **Install the SignPath GitHub App** on this repository (<https://github.com/apps/signpath>).
5. **In GitHub** (repository Settings > Secrets and variables > Actions):
   - secret `SIGNPATH_API_TOKEN` = the API token;
   - variable `SIGNPATH_ORGANIZATION_ID` = your SignPath organization ID;
   - optional variables `SIGNPATH_PROJECT_SLUG` (default `R6Fixer`) and `SIGNPATH_SIGNING_POLICY_SLUG`
     (default `release-signing`).

As soon as the secret and the organization variable exist, the next tagged release is signed. Nothing in the
workflow needs editing.

The artifact configurations here were written from SignPath's documentation and have not been run against a
real SignPath project yet. If the first signing request is rejected, the error names the offending element;
adjust the XML in SignPath and mirror the change in this folder.

## Cutting a release

1. Bump `version` in `Cargo.toml` (plain `x.y.z`) and add a `## x.y.z` section to `CHANGELOG.md`. Put
   `(pre-release)` in the heading for a pre-release; leave it out for a full release.
2. Merge, then `git tag vX.Y.Z && git push origin vX.Y.Z`.
3. The workflow builds, tests, signs, packages, signs again, writes checksums and publishes the release
   with that CHANGELOG section as the notes. To redo a release, run the workflow manually with the tag.

## What signing does for the updater

Once the running app is signed, an update is only installed if it is also validly signed by the **same
publisher** (certificate subject). Unsigned builds, including the first pre-releases, keep the
checksum-only behaviour so they can update *to* the first signed release. If Windows does not accept the
running app's own signature, updates are refused with an explanation rather than installed unchecked.

If you ever change signing provider, the certificate subject changes and older signed builds will refuse
the new ones. Ship one transitional release signed with the old identity first.

## What signing does *not* do

- **SmartScreen still warns at first.** Since 2024 even EV certificates no longer bypass it; reputation builds
  as a publisher identity and file hashes accumulate downloads. Signing with a stable identity (the
  SignPath Foundation certificate is shared with other projects) shortens that.
- **Antivirus products can still flag it.** A program that changes network, power and registry settings and
  replaces itself looks like malware to heuristics. Signing helps; for stubborn false positives submit the
  release to the vendor (Microsoft: <https://www.microsoft.com/wdsi/filesubmission>).
- NSIS's generated `uninstall.exe` is not signed.
