# Fable Settings

![Fable Settings](../docs/settings.png)

The settings of Fable OS in one Rust program: Wi-Fi, Bluetooth, Appearance, Dynamic Island, Animations, Display, Sound, Notifications, Battery, Keyboard & Mouse, Default Apps, Users, Updates and About.

`fable-settings` opens it. Add a page to go straight there: `wifi`, `bluetooth`, `appearance`, `island`, `animations`, `display`, `sound`, `notifications`, `battery`, `input`, `apps`, `users`, `updates`, `about`.

## Good to know

- Search at the top left finds single settings, also under other names: “wiggle” leads to Jelly windows.
- A theme on the Appearance page sets the accent colour, the sidebars and the wallpaper. The desktop, Settings, Files and the Store follow at once. KDE apps keep their colours.
- A new resolution, size or rotation goes back by itself after 15 seconds unless you press Keep, so a black screen fixes itself.
- Wi-Fi passwords go straight to NetworkManager, never onto a command line where other programs could read them.
- Passwords of users are changed in a terminal by `passwd`. Fable Settings never sees them.
- A city for the weather is looked up at open-meteo.com, which receives the name you type.
- It talks to the services that do the work (NetworkManager, BlueZ, PulseAudio or PipeWire, AccountsService, UPower). The look, the dock, the keyboard and the display settings only do something in the Fable session.

## Not there yet

Wi-Fi with a company or school login, hidden networks, Bluetooth devices that need a typed code, date and language, night light, and notifications per app.
