# Fable OS shell

![The Fable OS session](../docs/session.png)

Everything on the screen that is not a window: bar, dock, Dynamic Island, Start menu, control centre, menus, widgets, wallpaper and notifications. One Rust program of about 2,800 lines, without a GUI toolkit: every panel is an SVG drawn with [resvg](https://github.com/linebender/resvg) and shown through the layer-shell protocol. The glass itself comes from the [window manager](../wm/).

| | |
| --- | --- |
| **Dynamic Island** | Shows music, notifications, volume, brightness, charging and power mode. Click it for music controls, or for the time and battery when nothing plays. |
| **Control centre** | Separate pieces of clear glass. Power modes: Power saver, Balanced, Plus Ultra. |
| **Dock** | Left click opens, switches or minimises; middle click opens another window; right click pins and closes. It slides away under a maximised window and comes back at the bottom edge. |
| **Start menu** | Super key, or the first dock icon. Type to search, right click to pin. |

## Files it uses

In `~/.config/fable-os/`: `dock`, `start` and `recent` (one app per line), `wallpaper` (path of a picture), and `weather` (three lines: name, latitude, longitude). Without a `weather` file it uses the city set in the Plasma version, or shows no weather. The forecast comes from open-meteo.com, which receives the coordinates.

[Fable Settings](../settings/) writes these too: `dock-size` (30 to 60), `widgets` and `focus` (`on` or `off`), and `lock-minutes` (0 is never).

## Commands

`fable-shell` starts it. With a word it talks to the running one, which is how the keyboard shortcuts work: `start`, `centre`, `menu`, `switch`, `lock`, `screenshot`, `volume-up`, `volume-down`, `mute`, `bright-up`, `bright-down`, `play`, `next`, `previous`, `wallpaper FILE`, `reload` (read the files above again).

## Power modes

If power-profiles-daemon has a performance mode, the shell uses its three modes. Many laptops have no driver for it; there `fable-power` switches the processor's clock boost and speed governor directly:

| Mode | Clock boost | Governor |
| --- | --- | --- |
| Power saver | off | conservative |
| Balanced | on | schedutil |
| Plus Ultra | on | performance |

## Not there yet

A list of earlier notifications, buttons in notifications, album covers from the web, panels on more than one screen, and screen reader support.
