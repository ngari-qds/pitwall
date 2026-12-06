#!/usr/bin/env bash
# Build, sign and publish a Pitwall release for THIS operating system, then update the in-app
# updater's manifest — so every installed copy can update itself with one click.
#
# Run it once per OS you ship (Linux here, macOS here, Windows via scripts/publish-release.ps1).
# Each run uploads this OS's installers and signed updater artifact to one GitHub release on the
# public releases repo, and merges this OS's entry into the shared latest.json. Source stays in the
# private repo; only built binaries and the manifest go to the public one.
#
# Prerequisites (once):
#   • scripts/updater-keygen.sh has been run and the public key committed.
#   • export TAURI_SIGNING_PRIVATE_KEY / TAURI_SIGNING_PRIVATE_KEY_PASSWORD (see that script).
#   • gh auth login   (GitHub CLI, with rights to the releases repo).
#
# Usage:  scripts/publish-release.sh [--no-build] [--notes "what changed"] [--draft]
set -euo pipefail
cd "$(dirname "$0")/.."

conf="apps/desktop/src-tauri/tauri.conf.json"
releases_repo="${PITWALL_RELEASES_REPO:-sigmarift/pitwall-releases}"
version="$(node -e 'process.stdout.write(require("./'"$conf"'").version)')"
tag="v$version"

build=1; notes=""; draft=""
while [ $# -gt 0 ]; do
  case "$1" in
    --no-build) build=0 ;;
    --draft) draft="--draft" ;;
    --notes) notes="${2:-}"; shift ;;
    --notes=*) notes="${1#--notes=}" ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done
[ -n "$notes" ] || notes="Pitwall $version"

command -v gh >/dev/null || { echo "The GitHub CLI (gh) is required." >&2; exit 1; }
gh auth status >/dev/null 2>&1 || { echo "Sign in first: gh auth login" >&2; exit 1; }
if [ "$build" = 1 ] && [ -z "${TAURI_SIGNING_PRIVATE_KEY:-}" ]; then
  echo "TAURI_SIGNING_PRIVATE_KEY is not set — run scripts/updater-keygen.sh and export it." >&2
  exit 1
fi

arch="$(uname -m)"; case "$arch" in x86_64|amd64) uarch=x86_64 ;; aarch64|arm64) uarch=aarch64 ;; *) uarch="$arch" ;; esac
case "$(uname -s)" in
  Linux)  plat="linux-$uarch" ;;
  Darwin) plat="darwin-$uarch" ;;
  *) echo "Run scripts/publish-release.ps1 on Windows; this script is for Linux and macOS." >&2; exit 1 ;;
esac
bundle="target/release/bundle"

if [ "$build" = 1 ]; then
  echo "▶ Installing JavaScript dependencies…"
  pnpm install --frozen-lockfile
  # On Arch, appimagetool's bundled strip cannot read the newer ELF sections the toolchain writes
  # ("unknown type [0x13] section .relr.dyn") and fails the AppImage build; skipping the strip avoids
  # it. The same workaround scripts/build-installers.sh uses.
  [ -f /etc/arch-release ] && export NO_STRIP="${NO_STRIP:-true}"
  echo "▶ Building and signing release bundles for $plat (updater artifacts on)…"
  CARGO_INCREMENTAL=0 pnpm --filter @pitwall/desktop exec tauri build --config '{"bundle":{"createUpdaterArtifacts":true}}'
fi

# The signed updater artifact is whatever carries a .sig next to it. Prefer the one-click installer
# form per platform; fall back to the first signature found.
pick_sig() {
  local prefer
  for prefer in '*.AppImage.tar.gz.sig' '*.AppImage.sig' '*.app.tar.gz.sig' '*-setup.exe.sig' '*.msi.zip.sig' '*.sig'; do
    local f
    # Only this version's files: the bundle folder keeps earlier builds, and an old signature
    # here would point the updater at an old build.
    f="$(find "$bundle" -type f -name "$prefer" -name "*${version}*" 2>/dev/null | head -n1)"
    [ -n "$f" ] && { printf '%s' "$f"; return 0; }
  done
  return 1
}
sig="$(pick_sig || true)"
[ -n "$sig" ] || { echo "No signed updater artifact (*.sig) for $version under $bundle. Did the signed build run (and is tauri.conf.json at $version)?" >&2; exit 1; }
artifact="${sig%.sig}"
[ -f "$artifact" ] || { echo "Updater artifact missing for signature: $artifact" >&2; exit 1; }
asset_name="$(basename "$artifact")"
signature="$(cat "$sig")"
url="https://github.com/$releases_repo/releases/download/$tag/$asset_name"

# The installers people download by hand (every bundle this OS produced for this version — never a
# leftover from an earlier build), plus the updater artifact.
mapfile -t installers < <(find "$bundle" -type f \( -name '*.AppImage' -o -name '*.deb' -o -name '*.rpm' -o -name '*.dmg' -o -name '*-setup.exe' -o -name '*.msi' \) -name "*${version}*" 2>/dev/null)

# Make sure the public releases repo and the release exist.
gh repo view "$releases_repo" >/dev/null 2>&1 || {
  echo "▶ Creating public releases repo $releases_repo…"
  gh repo create "$releases_repo" --public -d "Pitwall release downloads and auto-update manifest" >/dev/null
}
# The in-app updater fetches assets with no auth, so the releases repo MUST be public — a private one
# makes every download 404 ("could not fetch a valid release JSON from the remote"). Ensure public.
if [ "$(gh api "repos/$releases_repo" --jq '.private' 2>/dev/null)" = "true" ]; then
  echo "▶ $releases_repo is private; making it public so updates and downloads work…"
  gh repo edit "$releases_repo" --visibility public --accept-visibility-change-consequences >/dev/null \
    || echo "  Could not change it automatically — run: gh repo edit $releases_repo --visibility public --accept-visibility-change-consequences" >&2
fi
# Keep the releases repo's README (beginner download & install instructions) current from
# scripts/releases-README.md — a single source both the sh and ps1 publishers use. This also seeds a
# brand-new repo, which the Releases API needs before a release can attach to it. Content is compared
# as text (CR-stripped) so Linux and Windows publishes never fight over line endings.
desired_md="$(tr -d '\r' < scripts/releases-README.md)"
readme_b64="$(printf '%s\n' "$desired_md" | base64 | tr -d '\n')"
current_md="$(gh api "repos/$releases_repo/contents/README.md" --jq '.content' 2>/dev/null | base64 -d 2>/dev/null | tr -d '\r' || true)"
if [ "$current_md" != "$desired_md" ]; then
  echo "▶ Writing $releases_repo README (install instructions)…"
  sha="$(gh api "repos/$releases_repo/contents/README.md" --jq '.sha' 2>/dev/null || true)"
  if [ -n "$sha" ]; then
    gh api -X PUT "repos/$releases_repo/contents/README.md" -f message="Update install instructions" -f content="$readme_b64" -f sha="$sha" >/dev/null
  else
    gh api -X PUT "repos/$releases_repo/contents/README.md" -f message="Add install instructions" -f content="$readme_b64" >/dev/null
  fi
fi
if ! gh release view "$tag" --repo "$releases_repo" >/dev/null 2>&1; then
  echo "▶ Creating release $tag on $releases_repo…"
  gh release create "$tag" --repo "$releases_repo" --title "Pitwall $version" --notes "$notes" $draft >/dev/null
fi

# Merge this platform into latest.json (download the existing one so other OSes' entries survive).
work="$(mktemp -d)"; trap 'rm -rf "$work"' EXIT
gh release download "$tag" --repo "$releases_repo" --pattern latest.json --dir "$work" 2>/dev/null || true
[ -f "$work/latest.json" ] || printf '{"version":"%s","notes":"","pub_date":"","platforms":{}}' "$version" > "$work/latest.json"

PW_VERSION="$version" PW_NOTES="$notes" PW_PLAT="$plat" PW_URL="$url" PW_SIG="$signature" \
PW_DATE="$(date -u +%Y-%m-%dT%H:%M:%SZ)" node -e '
  const fs = require("fs");
  const p = process.argv[1];
  const m = JSON.parse(fs.readFileSync(p, "utf8"));
  m.version = process.env.PW_VERSION;
  m.notes = process.env.PW_NOTES;
  m.pub_date = process.env.PW_DATE;
  m.platforms = m.platforms || {};
  m.platforms[process.env.PW_PLAT] = { signature: process.env.PW_SIG, url: process.env.PW_URL };
  fs.writeFileSync(p, JSON.stringify(m, null, 2) + "\n");
' "$work/latest.json"

# One upload list, de-duplicated: the updater artifact also matches the installer glob (e.g. the
# AppImage), and GitHub rejects the same asset name twice in one call.
declare -A seen=()
uploads=()
for f in "$artifact" "${installers[@]}" "$work/latest.json"; do
  [ -n "$f" ] && [ -z "${seen[$f]:-}" ] && { seen[$f]=1; uploads+=("$f"); }
done

echo "▶ Uploading installers and updater artifact for $plat…"
# A just-created release can 404 on uploads.github.com for a few seconds (the two hosts sync
# lazily), so retry with backoff.
tries=0
until gh release upload "$tag" --repo "$releases_repo" --clobber "${uploads[@]}"; do
  tries=$((tries + 1))
  [ "$tries" -ge 5 ] && { echo "Upload failed after $tries attempts." >&2; exit 1; }
  echo "  release not ready yet (GitHub sync); retrying in $((tries * 5))s…" >&2
  sleep $((tries * 5))
done

# Check the release as an installed app will read it: right version, this platform present, every
# file attached and every signature made for this version (GitHub can take a moment to serve the
# new latest.json, so a failed check is retried before giving up).
verified=0
for wait in 0 5 10 20; do
  sleep "$wait"
  if node "$(dirname "$0")/verify-release.mjs" "$releases_repo" "$tag" "$version" "$plat" "$asset_name"; then
    verified=1
    break
  fi
done
[ "$verified" = 1 ] || { echo "Publish finished but the release does not verify (see above)." >&2; exit 1; }

echo "✓ Published Pitwall $version for $plat to $releases_repo ($tag)."
echo "  Updater artifact: $asset_name"
echo "  Run this on each other OS to add its build to the same release."
