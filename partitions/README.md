# Fable Partition Manager

![Fable Partition Manager](../docs/partitions.png)

Shows every disk as a bar and changes what is on it. Written in Rust, on top of UDisks.

| Button | What it does |
| --- | --- |
| New Partition | Uses free space, with a name, a size and the kind of computer it is for |
| Resize | Smaller or bigger, and the files stay: Btrfs, ext4 and NTFS. exFAT and FAT32 cannot do it |
| Rename, Open | A new name, or its files in Fable Files |
| Erase, Delete | Empties a partition, or turns it into free space |
| Erase Disk | One empty partition on the whole disk |

The partition Fable OS runs from can change its size while you work. Nothing else that the running system needs can be touched.

Before every change it reads the disk again and stops if something else is there than what you saw. Copy important files somewhere else before you resize: a power cut in the middle can damage them.

`cargo test --release` runs the checks.

Licence: GPL-3.0.
