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

Drag files onto a folder or a place in the sidebar to move them; hold Ctrl to copy. They can also go to the desktop, to another window of Files or into any program that takes files, and files dragged from there can be dropped here. Drag from empty ground, such as the strip below the list, to draw the rectangle. Right click, **Move to…** asks for the folder.

Hold a file still for half a second and a ring opens around it with everything it can become. Move onto a part and let go: the new file appears beside the old one, which stays as it is. Let go in the middle to change nothing, or move past the ring to drag the file as usual. **Convert To** in the right-click menu does the same. Documents need WordCraft (from Fable Store) or LibreOffice; pictures, films, music, archives and PDFs work without either.

The field at the bottom takes a folder to go to, or a command to run in the folder on screen.

## Phones

Plug an Android phone in, unlock it and choose “File transfer” on it: it appears in the sidebar like a USB stick. The arrow beside its name says when the cable can come out. [mtp-mount](https://crates.io/crates/mtp-mount), also in Rust, shows it as a folder, so other programs can open and save files there too. Phones have no trash: deleting there is forever, and Files asks first.

## How it looks after your files

- Nothing is overwritten. When a name is taken you choose: keep both, replace, or skip. Replace moves the old one to the trash.
- A copy grows under a hidden name and appears only when it is complete, so a cancelled copy leaves nothing half done.
- Moving to another drive removes the original only after the whole copy is there. For a phone, Files asks it for the size of every file first.

`cargo test` checks all of this on real files in a temporary folder.

## Choosing files for another program

    fable-files --pick open|many|folder|save [--title T] [--button B] [--name N] [--suit "*.png image/jpeg"] [FOLDER]

prints each chosen path followed by a zero byte. Without a choice it prints nothing and ends with 1.

## Not there yet

Converting iPhone photos (HEIC) and PDFs to documents, previews of pictures, network folders, own favourites in the sidebar, and a search through subfolders. Labels use the same tags as KDE's Dolphin.
