# Fable OS window manager

![Konsole in the Fable window manager](../docs/window-manager.png)

The window manager of the Fable OS session: [cosmic-comp](https://github.com/pop-os/cosmic-comp) `epoch-1.12.0` with the Fable look added.
The `fable-session` package installs it as `/usr/lib/fable-os/fable-win`, next to any other desktop.

| Added by `fable.patch` | |
| --- | --- |
| Lens glass | Bends what is behind a pane, with the same optics as the Plasma desktop (`desktop/src/optics.glsl`). The dock, control centre and widgets are clear, the bar has no glass; windows are frosted so text stays readable. |
| Window buttons | Close, minimise and zoom on the left. Symbols appear under the pointer; the buttons are grey when the window is not active. |
| Several panes per panel | A panel gets one piece of glass for every rectangle of its blur region, as in the control centre. |
| Animations | Windows wobble like jelly while you move them, pour into their dock icon (the control centre into its button in the bar), glide when maximised, grow when opened and fade away when closed. Each can be switched off in Fable Settings. |
| Drawing first | Its drawing threads go before ordinary programs, as in KWin, so the picture does not stutter on a busy computer. |
| Night light | Warmer colours in the evening. Screenshots and shared screens keep their real colours. On a turned screen, pictures taken while it is on come out wrong for now. |
| Sticky notes | Fable Stickies come back at the place and size they had, kept in `~/.config/fable-os/sticky-places/`. An app cannot do that by itself on Wayland. |
| Dragging files | Ctrl copies them, whatever the window under the mouse would do. |
| Icons for every app | An app that does not say its name, like Discord, gets the name of the launcher entry it was started from, so the dock shows its own icon. |
| Shortcuts in a session | Keyboard shortcuts also work when it is started with the shell as its one program. |
| Window size | A new window that fits the screen opens at the size it asks for, in the middle. |
| One pane per window | Title bar and content share one sheet of glass, with a light tint so the title stays readable. |

`defaults/` holds the settings: rounder corners, frosted windows, no coloured outline, and the keyboard shortcuts.

An app's window is glass only if the app asks for it through the `ext-background-effect-v1` protocol. Other windows keep their own solid background.

## Build and try it

Needs Rust, clang, and the development files for libseat, libinput, libdisplay-info 0.4, mesa and libxkbcommon.

```sh
./build.sh
XDG_DATA_DIRS=$PWD/defaults:/usr/local/share:/usr/share COSMIC_BACKEND=winit ~/.cache/fable-wm/target/release/fable-win trident
```

This opens it in a window on your current desktop.

## License

cosmic-comp is GPL-3.0-only, so `fable.patch` and the window manager built from it are too. See the
[license text](https://github.com/pop-os/cosmic-comp/blob/epoch-1.12.0/LICENSE).
