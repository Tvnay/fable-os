# Fable OS shell

![The Fable OS session](../docs/session.png)

Everything on the screen that is not a window: bar, dock, Dynamic Island, Start menu, control centre, menus, widgets, wallpaper and notifications. About 4,500 lines of Rust, without a GUI toolkit: every panel is an SVG drawn with [resvg](https://github.com/linebender/resvg) and shown through the layer-shell protocol. The glass itself comes from the [window manager](../wm/).

| | |
| --- | --- |
| **Dynamic Island** | A notch in the top edge of the screen while nothing happens; it comes loose as a round pill when something does. Shows charging, calls, a timer, music, notifications, volume, brightness and power mode. Any program that uses the microphone counts as a call. Click it for music controls or to start a timer. Its glass, darkness and wave are in Fable Settings. The wave is drawn, it does not follow the pitch of the music. |
| **Desktop** | Shows what is in the Desktop folder. New files line up from the top right down; drag them wherever you like and they stay there (`~/.config/fable-os/desk-places`). Double click opens, right click also renames, converts and moves to the trash. Hold a file still and a ring shows what it can become, as in [Fable Files](../files/). Drag files off it into any window, or drop files from any window on it or on one of its folders: they are moved, or copied while you hold Ctrl, and nothing is ever replaced. Right click beside them for a new folder or text document, Files, Trident, a sticky note, the wallpaper and the settings. |
| **Widgets** | Drag them where you want them; they stay there. Fable Settings puts them back. |
| **Control centre** | Separate pieces of clear glass that pour out of their button in the bar and back into it. Right click on Wi-Fi or Bluetooth shows the networks or devices, to connect right there. Power modes: Power saver, Balanced, Plus Ultra. |
| **Dock** | Left click opens, switches or minimises; middle click opens another window; right click pins and closes. It slides away under a maximised window and comes back at the bottom edge. |
| **Start menu** | Super key, or the first dock icon. Type to search, right click to pin. |

## Files it uses

In `~/.config/fable-os/`: `dock`, `start` and `recent` (one app per line), `theme` (`fable`, `ocean`, `forest`, `sunset`, `rose` or `graphite`), `wallpaper` (path of a picture; without one the theme brings its own), and `weather` (three lines: name, latitude, longitude). Without a `weather` file it uses the city set in the Plasma version, or shows no weather. The forecast comes from open-meteo.com, which receives the coordinates.

[Fable Settings](../settings/) writes these too: `dock-size` (30 to 60), `widgets` and `focus` (`on` or `off`), and `lock-minutes` (0 is never).

## Commands

`fable-shell` starts it. With a word it talks to the running one, which is how the keyboard shortcuts work: `start`, `centre`, `menu`, `switch`, `lock`, `screenshot`, `volume-up`, `volume-down`, `mute`, `bright-up`, `bright-down`, `play`, `next`, `previous`, `wallpaper FILE`, `timer MINUTES`, `reload` (read the files above again).

## Welcome

After login `fable-welcome` writes “fable” in clear glass over your wallpaper, then the desktop appears. Fable Settings › Animations switches it off.

## Lock screen

![The lock screen](../docs/lock-screen.png)

`fable-lock` locks the session, also before sleep and after the time chosen in Fable Settings. The window manager keeps everything locked until the right password comes, even if this program crashes; it then starts again by itself.

- The password is checked by the system, the same way as at login (`/etc/pam.d/fable-lock`). Arch blocks an account for ten minutes after three wrong passwords; the lock screen says so.
- The password stays in memory that is never swapped to disk and cannot be read by the user's other programs, and is wiped after the check.
- Your picture comes from `~/.face` or from the system's account settings.

## Password prompt

When a program wants to change the system, `fable-polkit` asks for the password. It waits with about 3 MB of memory; the window is a process of its own that ends with the answer. polkit's own helper does the checking, and it stops after three wrong passwords.

## File dialogs

When an app wants to open or save a file, `fable-portal` lets [Fable Files](../files/) ask for it. This works for every app that uses the desktop portal, such as Brave and Flatpak apps.

## Login page

`fable-lock login` is the same page as a login screen, for [greetd](https://sr.ht/~kennylevinsen/greetd/). The package `fable-login` sets it up but switches nothing on. It is tested against a stand-in for greetd only, so try it first on a computer where you can also log in another way:

    systemctl status display-manager            # note the name of the login screen you have now
    sudo systemctl enable --force greetd        # and `sudo systemctl enable --force OLD-NAME` to go back

It always starts Fable OS, and shows the standard Fable wallpaper, because it cannot read your files before you log in.

## Power modes

If power-profiles-daemon has a performance mode, the shell uses its three modes. Many laptops have no driver for it; there `fable-power` switches the processor's clock boost and speed governor directly:

| Mode | Clock boost | Governor |
| --- | --- | --- |
| Power saver | off | conservative |
| Balanced | on | schedutil |
| Plus Ultra | on | performance |

## Sharing the screen

When an app wants to share the screen in a call, `fable-portal` asks which screen or window with `fable-share`, then copies it to PipeWire (`src/cast.rs`). A notification with a Stop button stays for as long as something is shared. An app that shared something may show the same thing again until it is closed; after that it has to ask.

## Screen reader

`Super Alt S` turns `fable-speak` on and off, and so does Accessibility in Fable Settings. It says what has the keyboard in every app that supports accessibility (AT-SPI), and the controls of the bar, dock and Start menu under the mouse. It speaks with espeak-ng in the language of the system. It does not read whole documents; Orca, in Fable Store, does.

## Not there yet

Album covers from the web, and working the bar and control centre with the keyboard alone.
