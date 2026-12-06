#!/usr/bin/env bash
# Builds Pitwall's installers on this machine and puts them, with the CLI and checksums, in
# installers/ — the files to give to other people (no source code is in them). Everything the
# build and the app need is installed first when it is missing (skip that with --no-deps).
#
# Linux:
#   Pitwall_<version>_amd64.deb         Debian, Ubuntu, Mint, Pop!_OS:  sudo apt install ./Pitwall_…_amd64.deb
#   Pitwall-<version>-1.x86_64.rpm      Fedora, openSUSE:      sudo dnf install ./Pitwall-…rpm
#   Pitwall_<version>_amd64.AppImage    any distribution:      chmod +x it, then run it
#   pitwall-<version>-1-x86_64.pkg.tar.zst   Arch-based (Arch, Manjaro, EndeavourOS, CachyOS):
#                                       sudo pacman -U ./pitwall-…pkg.tar.zst
#                                       (built on an Arch-based system only, from packaging/arch/PKGBUILD)
#   pitwall-cli-linux-x86_64.tar.gz     the command-line tool
# macOS:
#   Pitwall_<version>_<arch>.dmg        drag Pitwall into Applications
#   Pitwall.app.tar.gz                  the app itself
#   pitwall-cli-macos-<arch>.tar.gz     the command-line tool
# Both:
#   SHA256SUMS.txt                      so they can check the files arrived intact
#
# Usage:  scripts/build-installers.sh               (everything for this system; on Arch the pacman package too)
#         scripts/build-installers.sh pacman        (only the pacman package; also deb, rpm, appimage, dmg, app, or a list)
#         scripts/install-package.sh                (builds this distribution's package and installs it)
#         scripts/build-installers.sh --no-deps     (do not install missing tools or packages)
#
# What gets installed when missing: everything scripts/setup-deps.sh installs, with the system's own
# package manager (pacman, apt, dnf or zypper; Homebrew on macOS): the WebKitGTK build packages,
# rustup with the pinned toolchain, Node.js and pnpm, Python + NumPy, poppler, a Chromium-family
# browser. Windows: scripts/build-installers.ps1.
set -euo pipefail
cd "$(dirname "$0")/.."

INSTALL_DEPS=1
args=()
for a in "$@"; do
  case "$a" in
    --no-deps) INSTALL_DEPS=0 ;;
    -h | --help) sed -n '2,30p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) args+=("$a") ;;
  esac
done

say() { printf '\033[1;34m==>\033[0m %s\n' "$*"; }
have() { command -v "$1" >/dev/null 2>&1; }

ensure_deps() {
  scripts/setup-deps.sh
  [[ -f "$HOME/.cargo/env" ]] && source "$HOME/.cargo/env"
  if have mise; then eval "$(mise env -s bash)"; fi
}

if ((INSTALL_DEPS)); then
  ensure_deps
fi
for tool in cargo pnpm node; do
  have "$tool" || { echo "$tool not found: see docs/INSTALL.md" >&2; exit 1; }
done

mac=false
[[ "$(uname -s)" == "Darwin" ]] && mac=true
if $mac; then
  bundles="${args[0]:-app,dmg}"
else
  bundles="${args[0]:-deb,rpm,appimage}"
fi
if [ -f /etc/arch-release ]; then
  # The AppImage tool's own strip cannot read the newer ELF sections Arch's toolchain writes and
  # fails the build ("unknown type [0x13] section .relr.dyn"); skipping the strip avoids it.
  export NO_STRIP="${NO_STRIP:-true}"
  [ -n "${args[0]:-}" ] || bundles="deb,rpm,appimage,pacman"
fi
pacman_pkg=false
case ",$bundles," in *,pacman,*) pacman_pkg=true ;; esac
tauri_bundles="$(printf '%s' "$bundles" | tr ',' '\n' | grep -vx pacman | paste -sd, - || true)"
if $pacman_pkg && ! have makepkg; then
  echo "makepkg not found: the pacman package can only be built on Arch (sudo pacman -S --needed base-devel)" >&2
  exit 1
fi

say "Installing JavaScript dependencies"
pnpm install --frozen-lockfile
if [ -n "$tauri_bundles" ]; then
  say "Building the desktop app and its installers ($tauri_bundles); the first time takes a while"
  pnpm --filter @pitwall/desktop tauri build --bundles "$tauri_bundles"
fi
say "Building the CLI"
cargo build --release --locked -p pw-cli
if $pacman_pkg; then
  say "Building the pacman package (packaging/arch/PKGBUILD)"
  makepkg_dir="$PWD/target/makepkg"
  rm -rf "$makepkg_dir/out" && mkdir -p "$makepkg_dir/out"
  # Rust from the rustup script or Node from mise are not pacman packages, so makepkg's own
  # dependency check would refuse them; the tools were checked above, and pacman checks the
  # runtime dependencies when the package is installed.
  (cd packaging/arch && BUILDDIR="$makepkg_dir" PKGDEST="$makepkg_dir/out" makepkg -f --nodeps --noconfirm)
fi

out=installers
rm -rf "$out" && mkdir -p "$out"
if $mac; then
  arch="$(uname -m)"
  for f in target/release/bundle/dmg/*.dmg; do [ -f "$f" ] && cp "$f" "$out/"; done
  if [ -d target/release/bundle/macos/Pitwall.app ]; then
    tar czf "$out/Pitwall.app.tar.gz" -C target/release/bundle/macos Pitwall.app
  fi
  tar czf "$out/pitwall-cli-macos-$arch.tar.gz" -C target/release pitwall
  (cd "$out" && shasum -a 256 -- * > SHA256SUMS.txt)
else
  for dir in deb rpm appimage; do
    for f in target/release/bundle/"$dir"/*.deb target/release/bundle/"$dir"/*.rpm target/release/bundle/"$dir"/*.AppImage; do
      [ -f "$f" ] && cp "$f" "$out/"
    done
  done
  if $pacman_pkg; then
    cp target/makepkg/out/*.pkg.tar.* "$out/"
  fi
  tar czf "$out/pitwall-cli-linux-x86_64.tar.gz" -C target/release pitwall
  (cd "$out" && sha256sum -- * > SHA256SUMS.txt)
fi
say "Done. Give these to others:"
ls -lh "$out"
