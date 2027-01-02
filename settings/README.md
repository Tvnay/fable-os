# Fable Settings

![Fable Settings](../docs/settings.png)

The settings of Fable OS in one Rust program, laid out like the settings of macOS: a sidebar with groups, and under **General** the computer with its picture, processor, memory, graphics, storage and version.

`fable-settings` opens it. Add a page to go straight there: `wifi`, `bluetooth`, `appearance`, `island`, `animations`, `display`, `sound`, `notifications`, `battery`, `input`, `apps`, `users`, `firewall`, `updates`, `about`. The firewall also stands in the Start menu, as **Fable Firewall**. Partitions have [an app of their own](../partitions/).

## Good to know

- Search at the top left finds single settings, also under other names: “wiggle” leads to Jelly windows.
- A theme on the Appearance page sets the wallpaper and the accent colour of the desktop, Files, Notes and the small apps, which follow at once. Settings, the Store and KDE apps keep their colours.
- A new resolution, size or rotation goes back by itself after 15 seconds unless you press Keep, so a black screen fixes itself.
- Wi-Fi passwords go straight to NetworkManager, never onto a command line where other programs could read them.
- Passwords of users are changed in a terminal by `passwd`. Fable Settings never sees them.
- A city for the weather is looked up at open-meteo.com, which receives the name you type.
- It talks to the services that do the work (NetworkManager, BlueZ, PulseAudio or PipeWire, AccountsService, UPower). The look, the dock, the keyboard and the display settings only do something in the Fable session.

## Microphone

**Clear voice** on the Sound page puts a filter between the microphone and all apps: others no longer hear themselves from your speakers, and fans and keyboards get quieter. If you like, it also keeps your voice at one loudness. It is the echo canceller of web browsers, which PipeWire brings along. It takes 12 MB of memory and no processor time while no app listens. **Hear yourself** records four seconds and plays them back.

## Fable Firewall

A page on top of [ufw](https://launchpad.net/ufw): on or off, who may be reached, and which of your programs wait for other devices while nobody gets through. The first time such a program appears, Fable asks whether to let others reach it. Changing anything needs your password.

## Drivers

About shows a driver that fits this computer and is not installed, for NVIDIA cards (GTX 16 and RTX) and Broadcom Wi-Fi, and opens it in Fable Store. Everything else is in the kernel.
