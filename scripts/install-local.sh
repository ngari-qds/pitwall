#!/usr/bin/env bash
# Builds Pitwall in release mode and installs it for the current user (no root needed).
#
# On macOS:
#   ~/.local/bin/pitwall                 the CLI
#   ~/Applications/Pitwall.app           the desktop app (Launchpad and Spotlight find it)
#   zsh (and bash, fish) completions
#
# On Linux:
#   ~/.local/bin/pitwall                 the CLI
#   ~/.local/bin/pitwall-app             launcher for the desktop app (applies Linux GPU workarounds)
#   ~/.local/lib/pitwall/pitwall-desktop the desktop app binary
#   ~/.local/share/applications/pitwall.desktop and icons at every size, so it appears in your app
#   launcher, dock and taskbar with its icon
#   shell completions for bash (and fish or zsh, when their folders exist)
#
# Run from anywhere: scripts/install-local.sh   (re-run it after `git pull` to update)
#                    scripts/install-local.sh --no-deps   (do not install missing tools; Linux)
# Remove with:       scripts/install-local.sh --uninstall
# On Windows use scripts/install-local.ps1 instead. See docs/INSTALL.md.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PREFIX="${PREFIX:-$HOME/.local}"
BIN="$PREFIX/bin"
LIB="$PREFIX/lib/pitwall"
BASH_COMPLETIONS="$PREFIX/share/bash-completion/completions"
FISH_COMPLETIONS="${XDG_CONFIG_HOME:-$HOME/.config}/fish/completions"
ZSH_COMPLETIONS="$PREFIX/share/zsh/site-functions"

say() { printf '\033[1;34m==>\033[0m %s\n' "$*"; }

if [[ "$(uname -s)" == "Darwin" ]]; then
  MAC_APPS="${MAC_APPS:-$HOME/Applications}"
  if [[ "${1:-}" == "--uninstall" ]]; then
    rm -rf "$MAC_APPS/Pitwall.app"
    rm -f "$BIN/pitwall" "$BASH_COMPLETIONS/pitwall" "$FISH_COMPLETIONS/pitwall.fish" "$ZSH_COMPLETIONS/_pitwall"
    say "Removed. Your data and keychain entries are untouched (data: ~/Library/Application Support/Pitwall)."
    exit 0
  fi
  if [[ "${1:-}" != "--no-deps" ]]; then
    "$ROOT/scripts/setup-deps.sh"
    [[ -f "$HOME/.cargo/env" ]] && source "$HOME/.cargo/env"
  fi
  for tool in cargo pnpm node; do
    command -v "$tool" >/dev/null || { echo "error: $tool not found; run scripts/setup-deps.sh (docs/INSTALL.md)" >&2; exit 1; }
  done
  xcode-select -p >/dev/null 2>&1 || { echo "error: the Xcode command line tools are missing: run xcode-select --install" >&2; exit 1; }
  cd "$ROOT"
  say "Installing JavaScript dependencies"
  pnpm install --frozen-lockfile
  say "Building the CLI (release)"
  cargo build --release --locked -p pw-cli
  say "Building the desktop app (release; takes a few minutes the first time)"
  pnpm --filter @pitwall/desktop tauri build --bundles app
  say "Installing into $MAC_APPS and $BIN"
  mkdir -p "$MAC_APPS" "$BIN"
  rm -rf "$MAC_APPS/Pitwall.app"
  cp -R target/release/bundle/macos/Pitwall.app "$MAC_APPS/"
  # Built on this Mac, so not quarantined; ad-hoc sign it so Gatekeeper and the keychain recognise it.
  codesign --force --deep --sign - "$MAC_APPS/Pitwall.app" 2>/dev/null || true
  install -m755 target/release/pitwall "$BIN/pitwall"
  say "Installing shell completions"
  mkdir -p "$ZSH_COMPLETIONS" "$BASH_COMPLETIONS"
  "$BIN/pitwall" completions zsh > "$ZSH_COMPLETIONS/_pitwall"
  "$BIN/pitwall" completions bash > "$BASH_COMPLETIONS/pitwall"
  if [[ -d "$(dirname "$FISH_COMPLETIONS")" ]]; then
    mkdir -p "$FISH_COMPLETIONS"
    "$BIN/pitwall" completions fish > "$FISH_COMPLETIONS/pitwall.fish"
  fi
  say "Done."
  case ":$PATH:" in
    *":$BIN:"*) ;;
    *) echo "Note: $BIN is not on your PATH. Add it, e.g.: echo 'export PATH=\"\$HOME/.local/bin:\$PATH\"' >> ~/.zshrc" ;;
  esac
  echo "CLI:      pitwall doctor"
  echo "Desktop:  open ~/Applications/Pitwall.app   (or find Pitwall in Launchpad)"
  exit 0
fi

if [[ "${1:-}" == "--uninstall" ]]; then
  rm -f "$BIN/pitwall" "$BIN/pitwall-app" "$LIB/pitwall-desktop"
  rm -f "$BASH_COMPLETIONS/pitwall" "$FISH_COMPLETIONS/pitwall.fish" "$ZSH_COMPLETIONS/_pitwall"
  rmdir "$LIB" 2>/dev/null || true
  "$ROOT/packaging/linux/install-desktop.sh" --prefix "$PREFIX" --uninstall
  say "Removed. Your data and keychain entries are untouched (data: ~/.local/share/pitwall)."
  exit 0
fi

# Everything the build and the app need (system packages, Rust, Node.js, pnpm, Python + NumPy,
# poppler, a Chromium-family browser), installed only when missing; skip with --no-deps.
if [[ "${1:-}" != "--no-deps" ]]; then
  "$ROOT/scripts/setup-deps.sh"
  [[ -f "$HOME/.cargo/env" ]] && source "$HOME/.cargo/env"
  if command -v mise >/dev/null; then eval "$(mise env -s bash)"; fi
fi
for tool in cargo pnpm node; do
  command -v "$tool" >/dev/null || { echo "error: $tool not found; run scripts/setup-deps.sh (docs/INSTALL.md)" >&2; exit 1; }
done

cd "$ROOT"
say "Installing JavaScript dependencies"
pnpm install --frozen-lockfile

say "Building the CLI (release)"
cargo build --release --locked -p pw-cli

say "Building the desktop app (release; takes a few minutes the first time)"
# `tauri build` builds the web assets, then the binary with the assets embedded.
pnpm --filter @pitwall/desktop tauri build --no-bundle

say "Installing into $PREFIX"
install -Dm755 target/release/pitwall "$BIN/pitwall"
install -Dm755 target/release/pitwall-desktop "$LIB/pitwall-desktop"
# The launcher (shared with the pacman package) finds the app next to itself, in ../lib/pitwall.
install -Dm755 packaging/linux/pitwall-app "$BIN/pitwall-app"

# The menu entry and the icon at every size (shared with the packages).
packaging/linux/install-desktop.sh --prefix "$PREFIX" --exec "$BIN/pitwall-app"

say "Installing shell completions"
mkdir -p "$BASH_COMPLETIONS"
"$BIN/pitwall" completions bash > "$BASH_COMPLETIONS/pitwall"
if [[ -d "$(dirname "$FISH_COMPLETIONS")" ]]; then
  mkdir -p "$FISH_COMPLETIONS"
  "$BIN/pitwall" completions fish > "$FISH_COMPLETIONS/pitwall.fish"
fi
if [[ -d "$ZSH_COMPLETIONS" ]]; then
  "$BIN/pitwall" completions zsh > "$ZSH_COMPLETIONS/_pitwall"
fi

say "Done."
case ":$PATH:" in
  *":$BIN:"*) ;;
  *) echo "Note: $BIN is not on your PATH. Add it, e.g.: echo 'export PATH=\"\$HOME/.local/bin:\$PATH\"' >> ~/.bashrc" ;;
esac
echo "CLI:      pitwall doctor"
echo "Desktop:  pitwall-app   (or search \"Pitwall\" in your launcher)"
