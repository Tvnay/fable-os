# Fable OS

**A Linux distribution built in Rust.** Liquid glass, a dock, a Dynamic Island and an app store, light enough for a small laptop, and made for people who have never opened a terminal.

![The Fable OS desktop with the control centre open](docs/session.png)

## Built in Rust

Nearly everything you see and click is written in Rust: the window manager, the desktop, the login page and lock screen, the settings, the store, the file manager, the terminal, the wallet, the installer and the apps. Slint describes the windows of the apps, and a few shell and Python scripts build the packages and the image.

Underneath is plain Arch Linux, with its kernel, pacman, systemd and GRUB. Every package from Arch works, and updates come straight from there.

| | |
| --- | --- |
| ![Fable Settings](docs/settings.png) | ![Fable Store](docs/store.png) |
| ![Fable Partition Manager](docs/partitions.png) | ![The loading screen](docs/boot-splash.gif) |

## Fast to start

| From the kernel to the login page | |
| --- | --- |
| Virtual machine | 5.3 s |
| Entry-level laptop: Ryzen 3 3250U, 6 GB of memory | 11.7 s, about half of it waiting for the graphics driver |

Counted from the power button, that laptop takes 15.8 s.

## What is in it

| Part | What it is |
| --- | --- |
| [`wm/`](wm/) | **fable-win**, the window manager: lens glass that bends what is behind it, jelly windows, animations. Built on System76's cosmic-comp |
| [`shell/`](shell/) | The bar, dock, Dynamic Island, Start menu, control centre, widgets, notifications, lock screen and login page |
| [`settings/`](settings/) | Fable Settings: Wi-Fi, Bluetooth, look, display, sound, microphone, battery, users, updates, with Fable Firewall |
| [`store/`](store/) | Fable Store: one search over the Arch repositories, Flathub, the AUR and AppImages |
| [`files/`](files/) | Fable Files, the file manager. Converts files, and opens phones on a cable |
| [`terminal/`](terminal/) | Trident, the terminal |
| [`apps/`](apps/) | Viewer, music and video player, text editor, calculator, system monitor and the first tour |
| [`notes/`](notes/) | Fable Notes and sticky notes |
| [`connekt/`](connekt/) | Fab Connekt: files, clipboard, notifications, calls and music between phone and computer. The app for the phone is named in [`packages/`](packages/) |
| [`wallet/`](wallet/) | Fable Wallet: keeps the passwords of browsers and other programs, encrypted, and opens with the login |
| [`partitions/`](partitions/) | Fable Partition Manager: makes, resizes, renames, erases and deletes partitions |
| [`installer/`](installer/) | The installer: next to another system, in its place, or on the whole disk. Also goes back to the system from before an update |
| [`boot/`](boot/) | The boot menu and the loading screen |
| [`image/`](image/) | Builds the bootable image |
| [`packages/`](packages/) | All of the above as pacman packages |

Brave is the browser, LibreOffice the office suite and fish the shell.

## Install

**There is no image to download yet.** It will come as a signed ISO for a USB stick. Until then you can [build it yourself](image/), or add Fable OS to an Arch-based system as packages:

    git clone https://github.com/Tvnay/fable-os.git
    cd fable-os/packages
    makepkg -s
    sudo pacman -U fab-connekt-*.pkg.tar.zst fable-{apps,art,files,notes,partitions,session,settings,store,terminal}-*.pkg.tar.zst

Then log out and pick **Fable OS** on the login screen. Your current desktop stays in that list.

**Do not install every package in that folder.** `fable-name`, `fable-release` and `fable-live` are for the image: they rename your system, change who may act as administrator, and add the installer, which can erase disks. `fable-desktop` and `fable-lens` are an older theme and not part of Fable OS. What the others do is in [`packages/`](packages/).

Fable OS is young and has been tested on one laptop and in virtual machines. Keep a backup of anything you care about.

## Licences

Everything in Rust is GPL-3.0-only, like cosmic-comp. `boot/` and `desktop/` are MIT, except `desktop/lens/`, which is GPL-2.0-or-later. App names and logos belong to their owners.
