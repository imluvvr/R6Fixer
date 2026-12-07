#!/usr/bin/env bash
# Build the three release artifacts into dist/:
#   R6Fixer-<v>-standalone-x64.exe   the bare executable
#   R6Fixer-<v>-setup-x64.exe        NSIS installer
#   R6Fixer-<v>-x64.msi              MSI installer
#   SHA256SUMS.txt                   checksums the in-app updater verifies against
#
# Needs: rust + the x86_64-pc-windows-gnu target + mingw-w64 (to cross-compile), nsis, msitools.
#   apt install gcc-mingw-w64-x86-64 nsis msitools   &&   rustup target add x86_64-pc-windows-gnu
#
# CI (.github/workflows/release.yml) builds and signs r6fixer.exe on Windows first and then runs this
# with R6_EXE=<that exe>, which skips the cargo build and packages the given executable instead.
# Checksums are then written separately (packaging/checksums.sh) once the installers are signed.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "Cargo.toml version '$version' must be plain x.y.z (MSI cannot carry pre-release tags)" >&2; exit 1; }
target=x86_64-pc-windows-gnu
dist="$root/dist"

# R6_FEATURES is for the update end-to-end test build only; releases use no extra features.
if [[ -n "${R6_EXE:-}" ]]; then
  exe="$(readlink -f "$R6_EXE")"
  [[ -f "$exe" ]] || { echo "R6_EXE=$R6_EXE does not exist" >&2; exit 1; }
else
  cargo build --release --locked --target "$target" ${R6_FEATURES:+--features "$R6_FEATURES"}
  exe="${CARGO_TARGET_DIR:-$root/target}/$target/release/r6fixer.exe"
fi

rm -rf "$dist"
mkdir -p "$dist" "$dist/.stage"
cp "$exe" "$dist/R6Fixer-$version-standalone-x64.exe"

makensis -V2 -DVERSION="$version" -DEXE="$exe" -DOUTFILE="$dist/R6Fixer-$version-setup-x64.exe" \
  packaging/installer.nsi

# wixl resolves Source= relative to the .wxs, so build the MSI from a small staging directory.
cp "$exe" "$dist/.stage/r6fixer.exe"
cp packaging/r6fixer.wxs "$dist/.stage/"
printf msi > "$dist/.stage/install-type"
(cd "$dist/.stage" && wixl -a x64 -D Version="$version" -D Exe=r6fixer.exe -D Marker=install-type \
  -o "$dist/R6Fixer-$version-x64.msi" r6fixer.wxs)
rm -rf "$dist/.stage"

if [[ -z "${R6_NO_CHECKSUMS:-}" ]]; then
  packaging/checksums.sh "$dist"
fi
echo
ls -l "$dist"
