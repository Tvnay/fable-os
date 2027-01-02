# Fable OS

A liquid glass desktop and app store for Arch Linux, growing step by step into its own Arch-based operating system.

![Fable OS as its own session](docs/session.png)

| Part | What it is | Works on |
| --- | --- | --- |
| [`shell/`](shell/) | Fable's own bar, dock, Dynamic Island, Start menu, control centre, widgets and notifications, in Rust | Arch and Arch-based systems, as a separate login |
| [`wm/`](wm/) | The window manager under it, in Rust: cosmic-comp with the glass lens and Mac-style window buttons, jelly windows and animations | Same |
| [`desktop/`](desktop/) | The same look for people who stay on KDE Plasma: top bar, dock, Start menu, control centre, widgets, icons and a KWin lens that really bends what is behind the glass | KDE Plasma 6, any distro |
| [`files/`](files/) | Fable Files, the file manager, in Rust. Phones on a cable too | Any Linux with Wayland |
| [`terminal/`](terminal/) | Trident, the terminal, in Rust | Any Linux with Wayland |
| [`apps/`](apps/) | Viewer, music and video player, text editor, calculator, system monitor and the first tour, in Rust | Any Linux with Wayland |
| [`notes/`](notes/) | Fable Notes and sticky notes, in Rust | Any Linux with Wayland |
| [`connekt/`](connekt/) | Fab Connekt, in Rust: files, clipboard, notifications, calls and music between phone and computer. Speaks KDE Connect's protocol, so the KDE Connect app on the phone works with it | Any Linux with Wayland |
| [`wallet/`](wallet/) | Fable Wallet, in Rust: keeps the passwords of browsers and other programs, encrypted, and opens with the login. Takes over what is in KDE's wallet | The Fable session with Fable's login page |
| [`settings/`](settings/) | Fable Settings, in Rust: Wi-Fi, Bluetooth, look, display, sound, battery, keyboard, default apps, users, updates, with Fable Firewall | The Fable session |
| [`partitions/`](partitions/) | Fable Partition Manager, in Rust: makes, resizes, renames, erases and deletes partitions | Any Linux with Wayland and UDisks |
| [`boot/`](boot/) | The GRUB boot menu and the loading screen | Arch and Arch-based systems |
| [`store/`](store/) | Fable Store: one search over the Arch repositories, Flathub and the AUR, written in Rust | Arch and Arch-based systems |
| [`packages/`](packages/) | All of the above as pacman packages, plus `fable-os`, which brings in everything with Brave as the browser | Arch. Install `brave-bin` from the AUR first |
| [`installer/`](installer/) | The installer with its partition manager, and going back to the system from before an update | In testing |
| [`image/`](image/) | Builds the bootable image: `image/build.sh` | In testing |

## Install

As packages, on Arch and Arch-based systems. pacman then keeps track of them:

    git clone https://github.com/Tvnay/fable-os.git
    cd fable-os/packages
    makepkg -s
    sudo pacman -U fab-connekt-*.pkg.tar.zst fable-{apps,art,files,notes,partitions,session,settings,store,terminal}-*.pkg.tar.zst

Then log out and pick **Fable OS** on the login screen. Your current desktop stays in that list.

**Do not install every package in that folder.** `fable-name`, `fable-release` and `fable-live` are for the Fable OS image: they rename your system, change who may act as administrator, and add the installer, which can erase disks. What the others do is in [`packages/`](packages/).

To have the look in KDE Plasma instead, install `fable-art`, `fable-desktop` and `fable-lens` from the same folder. Then `fable-desktop on` switches it on, and `fable-desktop off` puts the old desktop back.

Or for your user only, without root:

    git clone https://github.com/Tvnay/fable-os.git
    cd fable-os
    ./desktop/install.sh     # the desktop, for your user only; ./desktop/uninstall.sh puts the old one back
    ./store/install.sh       # the store; needs Rust, see store/README.md

## Where this is going

1. Desktop: done, first version
2. Fable Store: done, first version
3. System packages: done, first version. Next: a package repository, so updates arrive with `pacman -Syu`
4. Fable's own desktop in Rust: first version, as a separate login. Fable Settings with themes, lock screen, boot menu and loading screen: done, first version. A terminal, a password prompt and file dialogs of its own: done. A login page is written and waits for its first real computer
5. An installable OS image on plain Arch

This is an early project, tested on one laptop with Plasma 6.8. Read what the scripts do before you run them.

## Licences

`store/`, `files/`, `settings/`, `partitions/`, `terminal/`, `apps/`, `installer/` and `notes/` are GPL-3.0; `shell/` and `wm/` are GPL-3.0-only like cosmic-comp. The lens in `desktop/lens/` is GPL-2.0-or-later. Everything else in `desktop/` is MIT, and so is `boot/`. App names and logos belong to their owners.
