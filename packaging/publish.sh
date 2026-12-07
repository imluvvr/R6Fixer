#!/usr/bin/env bash
# Publish dist/ as a GitHub release (a pre-release if the CHANGELOG heading says "(pre-release)"),
# with that CHANGELOG section as its notes. Normally CI does this on a tag push; this is the manual route.
#
#   packaging/publish.sh [--dry-run]     (uses GH_TOKEN, or the token from `gh auth login`)
#
# Steps: push the current commit to a branch -> create a DRAFT release (so the in-app updater
# never sees a half-uploaded one) -> upload the four assets -> publish it. Run packaging/build.sh first. The token is read from the environment only.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
repo="${R6_REPO:-imluvvr/R6Fixer}"
branch="${R6_BRANCH:-rust-rewrite}"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)"
tag="v$version"
dry=0; [[ "${1:-}" == "--dry-run" ]] && dry=1
prerelease=false; packaging/release-notes.sh "$version" --is-prerelease && prerelease=true

assets=("dist/R6Fixer-$version-standalone-x64.exe" "dist/R6Fixer-$version-setup-x64.exe" "dist/R6Fixer-$version-x64.msi" "dist/SHA256SUMS.txt")
for f in "${assets[@]}"; do [[ -f "$f" ]] || { echo "missing $f - run packaging/build.sh" >&2; exit 1; }; done
(cd dist && sha256sum -c --quiet SHA256SUMS.txt) || { echo "dist/ does not match SHA256SUMS.txt" >&2; exit 1; }
[[ -z "$(git status --porcelain)" ]] || { echo "working tree has uncommitted changes" >&2; exit 1; }

# This version's section of CHANGELOG.md, without its heading.
notes="$(packaging/release-notes.sh "$version")"
[[ -n "$notes" ]] || { echo "empty '## $version' section in CHANGELOG.md" >&2; exit 1; }

echo "repo:    $repo"; echo "branch:  $branch ($(git rev-parse --short HEAD))"; echo "tag:     $tag ($([[ $prerelease == true ]] && echo pre-release || echo full release))"
printf 'assets:  %s\n' "${assets[@]}"
echo "notes:   $(printf '%s\n' "$notes" | wc -l) lines from CHANGELOG.md"
[[ $dry == 1 ]] && { echo "(dry run: nothing pushed)"; exit 0; }

# Token: GH_TOKEN if set, else whatever `gh auth login` stored.
if [[ -z "${GH_TOKEN:-}" ]] && command -v gh >/dev/null; then GH_TOKEN="$(gh auth token)"; fi
: "${GH_TOKEN:?set GH_TOKEN, or run gh auth login}"
api="https://api.github.com/repos/$repo"
auth=(-H "Authorization: Bearer $GH_TOKEN" -H "Accept: application/vnd.github+json" -H "X-GitHub-Api-Version: 2022-11-28")

basic="$(printf 'x-access-token:%s' "$GH_TOKEN" | base64 -w0)"
git -c "http.https://github.com/.extraheader=AUTHORIZATION: basic $basic" push "https://github.com/$repo.git" "HEAD:refs/heads/$branch"

body="$(python3 -c 'import json,sys; print(json.dumps({"tag_name":sys.argv[1],"target_commitish":sys.argv[2],"name":sys.argv[3],"body":sys.argv[4],"draft":True,"prerelease":sys.argv[5]=="true"}))' \
  "$tag" "$branch" "R6Fixer $version$([[ $prerelease == true ]] && echo ' (pre-release)')" "$notes" "$prerelease")"
release="$(curl -fsS "${auth[@]}" -X POST "$api/releases" -d "$body")"
id="$(python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])' <<<"$release")"
upload="https://uploads.github.com/repos/$repo/releases/$id/assets"

for f in "${assets[@]}"; do
  echo "uploading $(basename "$f")"
  curl -fsS "${auth[@]}" -H "Content-Type: application/octet-stream" --data-binary @"$f" "$upload?name=$(basename "$f")" >/dev/null
done

curl -fsS "${auth[@]}" -X PATCH "$api/releases/$id" -d "{\"draft\":false,\"prerelease\":$prerelease}" \
  | python3 -c 'import json,sys; r=json.load(sys.stdin); print("published:", r["html_url"], "(prerelease:", r["prerelease"], ")")'
