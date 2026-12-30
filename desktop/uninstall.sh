#!/bin/sh
# Puts back the desktop saved by install.sh and removes Fable OS.
set -eu
data=${XDG_DATA_HOME:-$HOME/.local/share}
conf=${XDG_CONFIG_HOME:-$HOME/.config}
backup=$data/fable-os/backup
[ -d "$backup" ] || { echo "No Fable OS backup in $backup, so nothing was changed." >&2; exit 1; }

unit=plasma-plasmashell.service
if systemctl --user is-active --quiet "$unit" 2>/dev/null; then systemctl --user stop "$unit"; else unit=; kquitapp6 plasmashell || true; sleep 2; fi
for f in kwinrc plasmarc kdeglobals plasmashellrc plasma-org.kde.plasma.desktop-appletsrc; do
    if [ -f "$backup/$f" ]; then cp -p "$backup/$f" "$conf/$f"; else rm -f "$conf/$f"; fi   # absent from the backup: it did not exist before
done
rm -rf "$data/plasma/fableos" "$data/plasma/desktoptheme/FableOS" "$data/wallpapers/FableOS" "$data"/plasma/plasmoids/org.fableos.* "$data/icons/FableOS"
rm -f "$data/color-schemes/FableOS.colors" "$conf/plasma-workspace/env/fable-os.sh"
rm -f "$data/fastfetch/logos/fable"
if grep -qs '"source": "fable"' "$conf/fastfetch/config.jsonc"; then rm "$conf/fastfetch/config.jsonc"; fi
rm -f "$data/konsole/Fable.profile" "$data/konsole/FableGold.colorscheme"
if [ "$(kreadconfig6 --file konsolerc --group "Desktop Entry" --key DefaultProfile)" = Fable.profile ]; then kwriteconfig6 --file konsolerc --group "Desktop Entry" --key DefaultProfile --delete; fi
scheme=$(kreadconfig6 --file kdeglobals --group General --key ColorScheme)
plasma-apply-colorscheme "${scheme:-BreezeLight}" >/dev/null 2>&1 || true
dbus-send --session --type=method_call --dest=org.kde.KWin /KWin org.kde.KWin.reconfigure || true
dbus-send --session --type=signal /KDEPlatformTheme org.kde.KDEPlatformTheme.refreshFonts || true
for g in 0 1 2 3 4 5; do dbus-send --session --type=signal /KIconLoader org.kde.KIconLoader.iconChanged int32:$g || true; done
if [ -n "$unit" ]; then systemctl --user start "$unit"; else (setsid plasmashell >/dev/null 2>&1 &); fi
rm -rf "$data/fable-os"
echo "Fable OS is removed and your previous desktop is back."
