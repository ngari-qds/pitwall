#!/usr/bin/env bash
# Generate the Pitwall updater signing key — run ONCE, on your own trusted machine.
#
# The in-app updater only installs a build whose signature matches a public key baked into the app.
# This makes that keypair:
#   • the PUBLIC key is written into apps/desktop/src-tauri/tauri.conf.json (safe to commit);
#   • the PRIVATE key is written to ~/.tauri/pitwall_updater.key (NEVER commit it).
#
# After running this once and committing the public key, store the private key where your release
# machine (and only it) can read it — the publish script signs every release with it. Lose it and
# you can no longer ship updates that existing installs will accept, so back it up safely.
#
# Usage:  scripts/updater-keygen.sh [--force]
set -euo pipefail

cd "$(dirname "$0")/.."
conf="apps/desktop/src-tauri/tauri.conf.json"
key_dir="${TAURI_KEY_DIR:-$HOME/.tauri}"
key_path="$key_dir/pitwall_updater.key"
force=""
[ "${1:-}" = "--force" ] && force="--force"

current_pub="$(node -e 'try{process.stdout.write((require("./'"$conf"'").plugins?.updater?.pubkey)||"")}catch(e){}')"
if [ -n "$current_pub" ] && [ -z "$force" ]; then
  echo "A public key is already set in $conf."
  echo "Re-keying invalidates every existing install's ability to update. Pass --force only if you mean to."
  exit 1
fi

mkdir -p "$key_dir"
echo "Generating an updater keypair (empty password; set TAURI_KEY_DIR to change where the private key lands)…"
# --ci writes the key with no interactive password prompt.
pnpm --filter @pitwall/desktop exec tauri signer generate --ci --force -w "$key_path"

pub="$(cat "$key_path.pub")"
node -e '
  const fs = require("fs");
  const p = "'"$conf"'";
  const c = JSON.parse(fs.readFileSync(p, "utf8"));
  c.plugins = c.plugins || {};
  c.plugins.updater = c.plugins.updater || {};
  c.plugins.updater.pubkey = fs.readFileSync("'"$key_path"'.pub", "utf8").trim();
  fs.writeFileSync(p, JSON.stringify(c, null, 2) + "\n");
'

cat <<EOF

Done.
  • Public key written into $conf — commit this.
  • Private key written to $key_path — DO NOT commit it; back it up safely.

To publish releases from this machine, the publish script reads the private key from the environment:

  export TAURI_SIGNING_PRIVATE_KEY="\$(cat "$key_path")"
  export TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""     # empty, matching --ci above

Put those in your shell profile (or a GitHub Actions secret of the same names) so every release is signed.
EOF
