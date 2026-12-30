# Fable OS packages

| Package | What it does |
| --- | --- |
| `fable-session` | Fable OS as its own entry on the login screen: window manager, shell, lock screen and power modes, all in Rust |
| `fable-files` | Fable Files, the file manager |
| `fable-settings` | Fable Settings |
| `fable-boot` | The GRUB menu and the loading screen. Installing it changes nothing at startup until you switch it on, see [`boot/`](../boot/). |
| `fable-art` | The icons, wallpaper and colours both desktops share |
| `fable-desktop` | Themes, widgets, icons and the `fable-desktop on` / `off` command. Installing it changes nobody's desktop until they run it. |
| `fable-lens` | The KWin effect. A pacman hook compiles it for your KWin when it is installed and after every KWin update. |
| `fable-store` | The app store |
| `fable-os` | Installs all of the above plus Brave and the fish shell, shows the Fable OS logo in new terminals, and sets the defaults for a new system |

`fable-os` makes Fable Files the default file manager and Brave the default browser for anyone who has not chosen one (`/etc/xdg/mimeapps.list`). Accounts created after it is installed get the desktop at their first login. It does not install Firefox, and does not remove it if you have it.

Build with `makepkg -s`. The first build takes about half an hour on a small laptop, most of it for the window manager.

Until there is a package repository, updates are manual: `git pull`, build and install again. Do that too if a big pacman update changes `libalpm`, because the store has to be rebuilt for it.
