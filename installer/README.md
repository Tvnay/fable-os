# Installer

Three small programs in Rust:

- `fable-setup` is the window: language, keyboard, time zone, Wi-Fi, disk, account, and one last look. It changes nothing by itself.
- `fable-install` does the work as root. It reads the answers from its input (the password never appears in a command line), checks them again, and refuses to run anywhere but in the live system. Disks in use, such as the stick itself, are not offered.
- `fable-undo` stays on the installed system. Before every update it keeps the system as it was, and the boot menu offers the last five under “Go back to before an update”. `Fable Settings › Updates › Keep this one` makes an older one the normal system again.

## The disk

| Part | Place |
| --- | --- |
| 1 MB | start of older computers (BIOS) |
| 512 MB, FAT | `/efi`, start of newer computers |
| the rest, btrfs | `@` the system, `@home` your files, `@log`, `@pkg`, `@undo` older systems |

“Next to what is there” uses the largest free space on a disk that already starts the modern way, and its existing EFI partition. It does not shrink other systems. “Choose partitions yourself” does: make a partition smaller, replace one with Fable OS, erase or delete one, and add new ones. Nothing is written before the last page, which lists every change.

`live/` holds what only the USB stick needs. It is in the package `fable-live`, which the installer removes from the system it installs.

There is no disk encryption yet. Try it in a virtual machine first: it erases disks.
