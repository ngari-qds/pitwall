
# Builds Pitwall's Windows installers on this computer and puts them, with the CLI and checksums,
# in installers/ — the files to give to other people (no source code is in them):
#
#   Pitwall_<version>_x64-setup.exe     the installer to share: installs for the user, no admin
#   Pitwall_<version>_x64_en-US.msi     the same as an MSI, for managed machines
#   pitwall-cli-windows-x64.zip         the command-line tool
#   SHA256SUMS.txt                      so they can check the files arrived intact
#
# Run from a PowerShell prompt in the repository:
#   powershell -ExecutionPolicy Bypass -File scripts\build-installers.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\build-installers.ps1 -Bundles nsis
#   powershell -ExecutionPolicy Bypass -File scripts\build-installers.ps1 -NoDeps
#
# Needs Rust (MSVC toolchain, with Visual Studio's C++ build tools), Node.js 22 and pnpm;
# Python with NumPy runs Python alphas locally.
#
# Unsigned installers make Windows SmartScreen ask "Run anyway" once;
# see docs/INSTALL.md for signing them.

[CmdletBinding()]
param(
    [string]$Bundles = 'nsis,msi',
    [switch]$NoDeps
)

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot

function Say([string]$Message) {
    Write-Host "==> $Message" -ForegroundColor Cyan
}

function Have([string]$Tool) {
    return [bool](Get-Command $Tool -ErrorAction SilentlyContinue)
}

function Refresh-Path {
    $machinePath = [Environment]::GetEnvironmentVariable('Path', 'Machine')
    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')

    $env:Path = "$machinePath;$userPath"

    $cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'

    if (Test-Path $cargoBin) {
        $env:Path = "$cargoBin;$env:Path"
    }
}

function Winget-Install([string]$Id, [string]$Extra = '') {
    Say "Installing $Id (winget)"

    $wargs = @(
        'install',
        '--id', $Id,
        '-e',
        '--accept-package-agreements',
        '--accept-source-agreements'
    )

    if ($Extra) {
        $wargs += @('--override', $Extra)
    }

    & winget @wargs

    if ($LASTEXITCODE -ne 0 -and $LASTEXITCODE -ne -1978335189) {
        throw "winget could not install $Id (exit code $LASTEXITCODE)"
    }

    Refresh-Path
}

# ------------------------------------------------------------
# Dependency installation
# ------------------------------------------------------------

if (-not $NoDeps) {

    if (-not (Have 'winget')) {
        Write-Warning 'winget is not available: install missing dependencies manually (docs/INSTALL.md), or update App Installer from the Microsoft Store.'
    }
    else {

        $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'

        $hasCpp = $false

        if (Test-Path $vswhere) {
            $vsPath = & $vswhere -products '*' `
                -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 `
                -property installationPath

            $hasCpp = ($LASTEXITCODE -eq 0 -and $vsPath)
        }

        if (-not $hasCpp) {
            Winget-Install 'Microsoft.VisualStudio.2022.BuildTools' '--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended'
        }

        if (-not (Have 'rustup')) {
            Winget-Install 'Rustlang.Rustup'
        }

        if (-not (Have 'node')) {
            Winget-Install 'OpenJS.NodeJS.LTS'
        }

        if (-not (Have 'python')) {
            Winget-Install 'Python.Python.3.12'
        }

        Refresh-Path

        # Check Python NumPy without redirecting native stderr.
        if (Have 'python') {
            & python -c 'import numpy'

            if ($LASTEXITCODE -ne 0) {
                Say 'Installing NumPy'
                & python -m pip install --user numpy

                if ($LASTEXITCODE -ne 0) {
                    throw 'NumPy installation failed.'
                }
            }
        }

        # Install the package-manager version specified in package.json.
        if (-not (Have 'pnpm')) {

            $pnpm = (
                (Get-Content (Join-Path $Root 'package.json') -Raw |
                    ConvertFrom-Json).packageManager -replace '^pnpm@', ''
            )

            if (-not $pnpm) {
                throw 'package.json does not specify a pnpm version.'
            }

            Say "Installing pnpm $pnpm"

            if (Have 'corepack') {
                & corepack enable

                if ($LASTEXITCODE -ne 0) {
                    throw 'Corepack enable failed.'
                }

                & corepack prepare "pnpm@$pnpm" --activate

                if ($LASTEXITCODE -ne 0) {
                    throw 'Corepack pnpm preparation failed.'
                }
            }
            else {
                & npm install -g "pnpm@$pnpm"

                if ($LASTEXITCODE -ne 0) {
                    throw 'pnpm installation failed.'
                }
            }

            Refresh-Path
        }

        # Verify Rust toolchain.
        # Do not redirect stderr: PowerShell 5.1 can interpret native
        # executable stderr as NativeCommandError even on exit code 0.
        if (Have 'rustup') {

            Push-Location $Root

            try {
                Say 'Verifying Rust toolchain'

                & rustup toolchain install

                if ($LASTEXITCODE -ne 0) {
                    throw "Rust toolchain installation failed with exit code $LASTEXITCODE"
                }
            }
            finally {
                Pop-Location
            }
        }
    }
}

# ------------------------------------------------------------
# Verify required build tools
# ------------------------------------------------------------

foreach ($tool in @('cargo', 'pnpm', 'node')) {

    if (-not (Have $tool)) {
        throw "$tool not found. Install Rust, Node.js 22 and pnpm first; see docs/INSTALL.md."
    }
}

# ------------------------------------------------------------
# Build installers and CLI
# ------------------------------------------------------------

Push-Location $Root

try {

    Say 'Installing JavaScript dependencies'

    & pnpm install --frozen-lockfile

    if ($LASTEXITCODE -ne 0) {
        throw 'pnpm install failed.'
    }

    Say "Building the desktop app and its installers ($Bundles); the first time takes a while"

    & pnpm --filter '@pitwall/desktop' tauri build --bundles $Bundles

    if ($LASTEXITCODE -ne 0) {
        throw 'Building the installers failed.'
    }

    # --------------------------------------------------------
    # Build CLI
    # --------------------------------------------------------

    Say 'Building the CLI'

    & cargo build --release --locked -p pw-cli

    if ($LASTEXITCODE -ne 0) {
        throw 'Building the CLI failed.'
    }

    # --------------------------------------------------------
    # Collect output
    # --------------------------------------------------------

    Say 'Collecting installer files'

    $out = Join-Path $Root 'installers'

    if (Test-Path $out) {
        Remove-Item $out -Recurse -Force
    }

    New-Item -ItemType Directory -Force -Path $out | Out-Null

    $installerFiles = @(
        'target\release\bundle\nsis\*.exe',
        'target\release\bundle\msi\*.msi'
    )

    foreach ($pattern in $installerFiles) {

        Get-ChildItem -Path $pattern -ErrorAction SilentlyContinue |
            ForEach-Object {
                Copy-Item $_.FullName $out -Force
            }
    }

    # Confirm at least one installer was generated.
    if (-not (Get-ChildItem $out -File)) {
        throw 'No installer files were found. Check the Tauri build output.'
    }

    # --------------------------------------------------------
    # Package CLI
    # --------------------------------------------------------

    Say 'Packaging CLI'

    $cli = Join-Path $Root 'target\release\pitwall.exe'

    if (-not (Test-Path $cli)) {
        throw "CLI executable not found: $cli"
    }

    Compress-Archive `
        -Path $cli `
        -DestinationPath (Join-Path $out 'pitwall-cli-windows-x64.zip') `
        -Force

    # --------------------------------------------------------
    # Generate checksums
    # --------------------------------------------------------

    Say 'Generating SHA256 checksums'

    Get-ChildItem $out -File |
        Where-Object { $_.Name -ne 'SHA256SUMS.txt' } |
        ForEach-Object {
            '{0}  {1}' -f `
                (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower(), `
                $_.Name
        } |
        Set-Content -Path (Join-Path $out 'SHA256SUMS.txt') -Encoding ASCII

    # --------------------------------------------------------
    # Final report
    # --------------------------------------------------------

    Say 'Done. Give these files to others:'

    Get-ChildItem $out -File |
        Format-Table Name, @{
            Label = 'MB'
            Expression = {
                [math]::Round($_.Length / 1MB, 1)
            }
        } -AutoSize

}
finally {
    Pop-Location
}