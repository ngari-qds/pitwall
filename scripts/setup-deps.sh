#!/usr/bin/env bash
# Installs what building and running Pitwall needs, on any common Linux distribution or macOS.
# Every step checks first and installs only what is missing, so it is safe to re-run.
#
#   scripts/setup-deps.sh            install what is missing
#   scripts/setup-deps.sh --check    report what is missing; change nothing
#
# Linux: the WebKitGTK 4.1 build packages, the Secret Service client (for the keychain), Python with
# NumPy (Python alphas run locally), poppler (the research agents read PDFs) and a Chromium-family
# browser if none is installed (the research agents render pages with it), with the system's own
# package manager: pacman (Arch, Manjaro, EndeavourOS, CachyOS…), apt (Debian, Ubuntu, Mint, Pop!_OS…),
# dnf (Fedora, RHEL-family) or zypper (openSUSE). Then rustup with the toolchain this repository
# pins, Node.js 22 or newer, and pnpm.
# macOS: the Xcode command line tools are checked; Node.js, Python, poppler with Homebrew; rustup; pnpm.
# It never upgrades the whole system. Windows: scripts/build-installers.ps1 installs its own.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CHECK=0
for arg in "$@"; do
  case "$arg" in
    --check) CHECK=1 ;;
    --deps-only) ;; # accepted for older callers: this script only ever installs dependencies
    -h | --help) sed -n '2,16p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown option: $arg (try --help)" >&2; exit 2 ;;
  esac
done

PNPM_VERSION="$(sed -n 's/.*"packageManager": *"pnpm@\([^"]*\)".*/\1/p' "$ROOT/package.json")"
BROWSERS=(chromium chromium-browser google-chrome-stable google-chrome brave brave-browser microsoft-edge-stable)

step() { printf '\n\033[1;34m==>\033[0m \033[1m%s\033[0m\n' "$*"; }
ok() { printf '  \033[32m✓\033[0m %s\n' "$*"; }
warn() { printf '  \033[33m!\033[0m %s\n' "$*"; }
bad() { printf '  \033[31m✗\033[0m %s\n' "$*"; }
run() { printf '  \033[2m$ %s\033[0m\n' "$*"; "$@"; }
have() { command -v "$1" >/dev/null 2>&1; }
MISSING=0
need() { MISSING=1; bad "$*"; }

# ── Which system ──────────────────────────────────────────────────────────────────────────────────
OS="$(uname -s)"
PM=""
if [[ "$OS" == "Darwin" ]]; then
  PM=brew
elif have pacman; then
  PM=pacman
elif have apt-get; then
  PM=apt
elif have dnf; then
  PM=dnf
elif have zypper; then
  PM=zypper
fi

# Package names per manager: build tools and libraries, then what the app uses at run time.
case "$PM" in
  pacman)
    PACKAGES=(base-devel git curl wget file pkgconf openssl webkit2gtk-4.1 gtk3 libsoup3 librsvg dbus
      xdg-utils libsecret gnome-keyring hicolor-icon-theme python python-numpy poppler)
    BROWSER_PKG=chromium
    installed() { pacman -T "$@" || true; }
    install_pkgs() { run sudo pacman -S --needed --noconfirm "$@"; }
    ;;
  apt)
    PACKAGES=(build-essential git curl wget file pkg-config libssl-dev libwebkit2gtk-4.1-dev libgtk-3-dev
      librsvg2-dev libsoup-3.0-dev libjavascriptcoregtk-4.1-dev libdbus-1-dev patchelf rpm
      xdg-utils libsecret-tools gnome-keyring python3 python3-numpy poppler-utils)
    BROWSER_PKG=chromium
    installed() { for p in "$@"; do dpkg -s "$p" >/dev/null 2>&1 || echo "$p"; done; }
    install_pkgs() { run sudo apt-get update && run sudo apt-get install -y "$@"; }
    ;;
  dnf)
    PACKAGES=(gcc gcc-c++ make git curl wget file pkgconf-pkg-config openssl-devel webkit2gtk4.1-devel
      gtk3-devel librsvg2-devel libsoup3-devel javascriptcoregtk4.1-devel dbus-devel patchelf rpm-build
      xdg-utils libsecret gnome-keyring python3 python3-numpy poppler-utils)
    BROWSER_PKG=chromium
    installed() { for p in "$@"; do rpm -q "$p" >/dev/null 2>&1 || echo "$p"; done; }
    install_pkgs() { run sudo dnf install -y "$@"; }
    ;;
  zypper)
    # openSUSE's webkit2gtk3-devel is the WebKitGTK 4.1 (libsoup 3) API Tauri 2 needs.
    PACKAGES=(gcc gcc-c++ make git curl wget file pkg-config libopenssl-devel webkit2gtk3-devel gtk3-devel
      librsvg-devel libsoup-devel dbus-1-devel patchelf rpm-build xdg-utils libsecret-tools gnome-keyring
      python3 python3-numpy poppler-tools)
    BROWSER_PKG=chromium
    installed() { for p in "$@"; do rpm -q --whatprovides "$p" >/dev/null 2>&1 || echo "$p"; done; }
    # One at a time: a package renamed in this release is reported without stopping the others.
    install_pkgs() {
      local p failed=()
      for p in "$@"; do run sudo zypper --non-interactive install "$p" || failed+=("$p"); done
      ((${#failed[@]} == 0)) || { warn "not installed (check their names in this release): ${failed[*]}"; return 1; }
    }
    ;;
  brew)
    PACKAGES=(node python poppler)
    installed() { for p in "$@"; do brew list --formula "$p" >/dev/null 2>&1 || echo "$p"; done; }
    install_pkgs() { run brew install "$@"; }
    ;;
  *)
    bad "no package manager this script knows (pacman, apt, dnf, zypper, or Homebrew on macOS)."
    bad "Install by hand: Rust (rustup), Node.js 22+, pnpm, and the WebKitGTK 4.1 development packages"
    bad "(https://v2.tauri.app/start/prerequisites/), libsecret, Python 3 with NumPy and poppler."
    exit 1
    ;;
esac

step "System"
if [[ "$OS" == "Darwin" ]]; then
  ok "macOS $(sw_vers -productVersion 2>/dev/null || echo '?') ($(uname -m))"
  if xcode-select -p >/dev/null 2>&1; then
    ok "Xcode command line tools"
  else
    need "the Xcode command line tools are missing: run xcode-select --install, then re-run this"
    ((CHECK)) || exit 1
  fi
  have brew || { bad "Homebrew is needed (https://brew.sh), or install Node.js 22, Python 3 with NumPy and poppler yourself"; exit 1; }
else
  name="$(. /etc/os-release 2>/dev/null && echo "${PRETTY_NAME:-Linux}" || echo Linux)"
  ok "$name, $(uname -r), packages with $PM"
  [[ -n "${WAYLAND_DISPLAY:-}" ]] && ok "Wayland session (${XDG_CURRENT_DESKTOP:-unknown desktop})"
  [[ -e /proc/driver/nvidia/version ]] && warn "NVIDIA driver: the desktop launcher applies WebKitGTK workarounds (docs/INSTALL.md, \"Blank window\")"
fi
free_gb=$(df -Pk "$ROOT" | awk 'NR==2 { printf "%d", $4 / 1048576 }')
if ((free_gb < 12)); then
  warn "only ${free_gb} GB free next to the repository; a release build needs about 8 GB, debug + release about 12 GB"
else
  ok "${free_gb} GB free"
fi

# ── System packages ───────────────────────────────────────────────────────────────────────────────
step "System packages ($PM; no system upgrade)"
mapfile -t missing_pkgs < <(installed "${PACKAGES[@]}")
if ((${#missing_pkgs[@]} == 0)); then
  ok "all present"
elif ((CHECK)); then
  need "missing: ${missing_pkgs[*]}"
elif ! install_pkgs "${missing_pkgs[@]}"; then
  bad "the package manager could not install them; if it reported 404s, refresh its package lists"
  bad "(a full system update, e.g. sudo pacman -Syu or sudo apt-get update) and re-run this."
  exit 1
else
  ok "installed: ${missing_pkgs[*]}"
fi
if [[ "$PM" == brew ]]; then
  python3 -c 'import numpy' 2>/dev/null || { ((CHECK)) && need "NumPy for Python 3" || run python3 -m pip install --user --break-system-packages numpy; }
fi

if [[ "$OS" != "Darwin" ]]; then
  have_browser=0
  for b in "${BROWSERS[@]}"; do have "$b" && have_browser=1 && break; done
  if ((have_browser)); then
    ok "a Chromium-family browser is installed (the research agents render pages with it)"
  elif ((CHECK)); then
    warn "no Chromium-family browser: the research agents read pages without rendering them"
  else
    install_pkgs "$BROWSER_PKG" || warn "could not install $BROWSER_PKG; install any Chromium-family browser yourself (optional)"
  fi
fi

# ── Rust ──────────────────────────────────────────────────────────────────────────────────────────
step "Rust (rustup, the toolchain rust-toolchain.toml pins)"
[[ -f "$HOME/.cargo/env" ]] && source "$HOME/.cargo/env"
if ! have rustup; then
  if ((CHECK)); then
    need "rustup is not installed"
  else
    # Without a default toolchain: the repository pins its own below.
    run bash -c "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain none --profile minimal"
    source "$HOME/.cargo/env"
    ok "rustup installed (new shells pick it up from ~/.cargo/env)"
  fi
fi
if have rustup; then
  pinned="$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$ROOT/rust-toolchain.toml" 2>/dev/null || true)"
  if ((CHECK)); then
    if (cd "$ROOT" && rustup toolchain list | grep -q "^${pinned:-none}"); then
      ok "toolchain ${pinned} installed"
    else
      need "toolchain ${pinned:-from rust-toolchain.toml} not installed yet"
    fi
  else
    # `rustup toolchain install` with no argument reads rust-toolchain.toml (rustup >= 1.28).
    (cd "$ROOT" && { run rustup toolchain install 2>/dev/null || run rustup show >/dev/null; })
    ok "$(cd "$ROOT" && rustc --version)"
  fi
  first_cargo="$(command -v cargo || true)"
  if [[ -n "$first_cargo" && "$first_cargo" != "$HOME/.cargo/bin/cargo" ]]; then
    warn "\`cargo\` resolves to $first_cargo, which ignores rust-toolchain.toml: put ~/.cargo/bin first on PATH"
  fi
fi

# ── Node.js and pnpm ──────────────────────────────────────────────────────────────────────────────
step "Node.js 22 or newer, and pnpm $PNPM_VERSION"
node_major=0
have node && node_major="$(node -p 'process.versions.node.split(".")[0]' 2>/dev/null || echo 0)"
if ((node_major >= 22)); then
  ok "node $(node --version)"
elif ((CHECK)); then
  need "Node.js 22 or newer is not on PATH"
elif have mise; then
  run mise use -g node@22 && eval "$(mise env -s bash)"
  ok "node $(node --version)"
else
  case "$PM" in
    pacman) install_pkgs nodejs npm ;;
    dnf) install_pkgs nodejs npm ;;
    zypper) install_pkgs nodejs22 npm22 ;;
    apt)
      bad "Node.js 22 or newer is needed; Debian and Ubuntu ship older ones. Install it from https://nodejs.org,"
      bad "with mise (https://mise.jdx.dev), or: curl -fsSL https://deb.nodesource.com/setup_22.x | sudo bash - && sudo apt-get install -y nodejs"
      exit 1
      ;;
  esac
  ok "node $(node --version)"
fi
# Any pnpm of the same major will do: inside the repository it switches itself to the exact version.
pnpm_major() { (cd "$ROOT" && pnpm --version 2>/dev/null | cut -d. -f1) || true; }
if have pnpm && [[ "$(pnpm_major)" == "${PNPM_VERSION%%.*}" ]]; then
  ok "pnpm $(cd "$ROOT" && pnpm --version)"
elif ((CHECK)); then
  need "pnpm ${PNPM_VERSION%%.*}.x is not on PATH (found: $(pnpm --version 2>/dev/null || echo none))"
elif have mise; then
  run mise use -g "pnpm@$PNPM_VERSION" && eval "$(mise env -s bash)"
  ok "pnpm $(pnpm --version)"
elif have corepack; then
  run corepack enable && run corepack prepare "pnpm@$PNPM_VERSION" --activate
  ok "pnpm $(cd "$ROOT" && pnpm --version)"
else
  run npm install -g "pnpm@$PNPM_VERSION" || run sudo npm install -g "pnpm@$PNPM_VERSION"
  ok "pnpm $(cd "$ROOT" && pnpm --version)"
fi

# ── The keychain ──────────────────────────────────────────────────────────────────────────────────
if [[ "$OS" != "Darwin" ]]; then
  step "OS keychain (Secret Service)"
  if [[ -z "${DBUS_SESSION_BUS_ADDRESS:-}" ]]; then
    warn "no D-Bus session bus in this shell (over SSH?): run Pitwall from a terminal in your desktop session"
  elif ! have secret-tool; then
    warn "secret-tool (libsecret) is not installed, so the keychain was not checked"
  else
    probe_value="pitwall-setup-$$"
    if printf '%s' "$probe_value" | secret-tool store --label='Pitwall setup check' service pitwall.setup account check 2>/dev/null &&
      [[ "$(secret-tool lookup service pitwall.setup account check 2>/dev/null)" == "$probe_value" ]]; then
      secret-tool clear service pitwall.setup account check 2>/dev/null || true
      ok "stored, read back and removed a test secret"
    else
      bad "the Secret Service did not keep a test secret: Pitwall will sign in, but only for the current run."
      bad "See docs/INSTALL.md, \"The keychain on Linux\" (usually: no default keyring, or it is locked)."
    fi
  fi
fi

echo
if ((CHECK)); then
  if ((MISSING)); then echo "Some prerequisites are missing; run without --check to install them."; exit 1; fi
  echo "All prerequisites are present."
else
  echo "Prerequisites ready. Next: scripts/install-package.sh (Linux), scripts/install-local.sh, or scripts/build-installers.sh."
fi
