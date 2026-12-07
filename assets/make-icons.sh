#!/usr/bin/env bash
# Regenerate icon.ico (multi-size, for the exe/installers) and icon-256.png (window icon)
# from icon.svg.   Needs: librsvg2-bin (rsvg-convert) and imagemagick (convert).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
tmp="$(mktemp -d)"
sizes=(16 24 32 48 64 128 256)
for s in "${sizes[@]}"; do rsvg-convert -w "$s" -h "$s" icon.svg -o "$tmp/$s.png"; done
convert "${sizes[@]/%/.png}" icon.ico 2>/dev/null || (cd "$tmp" && convert "${sizes[@]/%/.png}" "$OLDPWD/icon.ico")
cp "$tmp/256.png" icon-256.png
rm -rf "$tmp"
identify icon.ico | sed 's/^/  /'
