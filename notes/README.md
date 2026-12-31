# Fable Notes

![Fable Notes](../docs/notes.png)

Two small programs in one, in Rust:

- **Fable Notes** (`fable-notes`): a list of notes with search. The first line is the title. Everything is saved while you type.
- **Fable Stickies** (`fable-notes --stickies`): coloured notes in windows of their own. Starting it again adds a new one. In the Fable session they come back at login, where you left them and at the same size. Closing a note only puts it away until then; the bin deletes it.

Notes are plain text files in `~/.local/share/fable-os/notes` and `~/.local/share/fable-os/stickies`, so any editor and any backup can read them. A deleted note goes to the trash.

`cargo test` checks saving, searching and deleting on real files in a temporary folder.

## Not there yet

Bold text, pictures, folders and sync. With several monitors, sticky notes do not remember which one they were on.
