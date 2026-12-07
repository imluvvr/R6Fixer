#!/usr/bin/env bash
# Print the CHANGELOG.md section for a version (no heading).
#   packaging/release-notes.sh 0.3.0                 -> the notes
#   packaging/release-notes.sh 0.3.0 --is-prerelease -> exit 0 if its heading says "(pre-release)"
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
version="${1:?usage: release-notes.sh <version> [--is-prerelease]}"
heading="$(grep -m1 -E "^## ${version//./\\.}( |$)" "$root/CHANGELOG.md" || true)"
[[ -n "$heading" ]] || { echo "no '## $version' section in CHANGELOG.md" >&2; exit 1; }
if [[ "${2:-}" == "--is-prerelease" ]]; then
  [[ "$heading" == *"(pre-release)"* ]]
  exit
fi
awk -v h="$heading" '$0 == h {on=1; next} /^## / {on=0} on' "$root/CHANGELOG.md"
