#!/usr/bin/env pwsh
# Build, sign and publish a Pitwall release for Windows, then update the in-app updater's manifest.
# Mirror of scripts/publish-release.sh (which covers Linux and macOS). Run once on Windows.
#
# Prerequisites (once):
#   - scripts/updater-keygen.ps1 has been run and the public key committed.
#   - $env:TAURI_SIGNING_PRIVATE_KEY / $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD are set.
#   - gh auth login   (GitHub CLI, with rights to the releases repo).
#
# Usage:  scripts/publish-release.ps1 [--no-build] [--notes "what changed"] [--draft]
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')

$conf = 'apps/desktop/src-tauri/tauri.conf.json'
$releasesRepo = if ($env:PITWALL_RELEASES_REPO) { $env:PITWALL_RELEASES_REPO } else { 'sigmarift/pitwall-releases' }
$version = node -e "process.stdout.write(require('./$conf').version)"
$tag = "v$version"

$build = $true; $notes = ''; $draft = $false
for ($i = 0; $i -lt $args.Count; $i++) {
  switch ($args[$i]) {
    '--no-build' { $build = $false }
    '--draft'    { $draft = $true }
    '--notes'    { $i++; $notes = $args[$i] }
  }
}
if (-not $notes) { $notes = "Pitwall $version" }

if (-not (Get-Command gh -ErrorAction SilentlyContinue)) { Write-Error 'The GitHub CLI (gh) is required.'; exit 1 }
gh auth status *> $null; if ($LASTEXITCODE -ne 0) { Write-Error 'Sign in first: gh auth login'; exit 1 }
if ($build -and -not $env:TAURI_SIGNING_PRIVATE_KEY) { Write-Error 'TAURI_SIGNING_PRIVATE_KEY is not set - run scripts/updater-keygen.ps1.'; exit 1 }

$uarch = if ([Environment]::Is64BitOperatingSystem) { 'x86_64' } else { 'i686' }
$plat = "windows-$uarch"
$bundle = 'target/release/bundle'

if ($build) {
  Write-Host "> Installing JavaScript dependencies..."
  pnpm install --frozen-lockfile
  if ($LASTEXITCODE -ne 0) { Write-Error 'pnpm install failed.'; exit 1 }
  Write-Host "> Building and signing release bundles for $plat (updater artifacts on)..."
  $env:CARGO_INCREMENTAL = '0'
  # Pass the config patch as a file — inline JSON quoting is mangled by Windows PowerShell.
  $cfgPatch = Join-Path ([System.IO.Path]::GetTempPath()) ("pw-updater-" + [guid]::NewGuid() + ".json")
  '{"bundle":{"createUpdaterArtifacts":true}}' | Set-Content -Path $cfgPatch -NoNewline -Encoding utf8
  try {
    pnpm --filter '@pitwall/desktop' exec tauri build --config $cfgPatch
    if ($LASTEXITCODE -ne 0) { Write-Error 'tauri build failed.'; exit 1 }
  } finally {
    Remove-Item $cfgPatch -ErrorAction SilentlyContinue
  }
}

$sig = $null
foreach ($pat in @('*-setup.exe.sig', '*.msi.zip.sig', '*.nsis.zip.sig', '*.sig')) {
  # Only this version's files: the bundle folder keeps earlier builds, and an old signature here
  # would point the updater at an old build.
  $sig = Get-ChildItem -Path $bundle -Recurse -Filter $pat -ErrorAction SilentlyContinue | Where-Object { $_.Name -like "*$version*" } | Select-Object -First 1
  if ($sig) { break }
}
if (-not $sig) { Write-Error "No signed updater artifact (*.sig) for $version under $bundle. Did the signed build run (and is tauri.conf.json at $version)?"; exit 1 }
$artifact = $sig.FullName.Substring(0, $sig.FullName.Length - 4)
if (-not (Test-Path $artifact)) { Write-Error "Updater artifact missing: $artifact"; exit 1 }
$assetName = Split-Path $artifact -Leaf
$signature = (Get-Content $sig.FullName -Raw)
$url = "https://github.com/$releasesRepo/releases/download/$tag/$assetName"

$installers = Get-ChildItem -Path $bundle -Recurse -Include '*-setup.exe', '*.msi' -ErrorAction SilentlyContinue | Where-Object { $_.Name -like "*$version*" } | ForEach-Object { $_.FullName }

gh repo view $releasesRepo *> $null
if ($LASTEXITCODE -ne 0) {
  Write-Host "> Creating public releases repo $releasesRepo..."
  gh repo create $releasesRepo --public -d 'Pitwall release downloads and auto-update manifest' | Out-Null
}
# The in-app updater fetches assets with no auth, so the releases repo MUST be public — a private one
# makes every download 404 ("could not fetch a valid release JSON from the remote"). Ensure public.
if ((gh api "repos/$releasesRepo" --jq '.private' 2>$null) -eq 'true') {
  Write-Host "> $releasesRepo is private; making it public so updates and downloads work..."
  gh repo edit $releasesRepo --visibility public --accept-visibility-change-consequences *> $null
  if ($LASTEXITCODE -ne 0) { Write-Host "  Could not change it automatically - run: gh repo edit $releasesRepo --visibility public --accept-visibility-change-consequences" }
}
# Keep the releases repo's README (beginner download & install instructions) current from
# scripts/releases-README.md — the same file the sh publisher uses. This also seeds a brand-new
# repo, which the Releases API needs before a release can attach to it. Normalised to LF with a
# single trailing newline so the Linux and Windows publishers produce byte-identical content.
# Read as UTF-8 explicitly: Windows PowerShell 5.1 otherwise decodes a BOM-less file as the ANSI
# code page and uploads mojibake (an em dash becomes "â€”").
$readmeText = (([IO.File]::ReadAllText((Join-Path (Get-Location) 'scripts/releases-README.md'), [Text.Encoding]::UTF8)) -replace "`r`n", "`n") -replace "`r", "`n"
$readmeText = $readmeText.TrimEnd("`n") + "`n"
$desiredB64 = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($readmeText))
$currentRaw = (gh api "repos/$releasesRepo/contents/README.md" --jq '.content' 2>$null) -replace '\s', ''
$current = if ($currentRaw) { [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($currentRaw)) -replace "`r", '' } else { '' }
if ($current -ne $readmeText) {
  Write-Host "> Writing $releasesRepo README (install instructions)..."
  $sha = gh api "repos/$releasesRepo/contents/README.md" --jq '.sha' 2>$null
  $rargs = @('api', '-X', 'PUT', "repos/$releasesRepo/contents/README.md", '-f', 'message=Update install instructions', '-f', "content=$desiredB64")
  if ($sha) { $rargs += @('-f', "sha=$sha") }
  gh @rargs | Out-Null
}
gh release view $tag --repo $releasesRepo *> $null
if ($LASTEXITCODE -ne 0) {
  Write-Host "> Creating release $tag..."
  $create = @('release', 'create', $tag, '--repo', $releasesRepo, '--title', "Pitwall $version", '--notes', $notes)
  if ($draft) { $create += '--draft' }
  gh @create | Out-Null
}

$work = (New-Item -ItemType Directory -Force -Path (Join-Path ([System.IO.Path]::GetTempPath()) ("pw-" + [guid]::NewGuid()))).FullName
gh release download $tag --repo $releasesRepo --pattern latest.json --dir $work *> $null
$manifest = Join-Path $work 'latest.json'
if (-not (Test-Path $manifest)) { "{""version"":""$version"",""notes"":"""",""pub_date"":"""",""platforms"":{}}" | Set-Content $manifest }

$env:PW_VERSION = $version; $env:PW_NOTES = $notes; $env:PW_PLAT = $plat; $env:PW_URL = $url
$env:PW_SIG = $signature; $env:PW_DATE = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
node -e "const fs=require('fs');const p=process.argv[1];const m=JSON.parse(fs.readFileSync(p,'utf8'));m.version=process.env.PW_VERSION;m.notes=process.env.PW_NOTES;m.pub_date=process.env.PW_DATE;m.platforms=m.platforms||{};m.platforms[process.env.PW_PLAT]={signature:process.env.PW_SIG,url:process.env.PW_URL};fs.writeFileSync(p,JSON.stringify(m,null,2)+'\n');" $manifest

# De-duplicate: the updater artifact also matches the installer glob, and GitHub rejects the same
# asset name twice in one call.
$files = @($artifact) + $installers + @($manifest) | Select-Object -Unique
Write-Host "> Uploading installers and updater artifact for $plat..."
# A just-created release can 404 on uploads.github.com for a few seconds; retry with backoff.
$tries = 0
while ($true) {
  $upload = @('release', 'upload', $tag, '--repo', $releasesRepo, '--clobber') + $files
  gh @upload
  if ($LASTEXITCODE -eq 0) { break }
  $tries++
  if ($tries -ge 5) { Write-Error "Upload failed after $tries attempts."; exit 1 }
  Write-Host "  release not ready yet (GitHub sync); retrying in $($tries * 5)s..."
  Start-Sleep -Seconds ($tries * 5)
}

# Check the release as an installed app will read it: right version, this platform present, every
# file attached and every signature made for this version (retried while GitHub catches up).
$verified = $false
foreach ($wait in @(0, 5, 10, 20)) {
  Start-Sleep -Seconds $wait
  node (Join-Path $PSScriptRoot 'verify-release.mjs') $releasesRepo $tag $version $plat $assetName
  if ($LASTEXITCODE -eq 0) { $verified = $true; break }
}
if (-not $verified) { Write-Error "Publish finished but the release does not verify (see above)."; exit 1 }

Write-Host "Published Pitwall $version for $plat to $releasesRepo ($tag)."
Write-Host "  Updater artifact: $assetName"
Remove-Item -Recurse -Force $work
