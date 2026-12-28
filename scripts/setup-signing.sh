#!/usr/bin/env bash
# One-time signing setup for Pitwall, in a single step: the updater key, an optional licence key, a
# GitHub check, and the exact secrets to paste for autonomous CI releases. Run on your own machine.
#
# Usage:  scripts/setup-signing.sh
set -euo pipefail
cd "$(dirname "$0")/.."

say() { printf '\n\033[1m%s\033[0m\n' "$*"; }

say "Pitwall signing setup"

# 1. Updater signing key (required for in-app updates).
key_dir="${TAURI_KEY_DIR:-$HOME/.tauri}"
upd_key="$key_dir/pitwall_updater.key"
if [ -f "$upd_key" ]; then
  echo "  ✓ Updater key already present at $upd_key"
else
  echo "  ▶ Generating the updater signing key…"
  scripts/updater-keygen.sh
fi

# 2. Licence signing key (optional — only to require a licence to run the app).
lic_pub=""
printf '\n  Require a licence so only people you issue one to can run the app? [y/N] '
read -r want_lic || want_lic=""
if [[ "${want_lic:-}" =~ ^[Yy] ]]; then
  echo "  ▶ Making the licence signing key (building the CLI the first time may take a minute)…"
  cargo run --quiet --release -p pw-cli -- license keygen >/dev/null 2>&1 || true
  lic_pub="$(cargo run --quiet --release -p pw-cli -- license pubkey 2>/dev/null | tr -d '\r' | tail -1 || true)"
  if [ -n "$lic_pub" ]; then
    echo "  ✓ Licence public key:"
    echo "      $lic_pub"
  else
    echo "  ⚠ Could not read the licence public key — run: cargo run --release -p pw-cli -- license pubkey"
  fi
fi

# 3. GitHub CLI.
if command -v gh >/dev/null && gh auth status >/dev/null 2>&1; then
  echo "  ✓ GitHub CLI signed in"
else
  echo "  ⚠ Run 'gh auth login' so releases can be published to the public releases repo."
fi

# 4. What to do next.
say "For autonomous CI releases — repo Settings → Secrets and variables → Actions"
echo "  Secret   TAURI_SIGNING_PRIVATE_KEY           = contents of $upd_key"
echo "  Secret   TAURI_SIGNING_PRIVATE_KEY_PASSWORD  = (empty, matching the keygen default)"
echo "  Secret   RELEASES_TOKEN                      = a token with Contents: read & write on the releases repo"
[ -n "$lic_pub" ] && echo "  Variable PITWALL_LICENSE_PUBKEY            = $lic_pub"
echo "  Then: git tag v0.2.0 && git push origin v0.2.0   (CI builds + publishes every OS)"

say "To publish from this machine instead"
echo "  export TAURI_SIGNING_PRIVATE_KEY=\"\$(cat $upd_key)\""
echo "  export TAURI_SIGNING_PRIVATE_KEY_PASSWORD=\"\""
[ -n "$lic_pub" ] && echo "  export PITWALL_LICENSE_PUBKEY=\"$lic_pub\""
echo "  PITWALL_LOCK=spc-research scripts/publish-release.sh --notes \"What changed\""
echo
echo "Done. Full details: docs/RELEASING.md"
