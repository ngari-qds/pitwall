#!/bin/sh
# Installs (or removes) Pitwall's Linux desktop integration: the app launcher, its menu entry and its
# icon at every size the desktop asks for. Shared by every Linux install: the pacman package
# (packaging/arch/PKGBUILD), scripts/install-local.sh, and any package you make for another
# distribution.
#
#   install-desktop.sh --prefix /usr [--destdir "$pkgdir"] [--exec pitwall-app]
#   install-desktop.sh --prefix ~/.local --exec ~/.local/bin/pitwall-app
#   install-desktop.sh --prefix ~/.local --uninstall
#
# The app names itself `pitwall` to the desktop (its Wayland app id and X11 WM_CLASS), so the entry
# is pitwall.desktop with StartupWMClass=pitwall and Icon=pitwall: docks, taskbars and launchers
# (GNOME, KDE, Hyprland, Sway, XFCE…) match the running window to it and show its icon.
set -eu

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
icons_src="$root/apps/desktop/src-tauri/icons"
prefix=/usr
destdir=""
exec_cmd=pitwall-app
uninstall=0
while [ $# -gt 0 ]; do
  case "$1" in
    --prefix) prefix="$2"; shift 2 ;;
    --destdir) destdir="$2"; shift 2 ;;
    --exec) exec_cmd="$2"; shift 2 ;;
    --uninstall) uninstall=1; shift ;;
    -h | --help) sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
done

apps="$destdir$prefix/share/applications"
hicolor="$destdir$prefix/share/icons/hicolor"
# Sizes and their source files: every size the desktop asks for, and the scalable one.
sizes="16 24 32 48 64 128 256 512"
src_for() {
  case "$1" in
    256) echo "$icons_src/128x128@2x.png" ;;
    512) echo "$icons_src/icon.png" ;;
    *) echo "$icons_src/${1}x${1}.png" ;;
  esac
}

refresh() {
  # Only for a live install: a package's own hooks do this on the target system.
  [ -z "$destdir" ] || return 0
  command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$apps" 2>/dev/null || true
  command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t "$hicolor" 2>/dev/null || true
  # KDE Plasma reads its own cache.
  command -v kbuildsycoca6 >/dev/null 2>&1 && kbuildsycoca6 >/dev/null 2>&1 || true
  command -v kbuildsycoca5 >/dev/null 2>&1 && kbuildsycoca5 >/dev/null 2>&1 || true
}

if [ "$uninstall" = 1 ]; then
  rm -f "$apps/pitwall.desktop" "$hicolor/scalable/apps/pitwall.svg"
  for s in $sizes; do rm -f "$hicolor/${s}x${s}/apps/pitwall.png"; done
  refresh
  exit 0
fi

for s in $sizes; do
  install -Dm644 "$(src_for "$s")" "$hicolor/${s}x${s}/apps/pitwall.png"
done
install -Dm644 "$icons_src/pitwall.svg" "$hicolor/scalable/apps/pitwall.svg"
mkdir -p "$apps"
cat > "$apps/pitwall.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Pitwall
GenericName=Alpha research workstation
Comment=Research workstation for WorldQuant BRAIN
Exec=$exec_cmd
Icon=pitwall
Terminal=false
Categories=Office;Finance;
Keywords=brain;alpha;quant;research;
StartupWMClass=pitwall
StartupNotify=true
DESKTOP
chmod 644 "$apps/pitwall.desktop"
refresh
