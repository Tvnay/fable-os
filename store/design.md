# Fable Store: design

Status: version 1 is built. This is the plan it was built from, updated where the build differs.

## Why
One place to find, install, update and remove software on an Arch-based system, whichever source it comes from. It is the first Rust piece of Fable OS and has to be useful on today's desktop, before any OS image exists.

Order agreed: Fable Store, then the core system packages, then the OS image last.

## Goals
- One search over the Arch repositories, Flathub and the AUR, with results as you type.
- One result per app. Its sources are a choice inside that result, not three duplicates.
- Install, remove and update everything from one window.
- Make AUR risk visible, and limit what a bad package can reach.
- Fable look: glass window, our icons, our name.

## Not in version 1
Reviews and ratings, accounts, paid apps, theme picker, Snap, and other distros' package managers.

AppImage was left out too, because it has no central catalogue to search. It came later in the form that needs none: the store runs, adds and removes AppImage files that you already have.

## Must never happen
- An AUR package gets installed without the user having seen where it comes from.
- A partial upgrade. Arch breaks if one package is updated against old libraries.
- The window, or any build, runs as root.

## Approaches considered
| | Trade-off | |
|---|---|---|
| New Rust app on existing engines | We write the search, the merging and the screens. libalpm, pacman, flatpak and makepkg do the package work. | **Chosen** |
| Fork COSMIC Store | Already Rust with Flatpak. But system packages reportedly go through PackageKit, there is no AUR support that we found, and it looks like COSMIC. We would replace most of it. | |
| Fork CachyOS Package Installer | Already does Arch and AUR, and is only 7 MB. But it is C++ and Qt, not Rust, and appears to have no Flatpak. | |

## How it works
```
 fable-store (your user)                       pkexec pacman … (root, asks for your password)
 ├─ search index  repos + Flathub + AUR        ├─ install / remove named repo packages
 ├─ screens (Slint)                            ├─ full system update
 ├─ Flatpak installs (its own permissions)     └─ install a package file that was just built
 └─ AUR builds through makepkg, inside a sandbox
```
- **Repositories:** read with libalpm (Rust `alpm` crate). Changes go through `pkexec pacman`, so there is no root code of our own.
- **Names:** every package name is checked against a strict pattern before it reaches a command.
- **Flatpak:** the `flatpak` command, which handles its own permissions and progress.
- **AUR:** git fetches the build files, libalpm resolves dependencies, makepkg builds exactly the reviewed commit. This replaced paru, which cannot promise that what you reviewed is what it builds.
- **Names, icons, descriptions:** the AppStream catalogues already on disk. 1,648 entries for `extra` and 4,905 for Flathub, against 16,702 repo packages. Packages without an entry are listed under "System packages".
- **Screens:** Slint, a Rust UI toolkit whose layout language is close to the QML we already use. GPL-3.0 for the store fits its licence.

### Search
- All three catalogues are held in a local index, so typing never waits for the network and searches never leave the computer.
- The AUR publishes its full package list as one file. We fetch it at most once a day. To confirm while building: its size and current usage rules.
- Order: exact name, then name starts with, then name contains, then description.

### Merging sources into one result
1. Repo and Flathub entries merge when their AppStream ID is the same.
2. An AUR package joins only when its name matches a repo package or known app after removing `-bin` or `-git`.
3. When in doubt, show it separately. A wrong merge could install the wrong app.

Default source: Arch repo, then Flathub, then AUR. The user can switch it per app.

### AUR safety
| Risk | What the store does |
|---|---|
| Build script steals files from home | Builds run in a sandbox (bubblewrap) that cannot see the home folder, keys or browser data |
| A trusted package is taken over | Before an update, show what changed in the build script, and warn if the maintainer changed |
| Look-alike names | Show maintainer, votes, age and last change. Warn for new packages and for names close to a repo package |
| Install scripts that run as root | The sandbox does **not** stop these. The script is shown, and installing needs a separate confirmation |

The store never calls an AUR package "safe". It says what it knows.

### Updates
- One list, one button. System packages always update together, then Flatpak, then AUR.
- AUR updates that need a look wait for the user and don't block the rest.
- If installing fails because the local package list is out of date, offer a full update. Never refresh the list for one package alone.
- Snapshots are left to the system: some distros already take one around every pacman change.

### When things go wrong
- No network: search and removal still work, and installs say why they can't.
- A failed AUR build changes nothing on the system, and the log is one click away.
- Another package tool is running: say so and wait. Never delete pacman's lock file.
- Closing the window during a system change is held back until it has finished.

## Screens
```
┌──────────────────────────────────────────────────────────┐
│  Discover   Installed   Updates 12        ⌕ Search        │
├──────────────────────────────────────────────────────────┤
│  [icon] VLC            Media player                       │
│         Arch ▾  · also on Flathub, AUR         [Install]  │
│  [icon] VLC Git        Built from source                  │
│         AUR · review needed                    [Review]   │
└──────────────────────────────────────────────────────────┘
```
Discover, Installed, Updates, and an app page with sources and details (app screenshots come later). Everything works from the keyboard and has labels for screen readers.

## How we'll know it's good
Checked on a laptop with a Ryzen 3 3250U:
- Results appear within 50 ms of a key press.
- Window opens in under 1 second.
- Under 120 MB of memory while open, and nothing left running once closed.
- Automated tests for merging, version comparison and the name checks.
- Install and remove tested against a copy of the package database, never first on a real system.
- A test AUR package that tries to read the home folder must fail to.

These numbers are targets, not measurements.

## Build order
1. Search over all three sources in a terminal tool: proves the index and merging.
2. The window, read-only.
3. Repo and Flatpak install, remove, update.
4. AUR with sandbox and review.
5. Package it as `fable-store`.

Each step is usable before the next starts. 

## Left to the builder
Module layout, index format, exact Slint styling, wording of small messages.

## What comes after: core system packages
- `fable-desktop`: theme, dock, launcher, widgets, control centre, icons
- `fable-lens`: rebuilt automatically when KWin updates
- `fable-store`
- `fable-os`: installs all of the above and sets the defaults

They install onto an existing Arch or Arch-based system, so moving to Fable OS needs no reinstall.
