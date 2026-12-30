# Fable OS

A liquid glass desktop and app store for Arch-based Linux, growing step by step into its own operating system.

![Fable Store on the Fable OS desktop](docs/store.png)

| Part | What it is | Works on |
| --- | --- | --- |
| [`desktop/`](desktop/) | Top bar, dock, Start menu, control centre, widgets, icons and a KWin lens that really bends what is behind the glass | KDE Plasma 6, any distro |
| [`store/`](store/) | Fable Store: one search over the Arch repositories, Flathub and the AUR, written in Rust | Arch, CachyOS and other Arch-based systems |
| [`packages/`](packages/) | Both of the above as pacman packages, plus `fable-os`, which brings in everything with Brave as the browser | CachyOS. On plain Arch, install `brave-bin` from the AUR first |
| [`wm/`](wm/) | Fable's own window manager in Rust: cosmic-comp with the glass lens and Mac-style window buttons | In progress: runs in a test window, not as a full session yet |
| [`image/`](image/) | The apps and drivers the OS image will contain | Planned |

## Install

As packages, which pacman then keeps track of:

    git clone https://github.com/Tvnay/fable-os.git
    cd fable-os/packages
    makepkg -s
    sudo pacman -U *.pkg.tar.zst
    fable-desktop on         # for your user; `fable-desktop off` puts the old desktop back

Or for your user only, without root:

    git clone https://github.com/Tvnay/fable-os.git
    cd fable-os
    ./desktop/install.sh     # the desktop, for your user only; ./desktop/uninstall.sh puts the old one back
    ./store/install.sh       # the store; needs Rust, see store/README.md

## Where this is going

1. Desktop: done, first version
2. Fable Store: done, first version
3. System packages: done, first version. Next: a package repository, so updates arrive with `pacman -Syu`
4. Fable's own desktop in Rust, replacing KDE Plasma. The window manager is started; next are the bar, dock, Start menu, control centre, widgets and settings
5. An installable OS image

This is an early project, tested on one laptop with Plasma 6.8. Read what the scripts do before you run them.

## Licences

`store/` is GPL-3.0, and `wm/` is GPL-3.0-only like cosmic-comp. The lens in `desktop/lens/` is GPL-2.0-or-later. Everything else in `desktop/` is MIT. App names and logos belong to their owners.
