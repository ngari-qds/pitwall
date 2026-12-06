# Installing and distributing Pitwall

Pitwall runs on Linux, macOS and Windows: the desktop app and the `pitwall` CLI, from the same code.
Install it in one of two ways:

- **Install a built release.** Best for most people, and the way to give Pitwall to others.
- **Build it on your own machine from source** with the install script for your system.

## Building installers to give to others

The people you give Pitwall to get installers only: compiled programs with no source code in them
(see [Distributing builds without the code](#distributing-builds-without-the-code)). There are two
ways to make them. Neither needs a Mac.

### A. On GitHub (recommended)

1. In the repository on GitHub, open **Actions → Release → Run workflow**.
2. Choose:
   - **platforms**: **windows-and-linux** (the default), **windows**, **linux**, or **all**. **all** adds macOS, built on GitHub's Macs, so you still need no Mac.
   - **runner**: **github** to build on GitHub's machines, or **self-hosted** to build on your own computer (see [Building on your own computer through Actions](#building-on-your-own-computer-through-actions)).
3. Wait for the run to finish, about 20 to 30 minutes the first time.
4. Download the installers from either place:
   - The run's page, under **Artifacts**: `pitwall-installers-windows`, `pitwall-installers-linux` and the CLI.
   - **Releases**, where a draft named *Pitwall build N* holds the same files.

**If every job fails within a few seconds with no log,** GitHub did not start it. The usual cause
is that the account's Actions minutes for private repositories are used up for the month, or
that its spending limit is $0. Check under your GitHub account: **Settings → Billing and plans**
(*Plans and usage* for the minutes, *Budgets and alerts* for the limit). Then do one of these:

- Wait for the monthly reset.
- Allow some paid minutes.
- Build on your own computer through Actions (below), which uses no minutes.

On each push, CI now runs only on Linux, and skips pushes that change only docs. Windows and macOS
count double and ten times, so they run only when you ask for them (**Actions → CI → Run workflow
→ all platforms**).

#### Building on your own computer through Actions

Your own Windows PC (or Linux computer) can run the Release workflow. It then builds the
installers itself and attaches them to the draft release the same way, and uses none of GitHub's
minutes.

1. Install what a build needs, once:
   - **Windows:** Rust from <https://rustup.rs> (with Visual Studio's "Desktop development with C++" build tools when it offers them), Node.js 22, and Git.
   - **Linux:** run `scripts/setup-deps.sh` once (it installs the build packages with your distribution's package manager, Rust, Node.js and pnpm).
2. Register the computer as a runner. In the repository, open **Settings → Actions → Runners →
   New self-hosted runner**, pick the operating system, and run the commands GitHub shows, in a
   folder of its own (for example `C:\actions-runner`). Keep the default labels:
   `self-hosted` plus `Windows` or `Linux`.
3. Start it with `run.cmd` (Windows) or `./run.sh` (Linux). It waits for work. Leave it running
   while a build runs, and close it afterwards if you like.
4. Run **Actions → Release → Run workflow** with **runner: self-hosted**. A Windows runner can
   build only **windows**, and a Linux runner only **linux**.

Pushing a version tag builds every platform and names the draft after the version:

```sh
git tag v0.1.0 && git push origin v0.1.0
```

Nothing is public until you publish the draft, and in a private repository the installers stay
private. Raise `version` in `apps/desktop/src-tauri/tauri.conf.json` for each new release, so
installers update an existing installation in place.

### B. On your own computer

**Windows**, in PowerShell from the repository folder (prerequisites are under
[Windows](#windows) below):

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-installers.ps1
```

**Linux** (the packages to install first are listed at the top of the script):

```sh
scripts/build-installers.sh
```

Each script writes everything to share into `installers/` (which git ignores):

| File | For |
| --- | --- |
| `Pitwall_x.y.z_x64-setup.exe` | Windows. **The one to send to most people.** |
| `Pitwall_x.y.z_x64_en-US.msi` | Windows machines managed by IT. |
| `Pitwall_x.y.z_amd64.deb` | Debian, Ubuntu, Mint. |
| `Pitwall-x.y.z-1.x86_64.rpm` | Fedora, openSUSE. |
| `Pitwall_x.y.z_amd64.AppImage` | Any Linux. |
| `pitwall-x.y.z-1-x86_64.pkg.tar.zst` | Arch, Manjaro, EndeavourOS, CachyOS (built only when the build runs on an Arch-based system). |
| `pitwall-cli-…` | The command-line tool, for those who want it. |
| `SHA256SUMS.txt` | Checksums, so people can check the files arrived intact. |

A Windows build makes only the Windows installers, and a Linux build only the Linux ones.

### What the people you give it to do

- **Install.**
  - Windows: run the `.exe`. It installs for their own user, with no administrator rights. An unsigned build makes SmartScreen say "Windows protected your PC": they click **More info → Run anyway** once. Signing the build (below) removes this.
  - Linux: `sudo apt install ./Pitwall_….deb` (Debian, Ubuntu), `sudo dnf install ./Pitwall-….rpm` (Fedora; `sudo zypper install` on openSUSE), `sudo pacman -U ./pitwall-….pkg.tar.zst` (Arch-based), or make the AppImage executable and run it on any distribution.
- **Sign in with their own BRAIN account.** Their sign-in, their AI keys and their research stay on their own computer, in its credential store and data folder. Nothing is shared with you or anyone else.
- **Update** by installing a newer build over the old one. Their data stays.

## 1. Installing a built release

The **Release** workflow (`.github/workflows/release.yml`, see above) builds the installers and
puts them on a *draft* GitHub release. Nothing is public until you publish the draft.

| System | Download | Install |
| --- | --- | --- |
| Windows 10/11 | `Pitwall_x.y.z_x64-setup.exe` (or the `.msi`) | Run it. It installs for your user; no administrator rights needed with the `.exe`. |
| macOS (Apple silicon) | `Pitwall_x.y.z_aarch64.dmg` | Open it and drag Pitwall to Applications. |
| macOS (Intel) | `Pitwall_x.y.z_x64.dmg` | The same. |
| Linux (Debian, Ubuntu) | `Pitwall_x.y.z_amd64.deb` | `sudo apt install ./Pitwall_x.y.z_amd64.deb` |
| Linux (Fedora, openSUSE) | `Pitwall-x.y.z-1.x86_64.rpm` | `sudo dnf install ./Pitwall-x.y.z-1.x86_64.rpm` |
| Linux (any) | `Pitwall_x.y.z_amd64.AppImage` | `chmod +x` it and run it. |
| CLI only | `pitwall-cli-<target>.tar.gz` / `.zip` | Unpack it and put `pitwall` (`pitwall.exe`) on your PATH. |

WebView2, which the Windows app uses, is part of Windows 10 and 11. On Linux the packages pull in
WebKitGTK and the Secret Service client; see [Linux desktop notes](#linux-desktop-notes) for the
keychain, the icon and GPU workarounds.

### Removing it

The desktop app uninstalls like any other, the same way it installs.

| System | How |
| --- | --- |
| Windows (`.exe`) | **Settings → Apps → Installed apps → Pitwall → Uninstall**, or the *Uninstall Pitwall* entry in the Start menu. The NSIS installer registers an uninstaller in Add/Remove Programs (`installMode: both`, so a per-user or a per-machine install both uninstall cleanly). |
| Windows (`.msi`) | The same Settings → Apps list, or `msiexec /x Pitwall_x.y.z_x64_en-US.msi`. |
| macOS | Drag **Pitwall** from Applications to the Trash. |
| Linux (`.deb`) | `sudo apt remove pitwall` |
| Linux (`.rpm`) | `sudo dnf remove pitwall` |
| Linux (AppImage) | Delete the AppImage file. |

Uninstalling removes the app, not your research: the account database, settings and licence live in
your user profile (`%APPDATA%\app.pitwall.desktop` on Windows, `~/Library/Application Support/app.pitwall.desktop`
on macOS, `~/.local/share/app.pitwall.desktop` on Linux) and are left in place, so a reinstall picks
up where you left off. Delete that folder by hand to remove them too.

### Updating from inside the app

Installing a newer package over an older one updates in place and keeps your data (the table above's
install step, with the new version's file). To let the app check for and apply updates itself, Tauri's
updater needs two things you control: a release host it can read a signed `latest.json` from, and your
own signing key (the private half signs each build, the public half is pinned in the app). To turn it
on:

1. Generate a key pair once: `pnpm tauri signer generate -w ~/.pitwall/updater.key`. Keep the private
   key secret; its password goes in the `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` build secret.
2. In `apps/desktop/src-tauri/tauri.conf.json`, add the updater plugin with your public key and the
   URL your releases are served from, and set `"bundle": { "createUpdaterArtifacts": true }` so each
   build also emits the signed update artifacts:
   ```json
   "plugins": {
     "updater": {
       "endpoints": ["https://your-host/pitwall/latest.json"],
       "pubkey": "<the public key printed above>"
     }
   }
   ```
3. Add the `tauri-plugin-updater` crate and `@tauri-apps/plugin-updater` package, and call the updater
   on launch (check, then download-and-install with a restart prompt).

Until a host and key are provided this stays off, because a build cannot sign updates without them;
the in-place package update above is the supported path meanwhile.

## 2. Building it on your own machine

### Prerequisites, once

```sh
scripts/setup-deps.sh --check   # what is missing (changes nothing)
scripts/setup-deps.sh           # install it
```

On Linux it uses your distribution's own package manager: **pacman** (Arch, Manjaro, EndeavourOS,
CachyOS…), **apt** (Debian, Ubuntu, Mint, Pop!_OS…), **dnf** (Fedora and the RHEL family) or
**zypper** (openSUSE). On macOS it uses Homebrew. It installs only what is missing and never upgrades
the whole system. The build and install scripts below run it for you first (`--no-deps` skips it).

| | Build tools | Used by the app |
| --- | --- | --- |
| Linux | the WebKitGTK 4.1, GTK 3, libsoup 3 and librsvg development packages, D-Bus, OpenSSL, rustup with the pinned toolchain, Node.js 22+, pnpm | the Secret Service client (keychain), Python 3 + NumPy (Python alphas run locally), poppler (the research agents read PDFs), a Chromium-family browser if you have none (pages the agents render) |
| macOS | the Xcode command line tools (`xcode-select --install`, checked), rustup, Node.js and pnpm (Homebrew) | Python + NumPy, poppler (Homebrew) |
| Windows | with winget (`scripts\build-installers.ps1`): Visual Studio's C++ build tools, rustup, Node.js LTS, pnpm | Python 3.12 + NumPy; Edge, already part of Windows, renders pages for the agents |

Another Linux distribution (Void, Alpine, NixOS, Gentoo…)? Install the equivalents yourself (Tauri's
list: <https://v2.tauri.app/start/prerequisites/>), then run the scripts with `--no-deps`. Every
script works on any distribution once the tools are there; only the package formats differ.

### Install on this machine as a package (recommended on Linux)

```sh
scripts/install-package.sh
```

It builds your distribution's own package and installs it with its package manager, so Pitwall is
installed, updated and removed like any other app:

| Distribution | Package | Remove |
| --- | --- | --- |
| Arch-based | `pitwall-x.y.z-1-x86_64.pkg.tar.zst` (`packaging/arch/PKGBUILD`) | `sudo pacman -R pitwall` |
| Debian, Ubuntu and derivatives | `Pitwall_x.y.z_amd64.deb` | `sudo apt remove pitwall` |
| Fedora, openSUSE | `Pitwall-x.y.z-1.x86_64.rpm` | `sudo dnf remove pitwall` / `sudo zypper remove pitwall` |
| Anything else | the AppImage, in `~/Applications`, with a menu entry | the command the script prints |

With the `.deb` and `.rpm`, the CLI (`pitwall`) and the desktop launcher with the GPU workarounds
(`pitwall-app`) go to `/usr/local/bin` beside the package. A copy installed for your user with
`install-local.sh` is removed first, so it cannot hide the package on `PATH`. Your data, BRAIN session
and API keys are kept. To update: `git pull && scripts/install-package.sh`.

### Build installers for others, per device

The files land in `installers/`:

| Device | Command | You get | Install it |
| --- | --- | --- | --- |
| Arch-based | `scripts/build-installers.sh pacman` | `pitwall-x.y.z-1-x86_64.pkg.tar.zst` | `sudo pacman -U installers/pitwall-*.pkg.tar.zst` |
| Debian, Ubuntu, Mint, Pop!_OS | `scripts/build-installers.sh deb` | `Pitwall_x.y.z_amd64.deb` | `sudo apt install ./installers/Pitwall_*_amd64.deb` |
| Fedora, openSUSE | `scripts/build-installers.sh rpm` | `Pitwall-x.y.z-1.x86_64.rpm` | `sudo dnf install ./installers/Pitwall-*.rpm` |
| Any Linux | `scripts/build-installers.sh appimage` | `Pitwall_x.y.z_amd64.AppImage` | `chmod +x` it and run it |
| macOS | `scripts/build-installers.sh` | `Pitwall_x.y.z_<arch>.dmg`, `Pitwall.app.tar.gz` | open the `.dmg`, drag Pitwall to Applications |
| Windows 10/11 | `powershell -ExecutionPolicy Bypass -File scripts\build-installers.ps1` | `Pitwall_x.y.z_x64-setup.exe`, `.msi` | run the `.exe` |

With no argument, `build-installers.sh` builds every format for the system it runs on (on an
Arch-based system the pacman package too). The packages declare what the app uses at run time: the
pacman package depends on `python`, `python-numpy` and `poppler` (Chromium optional), the `.deb` and
`.rpm` on Python with NumPy and poppler's utilities (Chromium and GNOME Keyring recommended). Without
Python, Pitwall still checks and simulates Python alphas; only running them locally needs it
(Workbench → Python alpha → Set up NumPy for Pitwall makes its own environment).

**Packaging for another distribution.** The pieces are distribution-neutral: build with
`cargo build --release --locked -p pw-cli` and `pnpm --filter @pitwall/desktop tauri build --no-bundle`,
then install `target/release/pitwall` and `packaging/linux/pitwall-app` to `bin/`,
`target/release/pitwall-desktop` to `lib/pitwall/`, and run
`packaging/linux/install-desktop.sh --prefix /usr --destdir "$pkgdir"` for the menu entry and the icon
at every size. `packaging/arch/PKGBUILD` is a complete example.

### Install for your user only (no package)

These scripts build the CLI and the desktop app in release mode and install them for your user
only, with no root or administrator rights. Run one again after `git pull` to update.
Uninstalling leaves your data and saved sign-ins alone.

### Linux

```sh
scripts/install-local.sh              # install or update
scripts/install-local.sh --uninstall  # remove
```

It installs what is missing first (`scripts/setup-deps.sh`; `--no-deps` skips that), on any
distribution. It installs to:
- `~/.local/bin/pitwall`, the CLI.
- `~/.local/bin/pitwall-app`, the desktop launcher, which applies the GPU workarounds Linux needs.
- `~/.local/share/applications/pitwall.desktop` and the icon at every size, so Pitwall appears in your app menu, dock and taskbar with its icon.
- Shell completions.

Use this or a package, not both: `~/.local/bin` usually comes first on `PATH`, so this copy would hide
a package (`scripts/install-package.sh` removes it first).

### macOS

```sh
xcode-select --install                # once, for the compilers
scripts/install-local.sh              # install or update
scripts/install-local.sh --uninstall  # remove
```

It installs what is missing first with Homebrew (`scripts/setup-deps.sh`). The script installs:
- `~/Applications/Pitwall.app`, which Launchpad and Spotlight find. It is signed ad hoc on your Mac, so Gatekeeper and the keychain recognise it.
- `~/.local/bin/pitwall`, the CLI.
- zsh, bash and fish completions.

### Windows

In PowerShell, from the repository folder:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\install-local.ps1                   # install or update
powershell -ExecutionPolicy Bypass -File scripts\install-local.ps1 -DesktopShortcut  # also a desktop shortcut
powershell -ExecutionPolicy Bypass -File scripts\install-local.ps1 -Uninstall        # remove
```

You need:
- Rust from <https://rustup.rs>, with the MSVC toolchain. Its installer offers Visual Studio's "Desktop development with C++" build tools.
- Node.js 22 from <https://nodejs.org>.
- pnpm (`corepack enable`).

The script installs both programs to `%LOCALAPPDATA%\Programs\Pitwall`, puts that folder on your
user PATH, adds a Start menu shortcut, and loads PowerShell completions from your profile. Open a
new terminal afterwards so the PATH change applies.

### Other devices

- **ARM Linux** (a Raspberry Pi 5, ARM laptops): build from source with `install-local.sh`. The code has no x86-only parts.
- **Phones and tablets**: not supported. Pitwall is a desktop workstation.

## Linux desktop notes

**The icon in the dock, taskbar and launcher.** Pitwall names itself `pitwall` to the desktop: its
Wayland app id and its X11 `WM_CLASS` are `pitwall`, and every install puts a `pitwall.desktop` entry
with `Icon=pitwall` and `StartupWMClass=pitwall`, with the icon at 16 to 512 pixels and as an SVG.
Docks and taskbars (GNOME, KDE Plasma, XFCE, Cinnamon, Hyprland's and Sway's bars) match the running
window to that entry and show its icon. If an old install left another entry behind, remove it
(`scripts/install-local.sh --uninstall`, or your package manager), then log out and back in so the
desktop rereads its menu. On a tiling compositor, window rules match the class `pitwall`, for example
Hyprland's `windowrule = float on, center on, match:class ^(pitwall)$` (the syntax varies by version:
check `hyprctl version`) or Sway's `for_window [app_id="pitwall"] floating enable`.

**Window size.** The window opens maximized and needs at least 960 × 600. Tiling compositors enforce a
minimum size only for floating windows, so give Pitwall a workspace of its own or make it float.

### The keychain on Linux

Pitwall keeps your BRAIN session and API keys in the **Secret Service** (GNOME Keyring, KWallet,
KeePassXC). If it is unavailable, signing in still works, but only until the app or command exits.
`pitwall doctor` and `scripts/setup-deps.sh --check` both test it by storing, reading back and
removing a secret. To check by hand:

```bash
printf hello | secret-tool store --label='pitwall test' service pitwall-test account me \
  && secret-tool lookup service pitwall-test account me \
  && secret-tool clear service pitwall-test account me      # prints: hello
```

If it fails:

- **No default collection** (`cat ~/.local/share/keyrings/default` prints nothing). Create one with
  your desktop's keyring tool (GNOME's *Passwords and Keys*, `seahorse`), or by hand:

  ```bash
  mkdir -p ~/.local/share/keyrings && chmod 700 ~/.local/share/keyrings
  [ -f ~/.local/share/keyrings/Default_keyring.keyring ] || printf '[keyring]\ndisplay-name=Default keyring\nctime=%s\nmtime=0\nlock-on-idle=false\nlock-after=false\n' "$(date +%s)" > ~/.local/share/keyrings/Default_keyring.keyring
  chmod 600 ~/.local/share/keyrings/Default_keyring.keyring
  echo Default_keyring > ~/.local/share/keyrings/default
  pkill -f '[g]nome-keyring-daemon'   # it restarts on demand and reads the new default
  ```

- **Over SSH or in a TTY** there is no session bus (`echo $DBUS_SESSION_BUS_ADDRESS` is empty): run
  Pitwall from a terminal inside your desktop session.

A keyring with no password is stored unencrypted (protected by file permissions and disk encryption);
`pitwall doctor` reports it as `! keyring at rest`. Give the keyring a password in `seahorse` to
encrypt it, or sign in with `pitwall login --no-remember` so your password is never stored.

### Blank window

A blank or white window, flicker, or `Gdk-Message: Error 71 (Protocol error)` comes from WebKitGTK's
GPU renderer. On NVIDIA, `pitwall-app` already sets `__NV_DISABLE_EXPLICIT_SYNC=1` and
`WEBKIT_DISABLE_DMABUF_RENDERER=1`. On any GPU, escalate one step at a time:

```bash
PITWALL_RENDER=safe pitwall-app    # no DMA-BUF renderer
PITWALL_RENDER=cpu  pitwall-app    # + software painting
PITWALL_RENDER=x11  pitwall-app    # + XWayland (add GDK_SCALE=1 if the window is the wrong size)
PITWALL_RENDER=none pitwall-app    # no workarounds, even on NVIDIA
```

The `.deb`, `.rpm` and AppImage menu entries start the app directly; start it with `pitwall-app` (or
set the variables yourself) when you need a workaround. More detail in logs:
`PITWALL_LOG=debug pitwall-app`, or `PITWALL_LOG=debug pitwall <command>`. Logs never contain your
password or token.

### Other build problems

- **`rustc 1.8x` or "toolchain not installed".** The wrong cargo is first on `PATH`: `which -a cargo` must list `~/.cargo/bin/cargo` first.
- **"frontendDist … doesn't exist".** Run `pnpm --filter @pitwall/desktop build` first.
- **`No space left on device`.** `cargo clean` frees everything under `target/` (about 5 GB debug and 2 GB release).
- **AppImage build fails with "unknown type [0x13] section .relr.dyn"** (newer toolchains, such as Arch's). `build-installers.sh` sets `NO_STRIP=true` on Arch-based systems; set it yourself elsewhere.

## Where your data lives

| System | Data folder | Saved sign-in and API keys |
| --- | --- | --- |
| Linux | `~/.local/share/pitwall` (or `$XDG_DATA_HOME/pitwall`) | Secret Service (GNOME Keyring, KWallet, KeePassXC) |
| macOS | `~/Library/Application Support/Pitwall` | Keychain |
| Windows | `%APPDATA%\Pitwall` | Credential Manager |

Set `PITWALL_HOME` to use another folder, or move it from Settings → Data care. Installing,
updating and uninstalling never touch it.

## Distributing builds without the code

The recommended way to give Pitwall to others is the release installers above. They contain no
source code:

- **Compiled to machine code.** The Rust core, the CLI and the desktop shell are native code built
  with link-time optimisation and one code-generation unit, with symbols stripped
  (`[profile.release]` in `Cargo.toml`). No Rust source, and no function names, are in the
  binaries.
- **Web interface embedded.** It is compiled from TypeScript, minified, bundled without source
  maps (`sourcemap: false` in `apps/desktop/vite.config.ts`), and embedded in the app binary. It is
  not a folder of files beside it.
- **No developer tools.** Release builds ship no inspector or devtools: the `devtools` feature is
  not enabled.
- **No secrets inside.** Passwords and AI keys live only in the operating system's credential
  store, so taking a build apart reveals no one's keys.

To make tampering *detectable*, sign the releases. Add these repository secrets and the Release
workflow uses them:

| Secret | Purpose |
| --- | --- |
| `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY` | Developer ID signing of the macOS app (base64 `.p12`, its password, the identity's name). |
| `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` | Notarisation by Apple (an app-specific password). |
| `WINDOWS_CERTIFICATE`, `WINDOWS_CERTIFICATE_PASSWORD` | Authenticode signing of the `.exe` and `.msi` (base64 `.pfx` and its password). |

A signed app that is changed after it was built no longer matches its signature:
- **macOS** refuses to open it.
- **Windows** stops showing your name as the publisher and warns before running it.

Keep the repository private and share only the installers.

**What this cannot do.** No method makes a program impossible to study or modify on a computer
someone else controls. A determined person can disassemble any binary. Compiling and stripping
make that slow and unrewarding, and signing makes a modified copy visible. Obfuscators and
packers are not used. They add little against a determined person, make crashes impossible to
diagnose, and often get flagged as malware by antivirus software.

### Locking features out of a build

A build can hide chosen features completely, so a copy you share does not contain them — not
disabled, *absent*. Set `PITWALL_LOCK` to a comma-separated list of feature ids when you build:

```bash
PITWALL_LOCK=ladder pnpm --filter pitwall-desktop tauri build   # desktop installers
PITWALL_LOCK=ladder cargo build --release -p pw-cli             # the CLI
```

In that build, each locked feature is gone across the whole stack:

- its screen is **tree-shaken out of the web bundle** (its code is never shipped, not merely
  hidden), and its tab, buttons and campaign option do not appear;
- its IPC command refuses with "not available in this build";
- its CLI subcommand is **compiled out** — absent from `--help`, not just disabled.

The lockable features are listed in `pw_auto::features::LOCKABLE` (currently `ladder`, the Operator
Ladder). To make another feature lockable, add a row there, gate its screen module in
`apps/desktop/vite.config.ts` (`LOCKED_MODULES`) and its IPC command with `require_feature`, and —
for a CLI subcommand — add a `locked_<id>` cfg in `crates/pw-cli/build.rs` and `#[cfg(not(locked_<id>))]`
on the subcommand. Build without `PITWALL_LOCK` (the default) and every feature is present.
