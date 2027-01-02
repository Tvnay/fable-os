# Fable Store

One place to find, install, update and remove apps on Arch-based systems: the Arch repositories (and any other repository in `pacman.conf`), Flathub, and the AUR. Written in Rust.

![Fable Store](../docs/store.png)

- **One search.** An app that exists in several places is one result with a button for each source. The catalogue is kept on your computer, so what you type is never sent anywhere.
- **AUR with a review.** You see the build files (or what changed since last time) and warnings about new packages, changed maintainers, few votes and look-alike names. What you reviewed is exactly what gets built.
- **A page for every app**, with its description, screenshots, version and source, and a first page with trending and popular apps, laid out like the Microsoft Store.
- **Trending.** Among them are the 18 open-source [Crafting Apps](https://getartcraft.com/apps): documents, spreadsheets, presentations, PDFs, photos, video, sound and more. They are early versions, so keep copies of important files.
- **AppImages.** Double-click one, or use "Open AppImage…" in the Library. Run it once, or add it to your apps: it is copied to `~/Applications` and gets a place in the launcher. A newer version replaces the old one. AppImages that CachyOS's installer added are listed too.
- **Builds in a sandbox.** An AUR build cannot see your files, your keys or your session.
- **Never runs as root.** Changes go through `pkexec pacman`, which shows the command and asks for your password.

## Install

    sudo pacman -S --needed rust flatpak archlinux-appstream-data pacman-contrib bubblewrap git base-devel
    ./install.sh

`./install.sh --remove` takes it out again. From a terminal, `fable-store search vlc` prints results.

## Know the limits

- The AUR sandbox has network access, because builds download their sources. A build can reach other devices and services on your network.
- After a build, the package itself is installed by pacman. If it has an install script, that script runs as root; the store asks you to confirm that you read it.
- An AppImage has no review and no sandbox. It can read and change all your files, so only open one that you got from its maker. The store does not look for newer versions.
- A review only helps if you read it. Prefer the Arch or Flathub source when there is one.
- Screenshots come from the servers of the app's makers, which see your internet address when you open its page. Ratings and paid apps are not included.

## How it works

| File | Job |
| --- | --- |
| `src/index.rs` | Builds the catalogue in a separate process, and searches it |
| `src/ops.rs` | Installs, removes and updates through pacman and Flatpak |
| `src/aur.rs` | Fetches, reviews and builds AUR packages |
| `src/images.rs` | Runs, adds and removes AppImages |
| `src/main.rs`, `ui/app.slint` | The window |

The first build takes a while: about 15 minutes on a small 2-core laptop.

`cargo test --release` runs the checks, including one that a build cannot read your home folder.

Licence: GPL-3.0.
