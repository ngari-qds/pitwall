#!/usr/bin/env bash
# Builds Pitwall as this Linux distribution's own package and installs it with its package manager,
# so it is installed, updated and removed like any other app:
#
#   pacman (Arch, Manjaro, EndeavourOS, CachyOS…)   pitwall-<v>-1-<arch>.pkg.tar.zst   remove: sudo pacman -R pitwall
#   apt    (Debian, Ubuntu, Mint, Pop!_OS…)          Pitwall_<v>_amd64.deb              remove: sudo apt remove pitwall
#   dnf / zypper (Fedora, openSUSE…)                 Pitwall-<v>-1.x86_64.rpm           remove: sudo dnf remove pitwall
#   anything else                                    the AppImage, copied to ~/Applications
#
#   scripts/install-package.sh            build and install (installs missing build tools first)
#   scripts/install-package.sh --no-deps  do not install missing tools
#
# A copy installed for your user with scripts/install-local.sh (in ~/.local) is removed first, so it
# cannot hide the package on PATH. Your data, BRAIN session and API keys are kept. Update later:
# git pull, then run this again.
set -euo pipefail
cd "$(dirname "$0")/.."

say() { printf '\033[1;34m==>\033[0m %s\n' "$*"; }
have() { command -v "$1" >/dev/null 2>&1; }

[[ "$(uname -s)" == "Linux" ]] || { echo "This is for Linux; on macOS and Windows see docs/INSTALL.md." >&2; exit 1; }
if pgrep -x pitwall-desktop >/dev/null || pgrep -x pitwall >/dev/null; then
  echo "Pitwall is running: quit it first (its work resumes where it stopped), then run this again." >&2
  exit 1
fi

if have pacman; then kind=pacman
elif have apt-get; then kind=deb
elif have dnf || have zypper; then kind=rpm
else kind=appimage
fi

PREFIX="${PREFIX:-$HOME/.local}"
if [[ -e "$PREFIX/bin/pitwall" || -e "$PREFIX/bin/pitwall-app" || -e "$PREFIX/lib/pitwall/pitwall-desktop" ]]; then
  say "Removing the copy installed for your user in $PREFIX (your data and keychain stay)"
  PREFIX="$PREFIX" scripts/install-local.sh --uninstall
fi

# The .deb and .rpm hold the desktop app; the CLI and the launcher with the WebKitGTK workarounds
# go beside them.
install_cli() {
  local dir="$1" sudo="${2:-}"
  $sudo install -Dm755 target/release/pitwall "$dir/pitwall"
  $sudo install -Dm755 packaging/linux/pitwall-app "$dir/pitwall-app"
}

say "Building the $kind package"
scripts/build-installers.sh "$@" "$kind"

case "$kind" in
  pacman)
    pkg="$(ls -t installers/pitwall-*.pkg.tar.* 2>/dev/null | head -1)"
    [[ -n "$pkg" ]] || { echo "The package was not built: see the messages above." >&2; exit 1; }
    say "Installing $pkg"
    sudo pacman -U --noconfirm "$pkg"
    remove="sudo pacman -R pitwall"
    ;;
  deb)
    pkg="$(ls -t installers/*.deb 2>/dev/null | head -1)"
    [[ -n "$pkg" ]] || { echo "The package was not built: see the messages above." >&2; exit 1; }
    say "Installing $pkg"
    sudo apt-get install -y "./$pkg"
    install_cli /usr/local/bin sudo
    remove="sudo apt remove pitwall && sudo rm /usr/local/bin/pitwall /usr/local/bin/pitwall-app"
    ;;
  rpm)
    pkg="$(ls -t installers/*.rpm 2>/dev/null | head -1)"
    [[ -n "$pkg" ]] || { echo "The package was not built: see the messages above." >&2; exit 1; }
    say "Installing $pkg"
    if have dnf; then sudo dnf install -y "./$pkg"; remove="sudo dnf remove pitwall"
    else sudo zypper --non-interactive install --allow-unsigned-rpm "./$pkg"; remove="sudo zypper remove pitwall"
    fi
    install_cli /usr/local/bin sudo
    remove="$remove && sudo rm /usr/local/bin/pitwall /usr/local/bin/pitwall-app"
    ;;
  appimage)
    pkg="$(ls -t installers/*.AppImage 2>/dev/null | head -1)"
    [[ -n "$pkg" ]] || { echo "The AppImage was not built: see the messages above." >&2; exit 1; }
    mkdir -p "$HOME/Applications"
    install -m755 "$pkg" "$HOME/Applications/Pitwall.AppImage"
    # A menu entry with its icon, as for any other install.
    packaging/linux/install-desktop.sh --prefix "$HOME/.local" --exec "$HOME/Applications/Pitwall.AppImage"
    install -Dm755 target/release/pitwall "$HOME/.local/bin/pitwall"
    remove="rm ~/Applications/Pitwall.AppImage ~/.local/bin/pitwall && packaging/linux/install-desktop.sh --prefix ~/.local --uninstall"
    ;;
esac
hash -r

say "Done."
echo "Start the app:  Pitwall in your app menu (or pitwall-app from a terminal)"
echo "The CLI:        pitwall doctor"
echo "Update later:   git pull && scripts/install-package.sh"
echo "Remove:         $remove   (your data and keychain stay)"
