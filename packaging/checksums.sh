#!/usr/bin/env bash
# Write dist/SHA256SUMS.txt for the release files. Run this AFTER signing: the in-app updater
# verifies downloads against these hashes, so they must describe the files as published.
set -euo pipefail
dist="${1:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/dist}"
cd "$dist"
files=(R6Fixer-*-standalone-x64.exe R6Fixer-*-setup-x64.exe R6Fixer-*-x64.msi)
[[ ${#files[@]} -eq 3 && -f "${files[0]}" && -f "${files[1]}" && -f "${files[2]}" ]] || { echo "expected the three release files in $dist" >&2; exit 1; }
sha256sum "${files[@]}" > SHA256SUMS.txt
cat SHA256SUMS.txt
