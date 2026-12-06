#!/usr/bin/env pwsh
# Generate the Pitwall updater signing key - run ONCE, on your own trusted machine.
#
# The in-app updater only installs a build whose signature matches a public key baked into the app.
#   - the PUBLIC key is written into apps/desktop/src-tauri/tauri.conf.json (safe to commit);
#   - the PRIVATE key is written to ~/.tauri/pitwall_updater.key (NEVER commit it; back it up).
#
# Usage:  scripts/updater-keygen.ps1 [--force]
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')

$conf = 'apps/desktop/src-tauri/tauri.conf.json'
$keyDir = if ($env:TAURI_KEY_DIR) { $env:TAURI_KEY_DIR } else { Join-Path $HOME '.tauri' }
$keyPath = Join-Path $keyDir 'pitwall_updater.key'
$force = $args -contains '--force'

$cfg = Get-Content $conf -Raw | ConvertFrom-Json
if ($cfg.plugins.updater.pubkey -and -not $force) {
  Write-Error "A public key is already set in $conf. Re-keying invalidates every existing install's ability to update. Pass --force only if you mean to."
  exit 1
}

New-Item -ItemType Directory -Force -Path $keyDir | Out-Null
Write-Host 'Generating an updater keypair (empty password)...'
pnpm --filter '@pitwall/desktop' exec tauri signer generate --ci --force -w $keyPath

$env:PW_KEYPUB = (Get-Content "$keyPath.pub" -Raw).Trim()
node -e "const fs=require('fs');const p='$conf';const c=JSON.parse(fs.readFileSync(p,'utf8'));c.plugins=c.plugins||{};c.plugins.updater=c.plugins.updater||{};c.plugins.updater.pubkey=process.env.PW_KEYPUB;fs.writeFileSync(p,JSON.stringify(c,null,2)+'\n');"

Write-Host ''
Write-Host 'Done.'
Write-Host "  Public key  -> $conf   (commit this)"
Write-Host "  Private key -> $keyPath   (DO NOT commit; back it up safely)"
Write-Host ''
Write-Host 'To publish releases from this machine, set these first (or store as GitHub Actions secrets):'
Write-Host "  `$env:TAURI_SIGNING_PRIVATE_KEY = Get-Content '$keyPath' -Raw"
Write-Host '  $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = ""'
