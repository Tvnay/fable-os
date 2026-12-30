#!/bin/sh
# Fable OS desktop for KDE Plasma 6. Changes the current user only: no root.
# From the fable-desktop package the files are already in /usr/share, so this only switches the desktop on.
#   ./install.sh                  install, or update the files and keep your panels and widgets where they are
#   ./install.sh --reset-layout   also rebuild the bar, dock and widget positions
set -eu
here=$(cd "$(dirname "$0")" && pwd)
data=${XDG_DATA_HOME:-$HOME/.local/share}
conf=${XDG_CONFIG_HOME:-$HOME/.config}
backup=$data/fable-os/backup
share=$data; [ -d "$here/common" ] || share=/usr/share
if [ "$share" = "$data" ]; then undo="Run ./uninstall.sh"; else undo="Run fable-desktop off"; fi
say() { printf '%s\n' "$*"; }
die() { say "Fable OS: $*" >&2; exit 1; }

command -v plasmashell >/dev/null || die "KDE Plasma was not found. Fable OS works on any distro, but it needs the Plasma desktop."
version=$(plasmashell --version | sed 's/[^0-9.]//g')
[ "${version%%.*}" = 6 ] || die "Plasma 6 is needed; found $version."
case ${1:-} in ""|--reset-layout) ;; *) die "unknown option $1" ;; esac
for c in kwriteconfig6 kreadconfig6 dbus-send plasma-apply-colorscheme plasma-apply-desktoptheme plasma-apply-wallpaperimage; do
    command -v "$c" >/dev/null || die "'$c' is missing; install your distro's plasma-workspace and dbus packages."
done
dbus-send --session --print-reply --dest=org.kde.plasmashell /PlasmaShell org.freedesktop.DBus.Peer.Ping >/dev/null 2>&1 || die "Run this from inside a Plasma session."

again=; [ ! -d "$backup" ] || again=1
# Keep the very first backup: a second install must not overwrite it with Fable's own settings.
if [ ! -d "$backup" ]; then
    mkdir -p "$backup"
    for f in kwinrc plasmarc kdeglobals plasmashellrc plasma-org.kde.plasma.desktop-appletsrc; do
        [ ! -f "$conf/$f" ] || cp -p "$conf/$f" "$backup/"
    done
    say "Saved your current desktop to $backup"
fi

if [ "$share" = "$data" ]; then
mkdir -p "$data/plasma/plasmoids" "$data/plasma/desktoptheme" "$data/color-schemes" "$data/wallpapers" "$data/icons"
rm -rf "$data/plasma/fableos" "$data/plasma/desktoptheme/FableOS" "$data/wallpapers/FableOS" "$data/icons/FableOS"
cp -r "$here/common" "$data/plasma/fableos"
for p in "$here"/plasmoids/*; do rm -rf "$data/plasma/plasmoids/${p##*/}"; cp -r "$p" "$data/plasma/plasmoids/"; done
cp -r "$here/theme/FableOS" "$data/plasma/desktoptheme/"
cp -r "$here/wallpaper/FableOS" "$data/wallpapers/"
cp "$here/color-schemes/FableOS.colors" "$data/color-schemes/"

cp -r "$here/icons/FableOS" "$data/icons/"
"$here/icons/link-breeze.sh" "$data/icons/FableOS/breeze"

# Terminal greeting; your own fastfetch config wins.
install -Dm644 "$here/terminal/logo.txt" "$data/fastfetch/logos/fable"
[ -e "$conf/fastfetch/config.jsonc" ] || install -Dm644 "$here/terminal/config.jsonc" "$conf/fastfetch/config.jsonc"

# Gold terminal colours; a Konsole profile you chose yourself stays.
mkdir -p "$data/konsole"; cp "$here/terminal/Fable.profile" "$here/terminal/FableGold.colorscheme" "$data/konsole/"
[ -n "$(kreadconfig6 --file konsolerc --group "Desktop Entry" --key DefaultProfile)" ] || kwriteconfig6 --file konsolerc --group "Desktop Entry" --key DefaultProfile Fable.profile

# The lens that bends windows is a KWin plugin, so it is built for this machine's exact KWin.
plug=$data/fable-os/plugins/kwin/effects/plugins/fable_lens.so
if "$here/lens/build.sh" "$plug.new" 2>"$data/fable-os/lens-build.log"; then
    # KWin has the old file mapped: replace it, never write into it.
    mv -f "$plug.new" "$plug"; rm -f "$data/fable-os/lens-trial"
    mkdir -p "$conf/plasma-workspace/env"
    printf '%s\n' "export QT_PLUGIN_PATH=\"$data/fable-os/plugins\${QT_PLUGIN_PATH:+:\$QT_PLUGIN_PATH}\"" > "$conf/plasma-workspace/env/fable-os.sh"
    lens="Log out and in once to switch on the lens that bends windows behind the dock."
else
    lens="The window-bending lens could not be built (needs a C++ compiler and the KWin development package), so the glass bends the wallpaper only. Details: $data/fable-os/lens-build.log"
fi
else
    # Copies from an earlier per-user install would hide the packaged ones.
    rm -rf "$data/plasma/fableos" "$data/plasma/desktoptheme/FableOS" "$data/wallpapers/FableOS" "$data/icons/FableOS" "$data"/plasma/plasmoids/org.fableos.*
    rm -rf "$data/fable-os/plugins"
    rm -f "$data/color-schemes/FableOS.colors" "$conf/plasma-workspace/env/fable-os.sh" "$data/fable-os/lens-trial"
    lens="Log out and in once to switch on the lens that bends windows behind the dock."
fi

# First of these fonts that is installed; none is downloaded.
pick() { for f in "$@"; do if [ -n "$(fc-list "$f" family)" ]; then printf %s "$f"; return; fi; done; }
sans=$(pick "SF Pro Text" "Inter" "Inter Variable" "Adwaita Sans"); mono=$(pick "SF Mono" "JetBrains Mono" "Adwaita Mono")
font() { [ -z "$4" ] || kwriteconfig6 --file kdeglobals --group "$1" --key "$2" "$4,$3,-1,5,$5,0,0,0,0,0,0,0,0,0,0,1"; }
for k in font menuFont toolBarFont; do font General $k 10 "$sans" 400; done
font General smallestReadableFont 8 "$sans" 400; font WM activeFont 10 "$sans" 600; font General fixed 10 "$mono" 400
kwriteconfig6 --file kdeglobals --group Icons --key Theme FableOS
dbus-send --session --type=signal /KDEPlatformTheme org.kde.KDEPlatformTheme.refreshFonts
for g in 0 1 2 3 4 5; do dbus-send --session --type=signal /KIconLoader org.kde.KIconLoader.iconChanged int32:$g; done
plasma-apply-colorscheme FableOS >/dev/null
plasma-apply-desktoptheme FableOS >/dev/null
kwriteconfig6 --file kwinrc --group Plugins --key fable_lensEnabled true
kwriteconfig6 --file kwinrc --group org.kde.kdecoration2 --key ButtonsOnLeft XIA
kwriteconfig6 --file kwinrc --group org.kde.kdecoration2 --key ButtonsOnRight ""
dbus-send --session --type=method_call --dest=org.kde.KWin /KWin org.kde.KWin.reconfigure
[ -n "$again" ] || plasma-apply-wallpaperimage "$share/wallpapers/FableOS" >/dev/null

if [ -n "$again" ]; then  # plasmashell keeps old widget code loaded
    say "Restarting the Plasma shell..."
    systemctl --user restart plasma-plasmashell.service 2>/dev/null || { kquitapp6 plasmashell || true; sleep 1; (setsid plasmashell >/dev/null 2>&1 &); }
    for _ in 1 2 3 4 5 6 7 8 9 10; do
        sleep 1
        ! dbus-send --session --print-reply --dest=org.kde.plasmashell /PlasmaShell org.freedesktop.DBus.Peer.Ping >/dev/null 2>&1 || break
    done
fi
if [ -z "$again" ] || [ -n "${1:-}" ]; then
    layout() { dbus-send --session --print-reply --dest=org.kde.plasmashell /PlasmaShell org.kde.PlasmaShell.evaluateScript string:"var clear = $1; $(cat "$here/layout.js")" >/dev/null; }
    layout true; sleep 1; layout false    # old widgets must be gone before new ones can take their places
fi
say "Fable OS is on. Click the weather widget to set your city. $undo to go back."
say "$lens"
