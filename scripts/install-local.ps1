# Builds Pitwall in release mode and installs it for the current Windows user (no administrator
# rights needed), the way scripts/install-local.sh does on Linux and macOS:
#
#   %LOCALAPPDATA%\Programs\Pitwall\pitwall.exe          the CLI (added to your user PATH)
#   %LOCALAPPDATA%\Programs\Pitwall\Pitwall.exe          the desktop app
#   Start menu and (optionally) desktop shortcuts to the app
#   PowerShell completions for the CLI, loaded from your profile
#
# Run from a PowerShell prompt in the repository:
#   powershell -ExecutionPolicy Bypass -File scripts\install-local.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\install-local.ps1 -DesktopShortcut
# Re-run it after `git pull` to update. Remove with:
#   powershell -ExecutionPolicy Bypass -File scripts\install-local.ps1 -Uninstall
#
# Needs: Rust (rustup, with the MSVC toolchain and the "Desktop development with C++" build tools),
# Node.js 22 and pnpm. WebView2 ships with Windows 10 and 11. Your data and keychain entries
# (Windows Credential Manager) are never touched by install or uninstall.
[CmdletBinding()]
param(
    [switch]$Uninstall,
    [switch]$DesktopShortcut,
    [string]$Prefix = (Join-Path $env:LOCALAPPDATA 'Programs\Pitwall')
)

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
$StartMenu = Join-Path ([Environment]::GetFolderPath('Programs')) 'Pitwall.lnk'
$Desktop = Join-Path ([Environment]::GetFolderPath('Desktop')) 'Pitwall.lnk'
$CompletionFile = Join-Path $Prefix 'pitwall-completions.ps1'
$ProfileLine = ". '$CompletionFile'"

function Say([string]$Message) { Write-Host "==> $Message" -ForegroundColor Cyan }

function Set-UserPath([string]$Dir, [bool]$Add) {
    $current = [Environment]::GetEnvironmentVariable('Path', 'User')
    $parts = @()
    if ($current) { $parts = $current.Split(';') | Where-Object { $_ -and ($_.TrimEnd('\') -ne $Dir.TrimEnd('\')) } }
    if ($Add) { $parts += $Dir }
    [Environment]::SetEnvironmentVariable('Path', ($parts -join ';'), 'User')
}

function Remove-ProfileLine {
    if (Test-Path $PROFILE) {
        $kept = Get-Content $PROFILE | Where-Object { $_ -ne $ProfileLine }
        Set-Content -Path $PROFILE -Value $kept
    }
}

if ($Uninstall) {
    foreach ($p in @($StartMenu, $Desktop)) { if (Test-Path $p) { Remove-Item $p -Force } }
    if (Test-Path $Prefix) { Remove-Item $Prefix -Recurse -Force }
    Set-UserPath $Prefix $false
    Remove-ProfileLine
    Say "Removed. Your data (%APPDATA%\Pitwall) and Credential Manager entries are untouched."
    exit 0
}

foreach ($tool in @('cargo', 'pnpm', 'node')) {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) {
        throw "$tool not found. Install Rust from https://rustup.rs, Node.js 22 from https://nodejs.org and pnpm (corepack enable), then run this again. See docs/INSTALL.md."
    }
}

Push-Location $Root
try {
    Say 'Installing JavaScript dependencies'
    pnpm install --frozen-lockfile
    if ($LASTEXITCODE -ne 0) { throw 'pnpm install failed' }

    Say 'Building the CLI (release)'
    cargo build --release --locked -p pw-cli
    if ($LASTEXITCODE -ne 0) { throw 'building the CLI failed' }

    Say 'Building the desktop app (release; takes a few minutes the first time)'
    # `tauri build` builds the web assets, then the binary with the assets embedded in it.
    pnpm --filter '@pitwall/desktop' tauri build --no-bundle
    if ($LASTEXITCODE -ne 0) { throw 'building the desktop app failed' }

    Say "Installing into $Prefix"
    New-Item -ItemType Directory -Force -Path $Prefix | Out-Null
    Copy-Item 'target\release\pitwall.exe' (Join-Path $Prefix 'pitwall.exe') -Force
    Copy-Item 'target\release\pitwall-desktop.exe' (Join-Path $Prefix 'Pitwall.exe') -Force
    Copy-Item 'apps\desktop\src-tauri\icons\icon.ico' (Join-Path $Prefix 'pitwall.ico') -Force

    $shell = New-Object -ComObject WScript.Shell
    $targets = @($StartMenu)
    if ($DesktopShortcut) { $targets += $Desktop }
    foreach ($lnk in $targets) {
        $s = $shell.CreateShortcut($lnk)
        $s.TargetPath = Join-Path $Prefix 'Pitwall.exe'
        $s.WorkingDirectory = $Prefix
        $s.IconLocation = Join-Path $Prefix 'pitwall.ico'
        $s.Description = 'Research workstation for WorldQuant BRAIN'
        $s.Save()
    }

    Set-UserPath $Prefix $true

    Say 'Installing PowerShell completions'
    & (Join-Path $Prefix 'pitwall.exe') completions powershell | Set-Content -Path $CompletionFile -Encoding UTF8
    if (-not (Test-Path $PROFILE)) { New-Item -ItemType File -Force -Path $PROFILE | Out-Null }
    if (-not (Select-String -Path $PROFILE -SimpleMatch $ProfileLine -Quiet)) { Add-Content -Path $PROFILE -Value $ProfileLine }

    Say 'Done.'
    Write-Host 'Open a new terminal so the PATH change applies, then:'
    Write-Host '  CLI:      pitwall doctor'
    Write-Host '  Desktop:  Start menu -> Pitwall'
}
finally {
    Pop-Location
}
