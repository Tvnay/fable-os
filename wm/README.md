# Fable OS window manager

![Konsole in the Fable window manager](../docs/window-manager.png)

The start of Fable's own Rust desktop: [cosmic-comp](https://github.com/pop-os/cosmic-comp) `epoch-1.12.0` with the Fable look added.
It is not part of the packages yet, and it does not replace KDE.

| Added by `fable.patch` | |
| --- | --- |
| Lens glass | Bends what is behind a pane, with the same optics as the Plasma desktop (`desktop/src/optics.glsl`). The bar, dock and widgets are clear; windows are frosted so text stays readable. |
| Window buttons | Close, minimise and zoom on the left. Symbols appear under the pointer; the buttons are grey when the window is not active. |
| One pane per window | Title bar and content share one sheet of glass, with a light tint so the title stays readable. |

`defaults/` holds the settings: rounder corners, frosted windows, no coloured outline.

An app's window is glass only if the app asks for it through the `ext-background-effect-v1` protocol. Other windows keep their own solid background.

## Build and try it

Needs Rust, clang, and the development files for libseat, libinput, libdisplay-info 0.4, mesa and libxkbcommon.

```sh
./build.sh
XDG_DATA_DIRS=$PWD/defaults:/usr/local/share:/usr/share COSMIC_BACKEND=winit ~/.cache/fable-wm/target/release/cosmic-comp konsole
```

This opens it in a window on your current desktop.

## License

cosmic-comp is GPL-3.0-only, so `fable.patch` and the window manager built from it are too. See the
[license text](https://github.com/pop-os/cosmic-comp/blob/epoch-1.12.0/LICENSE).
