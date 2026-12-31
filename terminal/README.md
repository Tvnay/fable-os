# Trident

![Trident](../docs/terminal.png)

The terminal of Fable OS: see-through glass, golden colours, about 14 MB of memory. Written in Rust. `alacritty_terminal` understands what programs print; the window, the drawing and the keys are here.

| Keys | |
|---|---|
| Ctrl+Shift+T / W / N | new tab / close tab / new window |
| Ctrl+Tab, Ctrl+Page Up/Down | other tab |
| Ctrl+Shift+C / V | copy / paste (middle click pastes what you marked) |
| Ctrl+Shift+F | find |
| Ctrl with +, -, 0 or the wheel | text size |
| Shift+Page Up/Down, Home, End | scroll |

`trident --workdir FOLDER --hold -e COMMAND` opens in a folder, runs a command and stays open when it has finished.

Closing a tab or the window while a program still runs asks once. Pasted text cannot press keys: escape codes are taken out.

## Not there yet

Clickable links, split panes, a settings page and pictures inside the terminal.
