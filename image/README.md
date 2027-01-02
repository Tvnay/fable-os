# The bootable image

`build.sh PACKAGES OUT.iso` makes the image that goes on a USB stick. It runs without root, on any system with pacman, and needs about 20 GB of space. The first run downloads about 2 GB.

`packages.txt` is what a fresh Fable OS holds, besides what `fable-os` and `fable-release` already bring: drivers, printing, fonts, LibreOffice. `PACKAGES` is a folder with Fable's own packages (see [`packages/`](../packages/)) and `brave-bin`.

The stick starts on computers with UEFI and with BIOS. It opens the desktop without a password, and [the installer](../installer/) with it. Nothing is written to a disk before you press Install on its last page.

Secure Boot has to be off: nobody has signed Fable's boot menu.

## Signing it

With the key that signs the packages, so people can check that the image is really yours:

```sh
gpg --detach-sign fable.iso && sha256sum fable.iso > fable.iso.sha256
```

## Trying it

```sh
qemu-system-x86_64 -enable-kvm -m 3G -smp 2 -vga virtio -cdrom fable.iso
```
