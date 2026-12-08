#!/usr/bin/env bash
# End-to-end test of the auto-updater under Wine, for all three install flavors.
#
# It builds two test builds (feature `e2e`, versions X.Y.Z and X.Y.(Z+1)), serves the newer one
# from a fake GitHub on localhost, installs the older one three ways (loose exe, NSIS setup,
# MSI), and runs the real update flow: check -> download -> SHA-256 verify -> install ->
# relaunch. Passing means the relaunched new version reports `updated from <old> to <new>`.
#
# Needs everything build.sh needs, plus: wine (64- and 32-bit), xvfb, python3, mingw-w64.   Run:  xvfb-run -a packaging/e2e-update.sh
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
work="$(mktemp -d)"
trap 'kill $(jobs -p) 2>/dev/null || true; wineserver -k 2>/dev/null || true' EXIT
export WINEDEBUG=-all PATH="$PATH:/usr/lib/wine"
# `wine` (not `wine64`): the NSIS installer is a 32-bit program, so wine32 must be installed too.
WINE="$(command -v wine)"

# Wine 8 (Debian 12) lacks bcryptprimitives.dll, which Rust's std imports on Windows 10+. This
# tiny stand-in forwards ProcessPrng to RtlGenRandom. Test scaffolding only; real Windows has it.
x86_64-w64-mingw32-gcc -shared -o "$work/bcryptprimitives.dll" "$root/packaging/e2e/bcryptprimitives.c" \
  "$root/packaging/e2e/bcryptprimitives.def" -ladvapi32

old="$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -n1)"
new="${old%.*}.$((${old##*.} + 1))"
echo "== building test builds $old and $new in $work"

R6_FEATURES=e2e "$root/packaging/build.sh" >/dev/null
cp -r "$root/dist" "$work/old"

# The newer build comes from a copy of the tree with the version bumped.
mkdir "$work/src"
(cd "$root" && tar --exclude=./target --exclude=./dist --exclude=./.git -cf - .) | tar -xf - -C "$work/src"
sed -i "0,/^version = \"$old\"/s//version = \"$new\"/" "$work/src/Cargo.toml"
(cd "$work/src" && CARGO_TARGET_DIR="$root/target" cargo update -q -w --offline 2>/dev/null || true
  CARGO_TARGET_DIR="$work/target" R6_FEATURES=e2e ./packaging/build.sh >/dev/null)
mv "$work/src/dist" "$work/new"
rm -rf "$root/dist"

# --- fake GitHub -----------------------------------------------------------------------------
cat > "$work/server.py" <<PY
import http.server, json, os, sys
new = sys.argv[1]; port = int(sys.argv[2]); version = sys.argv[3]
class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        base = f"http://127.0.0.1:{port}"
        if self.path.startswith("/repos/imluvvr/R6Fixer/releases"):
            assets = [{"name": n, "size": os.path.getsize(f"{new}/{n}"), "browser_download_url": f"{base}/dl/{n}"} for n in sorted(os.listdir(new))]
            body = json.dumps([{"tag_name": f"v{version}", "draft": False, "prerelease": True, "body": "test", "html_url": base, "assets": assets}]).encode()
            ctype = "application/json"
        elif self.path.startswith("/dl/"):
            body = open(f"{new}/{self.path[4:]}", "rb").read(); ctype = "application/octet-stream"
        else:
            self.send_response(404); self.end_headers(); return
        self.send_response(200); self.send_header("Content-Type", ctype); self.send_header("Content-Length", str(len(body))); self.end_headers(); self.wfile.write(body)
http.server.ThreadingHTTPServer(("127.0.0.1", port), H).serve_forever()
PY
port=$((20000 + RANDOM % 20000))
python3 "$work/server.py" "$work/new" "$port" "$new" &
sleep 1
base="http://127.0.0.1:$port"

newexe_hash="$(sha256sum "$work/new/R6Fixer-$new-standalone-x64.exe" | cut -d' ' -f1)"
pass=0; fail=0
report() { if [[ "$1" == ok ]]; then echo "PASS  $2"; pass=$((pass + 1)); else echo "FAIL  $2"; fail=$((fail + 1)); fi; }

wait_for_result() { # <result file>
  for _ in $(seq 1 90); do [[ -s "$1" ]] && return 0; sleep 1; done; return 1
}

fresh_prefix() {
  export WINEPREFIX="$work/prefix-$1"
  "$WINE" wineboot -i >/dev/null 2>&1 || true
  cp "$work/bcryptprimitives.dll" "$WINEPREFIX/drive_c/windows/system32/"
}
pf() { echo "$WINEPREFIX/drive_c/Program Files/R6Fixer"; }

# --- 1. standalone exe, replaced in place ---------------------------------------------------
echo "== standalone"
fresh_prefix standalone
mkdir -p "$WINEPREFIX/drive_c/test"
cp "$work/old/R6Fixer-$old-standalone-x64.exe" "$WINEPREFIX/drive_c/test/r6fixer.exe"
( cd "$WINEPREFIX/drive_c/test" && "$WINE" r6fixer.exe --e2e-update "$base" ) || true
if wait_for_result "$WINEPREFIX/drive_c/test/e2e-result.txt"; then
  grep -q "updated from $old to $new" "$WINEPREFIX/drive_c/test/e2e-result.txt" && report ok "standalone: relaunched as $new" || report fail "standalone: wrong result $(cat "$WINEPREFIX/drive_c/test/e2e-result.txt")"
else report fail "standalone: no relaunch"; fi
[[ "$(sha256sum "$WINEPREFIX/drive_c/test/r6fixer.exe" | cut -d' ' -f1)" == "$newexe_hash" ]] \
  && report ok "standalone: exe on disk is the verified download" || report fail "standalone: exe was not replaced"

# --- 2. NSIS installer ------------------------------------------------------------------------
echo "== setup installer"
fresh_prefix setup
"$WINE" "$work/old/R6Fixer-$old-setup-x64.exe" /S >/dev/null 2>&1 || true
[[ "$(cat "$(pf)/.install-type" 2>/dev/null)" == nsis ]] && report ok "setup: silent install wrote the marker" || report fail "setup: install/marker missing"
( cd "$(pf)" && "$WINE" r6fixer.exe --e2e-update "$base" ) || true
if wait_for_result "$(pf)/e2e-result.txt"; then
  grep -q "updated from $old to $new" "$(pf)/e2e-result.txt" && report ok "setup: installer ran silently and the app relaunched as $new" || report fail "setup: wrong result"
else report fail "setup: no relaunch"; fi
version_key="$("$WINE" reg query 'HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall\R6Fixer' /v DisplayVersion /reg:64 2>/dev/null | tr -d '\r' | grep -o '[0-9.]*$' | tail -n1 || true)"
[[ "$version_key" == "$new" ]] && report ok "setup: Add/Remove Programs now says $new" || report fail "setup: DisplayVersion is '$version_key'"

# --- 3. MSI --------------------------------------------------------------------------------------
echo "== msi"
fresh_prefix msi
"$WINE" msiexec /i "$("$WINE" winepath -w "$work/old/R6Fixer-$old-x64.msi")" /qn >/dev/null 2>&1 || true
[[ "$(cat "$(pf)/.install-type" 2>/dev/null)" == msi ]] && report ok "msi: silent install wrote the marker" || report fail "msi: install/marker missing"
( cd "$(pf)" && "$WINE" r6fixer.exe --e2e-update "$base" ) || true
if wait_for_result "$(pf)/e2e-result.txt"; then
  grep -q "updated from $old to $new" "$(pf)/e2e-result.txt" && report ok "msi: upgrade installed and the app relaunched as $new" || report fail "msi: wrong result"
else report fail "msi: no relaunch"; fi

# --- 4. secret storage ---------------------------------------------------------------------
echo "== credential store"
out="$(cd "$work/prefix-standalone/drive_c/test" && "$WINE" r6fixer.exe --e2e-credential 2>&1 | tr -d '\r' || true)"
echo "$out"
[[ "$out" == *"persistent: true"* && "$out" == *"credential round trip ok"* ]] \
  && report ok "credentials: save / read / delete through the Windows credential API" \
  || report fail "credentials: round trip failed"

# --- 5. multiexe fix -------------------------------------------------------------------------
echo "== multiexe fix"
game="$WINEPREFIX/drive_c/test-game"   # the prefix wine is currently using
local="$WINEPREFIX/drive_c/test-local"
mkdir -p "$game/multiexe/nested" "$local/Ubisoft/r6s/multiexe" "$local/Ubisoft Game Launcher"
echo staged > "$game/multiexe/RainbowSix.exe"; echo x > "$game/multiexe/nested/x.bin"
echo "[quickboot]" > "$local/Ubisoft/r6s/R6Status.ini"; echo staged > "$local/Ubisoft/r6s/multiexe/RainbowSix.exe"
echo keep > "$local/Ubisoft Game Launcher/keep.me"
# read-only inside, as Windows programs see it
chmod a-w "$game/multiexe/RainbowSix.exe" "$game/multiexe/nested/x.bin" "$local/Ubisoft/r6s/R6Status.ini" "$local/Ubisoft/r6s/multiexe/RainbowSix.exe"
out="$(cd "$work/prefix-standalone/drive_c/test" && "$WINE" r6fixer.exe --e2e-multiexe 'C:\test-game' --e2e-local-app-data 'C:\test-local' 2>&1 | tr -d '\r' || true)"
echo "$out"
[[ ! -e "$game/multiexe" && -d "$local/Ubisoft" && -z "$(ls -A "$local/Ubisoft")" && -f "$local/Ubisoft Game Launcher/keep.me" && "$out" == *"reset complete: true"* ]] \
  && report ok "multiexe: game folder deleted, local Ubisoft folder emptied, launcher folder untouched" \
  || report fail "multiexe: reset incomplete"

echo
echo "$pass passed, $fail failed"
[[ $fail -eq 0 ]]
