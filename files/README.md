# Fable Files

![Fable Files](../docs/files.png)

A file manager in Rust with tabs, places, labels and undo.

| Key | Does |
| --- | --- |
| Enter, Backspace | Open, go to the folder above |
| Space, Ctrl or Shift with a click, or a rectangle drawn with the mouse | Select several |
| F2, F3, F4 | Rename, view, edit |
| F5 | Reload |
| F7, F8 | New folder, move to the trash (with Shift: delete forever) |
| Ctrl+C, X, V, Z | Copy, cut, paste, undo the last move or rename |
| Ctrl+T, W, H, F, L | New tab, close tab, hidden files, filter, command line |

Drag files by their icon or name onto a folder or a place in the sidebar to move them; hold Ctrl to copy. They can also go to the desktop, to another window of Files or into any program that takes files, and files dragged from there can be dropped here. Drag from anywhere else to draw the rectangle. Right click, **Move to…** asks for the folder. The field at the bottom takes a folder to go to, or a command to run in the folder on screen.

## How it looks after your files

- Nothing is overwritten. When a name is taken you choose: keep both, replace, or skip. Replace moves the old one to the trash.
- A copy grows under a hidden name and appears only when it is complete, so a cancelled copy leaves nothing half done.
- Moving to another drive removes the original only after the whole copy is there.

`cargo test` checks all of this on real files in a temporary folder.

## Choosing files for another program

    fable-files --pick open|many|folder|save [--title T] [--button B] [--name N] [--suit "*.png image/jpeg"] [FOLDER]

prints each chosen path followed by a zero byte. Without a choice it prints nothing and ends with 1.

## Not there yet

Previews of pictures, phones, network folders, own favourites in the sidebar, and a search through subfolders. Labels use the same tags as KDE's Dolphin.
