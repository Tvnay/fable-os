# Fable OS packages

| Package | What it does |
| --- | --- |
| `fable-session` | Fable OS as its own entry on the login screen: window manager, shell, lock screen and power modes, all in Rust |
| `fable-files` | Fable Files, the file manager |
| `fable-settings` | Fable Settings, with Fable Firewall |
| `fable-partitions` | Fable Partition Manager |
| `fable-boot` | The GRUB menu and the loading screen. Installing it changes nothing at startup until you switch it on, see [`boot/`](../boot/). |
| `fable-terminal` | Trident, the terminal |
| `fab-connekt` | Fab Connekt: files, clipboard, notifications, calls and music between phone and computer. On the phone it works with the KDE Connect app. |
| `fable-apps` | Viewer, player, text editor, calculator, system monitor and tour, see [`apps/`](../apps/) |
| `fable-notes` | Fable Notes and sticky notes |
| `fable-login` | The login page. Installing it switches nothing on, see [`shell/`](../shell/#login-page). |
| `fable-name` | Lets the system call itself Fable OS, also after updates, see [`release/`](../release/) |
| `fable-release` | The services and the start menu of Fable OS. Only for the image, see [`release/`](../release/). |
| `fable-tuning` | Settings for memory, sound priority, starting and shutting down: the login page does not wait for the network, compressed memory instead of a swap partition, one program closes instead of the whole computer freezing, and a program that does not answer holds up shutting down for 10 seconds at most. |
| `fable-live` | The installer and what the USB stick needs. Only for the image, see [`installer/`](../installer/). |
| `fable-art` | The icons, wallpaper and colours both desktops share |
| `fable-desktop` | Themes, widgets, icons and the `fable-desktop on` / `off` command. Installing it changes nobody's desktop until they run it. |
| `fable-lens` | The KWin effect. A pacman hook compiles it for your KWin when it is installed and after every KWin update. |
| `fable-store` | The app store |
| `fable-os` | Installs the whole Fable session with its apps, plus Brave and the fish shell, shows the Fable OS logo in new terminals, and sets the defaults for a new system |

`fable-os` makes Fable Files the default file manager and Brave the default browser for anyone who has not chosen one (`/etc/xdg/mimeapps.list`). It does not install Firefox, and does not remove it if you have it.

Build with `makepkg -s`. The first build takes about half an hour on a small laptop, most of it for the window manager.

`repo.sh` signs the packages with your own key and publishes them as a pacman repository on GitHub. The first run only saves the public half of the key as `fable.asc`, which `fable-release` then carries; the image switches the repository on once it is there.

Until then, updates are manual: `git pull`, build and install again. Do that too if a big pacman update changes `libalpm`, because the store has to be rebuilt for it.
