# Boot menu and loading screen

| Boot menu (GRUB) | Loading screen (Plymouth) |
| --- | --- |
| ![Boot menu](../docs/boot-menu.png) | ![Loading screen](../docs/boot-splash.gif) |

GRUB and Plymouth are existing programs, not Rust; everything you see in them is Fable's. The trident of the loading screen is the progress bar: on pure black it lights up from the bottom as the system starts. The screen also asks for the password of an encrypted disk.

The package `fable-boot` installs both but switches nothing on.

## Loading screen

Works with any boot loader. `splash` has to be on the kernel command line and `plymouth` in the `HOOKS` of `/etc/mkinitcpio.conf`; many systems have both already.

    plymouth-set-default-theme                      # shows the theme you have now; note it
    sudo plymouth-set-default-theme -R fable        # and with the old name to go back

## Boot menu

For systems that start with GRUB 2.16 (older ones may not read the settings file). The settings are in `/etc/default/grub.d/fable.cfg`; your own `/etc/default/grub` stays as it is.

    sudo grub-mkconfig -o /boot/grub/grub.cfg

Do not install GRUB next to another boot loader only for the looks.

## Changing the pictures

Edit the drawings in `src/` and run `./build.sh`. It needs `rsvg-convert`, `ffmpeg` and `grub-mkfont`.
