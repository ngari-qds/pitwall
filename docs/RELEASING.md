# Building & releasing Pitwall (any OS) + in-app updates

Pitwall ships **signed** builds that update themselves. The source stays in the **private** repo;
only built binaries and a small update manifest go to a **public** releases repo, so every install
can download updates with no token.

- **Private source:** `sigmarift/pitwall`.
- **Public downloads + update manifest:** `sigmarift/pitwall-releases` (binaries + `latest.json`
  only — no source). The publish script creates it on first run.
- Change the public repo name by setting `PITWALL_RELEASES_REPO` **and** the endpoint in
  `apps/desktop/src-tauri/tauri.conf.json` → `plugins.updater.endpoints` to match.

> GitHub release assets inherit the repo's visibility — a private repo cannot have public downloads.
> The separate public releases repo is the standard way to keep source private *and* ship public
> updates.

---

## 0. The signing key — one key for everything

There is **one** updater keypair for the whole app, across **all** operating systems and **all**
future releases. Never make a second one.

- The **public** key is baked into every build (it lives in `tauri.conf.json`, committed).
- The **private** key signs every release artifact on every OS.

Generate it **once**, on your own trusted machine:

```bash
scripts/updater-keygen.sh        # Linux / macOS
scripts/updater-keygen.ps1       # Windows (PowerShell)
```

This writes the public key into `tauri.conf.json` (commit that) and the private key to
`~/.tauri/pitwall_updater.key` (**never commit it**; back it up — losing it means existing installs
can no longer verify your updates). The key is generated with an **empty password**, so the password
value everywhere is an empty string `""`.

**To build releases on another machine,** copy that same private key file to it securely (USB /
encrypted transfer — not the repo). Every build machine uses the *same* key; the committed public key
is already in git.

---

## 1. Per-OS prerequisites

All platforms need **Rust** (rustup), **Node + pnpm**, and the **GitHub CLI** (`gh auth login`).
Then the OS toolkits Tauri needs:

| OS | Install |
|----|---------|
| **Arch / Omarchy** | `sudo pacman -S --needed base-devel webkit2gtk-4.1 libappindicator-gtk3 librsvg` (the publish script auto-sets `NO_STRIP=true` here so the AppImage builds). |
| **Debian / Ubuntu** | `sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev` |
| **Fedora** | `sudo dnf install webkit2gtk4.1-devel openssl-devel curl wget file libappindicator-gtk3-devel librsvg2-devel` + `sudo dnf group install "C Development Tools and Libraries"` |
| **macOS** | Xcode Command Line Tools (`xcode-select --install`). |
| **Windows** | Microsoft C++ Build Tools + the WebView2 runtime (preinstalled on Windows 11). |

`scripts/setup-deps.sh` installs most of the Linux/macOS prerequisites for you.

---

## 2. Build flavour: locked vs full

`PITWALL_LOCK` is read at build time and compiles features **out** of the binary (they are absent,
not hidden). To ship with the **Operator Ladder removed**, set it on the build/publish command:

```bash
PITWALL_LOCK=spc-research,ladder scripts/publish-release.sh ...
```

Use the **same** flavour on every OS for a given release, or Windows and Linux users would get
different apps. Omit `PITWALL_LOCK` for a full build.

**Two builds, by design:**

- **Public release** (what ships to the releases repo): CI always locks `spc-research` and also
  includes any comma-separated feature IDs in the `PITWALL_LOCK` Actions repository variable.
  Use `PITWALL_LOCK=spc-research` for Studio-only locking. The original SPC prompts panel stays
  available. `PITWALL_LICENSE_PUBKEY` separately configures public-build licensing.
- **Owner build** (for you only, never published): build with `scripts/build-installers.sh` and **no**
  `PITWALL_LOCK` and **no** `PITWALL_LICENSE_PUBKEY`. You get every feature — the Ladder and the
  Settings → Session **Issue a licence** panel — and no licence gate. This build is for your own
  machine; the publish scripts and CI never touch it.

### Requiring a licence

Licensing is **off unless you build with a licence public key** — `PITWALL_LICENSE_PUBKEY` unset at
build time means the app opens for anyone (so dev builds just work). To require a signed licence:

1. Make a licence signing keypair **once** (separate from the updater key):
   ```bash
   cargo run --release -p pw-cli -- license keygen    # writes license-signing.key in the data folder
   cargo run --release -p pw-cli -- license pubkey     # prints the PUBLIC key
   ```
2. Build/publish with that **public** key set (alongside the lock), on **every** OS:
   ```bash
   PITWALL_LICENSE_PUBKEY="<public key>" PITWALL_LOCK=spc-research scripts/publish-release.sh --notes "…"
   ```
   ```powershell
   $env:PITWALL_LICENSE_PUBKEY = "<public key>"; $env:PITWALL_LOCK = "spc-research"
   pwsh -File scripts\publish-release.ps1 --notes "…"
   ```
3. Issue a licence to each allowed user and send them the text; they paste it into the app
   (it is signed by the **private** key, verified against the baked-in public key):
   ```bash
   cargo run --release -p pw-cli -- license issue --user <their-BRAIN-user-id> --name "Their Name" --days 365
   ```

Keep the licence **private** key as safe as the updater key — anyone with it can mint licences.
`build.rs` tracks `PITWALL_LICENSE_PUBKEY`, so switching it on/off recompiles correctly.

---

## 3. Cut a release

First, set the version in **both** files and keep them equal, then commit & push:

- `apps/desktop/src-tauri/tauri.conf.json` → `version`
- `apps/desktop/package.json` → `version`

Then, **on each OS you ship**, export the private key and run the publish script once. It builds a
signed release, creates the public releases repo + the `v<version>` GitHub release if missing,
uploads that OS's installers and signed updater artifact, and merges that OS's entry into the shared
`latest.json` (so one release ends up holding every platform).

**Linux / macOS:**

```bash
export TAURI_SIGNING_PRIVATE_KEY="$(cat ~/.tauri/pitwall_updater.key)"
export TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""
PITWALL_LOCK=spc-research scripts/publish-release.sh --notes "What changed"
```

**Windows (PowerShell):**

```powershell
$env:TAURI_SIGNING_PRIVATE_KEY = Get-Content $HOME\.tauri\pitwall_updater.key -Raw
$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = ""
$env:PITWALL_LOCK = "spc-research"
scripts/publish-release.ps1 --notes "What changed"
```

Flags: `--no-build` (reuse a previously built public bundle from `target/release/bundle`; confirm it
was built with Studio locked before retrying), `--draft` (make the release a
draft), `--notes "..."` (release notes).

The first build on a machine is slow (full release compile + the AppImage tool downloads on Linux).
Re-running the **same** version re-uploads with `--clobber`, so it's safe to retry.

---

## 3b. Autonomous releases via CI (recommended — no machine of yours needed)

`.github/workflows/release.yml` builds and publishes **every** OS from GitHub Actions, so you never
run the publish scripts by hand and never copy the signing key between machines. Set it up once, then
just push a tag.

**One-time** — in the **source** repo's Settings → Secrets and variables → Actions:

- Secrets:
  - `TAURI_SIGNING_PRIVATE_KEY` — contents of `~/.tauri/pitwall_updater.key`
  - `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` — its password (`""` for the keygen default)
  - `RELEASES_TOKEN` — a token that may push releases to the public downloads repo (classic PAT with
    `repo`, or fine-grained with Contents: read & write on `sigmarift/pitwall-releases`)
- Variables (optional): `PITWALL_RELEASES_REPO` (default `sigmarift/pitwall-releases`),
  `PITWALL_LICENSE_PUBKEY` (to require a licence), `PITWALL_LOCK` (set to `spc-research` for Studio-only locking).

**Each release** — bump `version` in `tauri.conf.json` + `package.json`, commit, then:

```bash
git tag v0.2.0 && git push origin v0.2.0
```

CI builds Linux, Windows and both macOS architectures with signed updater artifacts, assembles one
`latest.json` covering all of them (a single publish job, so no races), and uploads everything to the
public releases repo — making it public first if needed. You can also run it from the Actions tab
(**Release → Run workflow**).

> This does **not** code-sign the OS installers (that needs paid Apple/Windows certificates), so users
> still see the one-time SmartScreen / Gatekeeper prompt the releases README explains. The *updater*
> signature is separate and always applied, so in-app updates verify correctly.

## 4. How an installed app updates itself

- **Settings → Updates**: current version, **Check for updates**, and (when newer) **Update and
  restart** — downloads, verifies the signature against the baked-in public key, installs, relaunches.
- On launch the app also checks quietly once and offers any waiting update as a dismissible toast.
- Nothing installs without a click. None of it runs in the browser preview (`pnpm dev`).
- An update is only offered when `latest.json`'s version is **higher** than what's installed — so
  bump the version every release.

> Your first updater-enabled build must be installed by hand (older installs predate the updater and
> can't auto-update). Every release after that updates in-app.

---

## 5. Troubleshooting

- **`gh` says "Sign in first" though you're logged in** — you likely have a second, broken account
  configured. `gh auth status` shows them; remove the dead one:
  `gh auth logout -h github.com -u <that-account>`.
- **`HTTP 422 … Repository is empty`** — the releases repo had no commits. The publish script now
  seeds it with a README automatically; if you hit it on an older copy, create any file in the repo
  once (e.g. its README on github.com) and re-run with `--no-build`.
- **Arch AppImage error `unknown type [0x13] section .relr.dyn`** — appimagetool's strip; the script
  sets `NO_STRIP=true` on Arch. If it still fails, also try `APPIMAGE_EXTRACT_AND_RUN=1`.
- **Build succeeded but upload failed** — just re-run with `--no-build`; it reuses the artifacts and
  signatures already in `target/release/bundle`.

---

## Local installers (no publishing)

`scripts/build-installers.sh` / `.ps1` still build installers for hand-installing or distributing
yourself. They don't produce signed updater artifacts — use the publish scripts above for anything
the in-app updater will consume.
