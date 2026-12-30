# Fable OS

A liquid glass desktop and app store for Arch-based Linux, growing step by step into its own operating system.

![Fable Store on the Fable OS desktop](docs/store.png)

| Part | What it is | Works on |
| --- | --- | --- |
| [`desktop/`](desktop/) | Top bar, dock, Start menu, control centre, widgets, icons and a KWin lens that really bends what is behind the glass | KDE Plasma 6, any distro |
| [`store/`](store/) | Fable Store: one search over the Arch repositories, Flathub and the AUR, written in Rust | Arch, CachyOS and other Arch-based systems |

## Install

    git clone https://github.com/Tvnay/fable-os.git
    cd fable-os
    ./desktop/install.sh     # the desktop, for your user only; ./desktop/uninstall.sh puts the old one back
    ./store/install.sh       # the store; needs Rust, see store/README.md

## Where this is going

1. Desktop: done, first version
2. Fable Store: done, first version
3. System packages: `fable-desktop`, `fable-lens`, `fable-store` and `fable-os`, installed with pacman onto an existing system
4. An installable OS image

This is an early project, tested on one laptop with Plasma 6.8. Read what the scripts do before you run them.

## Licences

`store/` is GPL-3.0. The lens in `desktop/lens/` is GPL-2.0-or-later. Everything else in `desktop/` is MIT. App names and logos belong to their owners.
