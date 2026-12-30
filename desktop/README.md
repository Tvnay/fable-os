# Fable OS

A liquid glass desktop for KDE Plasma 6, on any Linux distro. It is a theme and widget set, not a separate operating system.

    ./install.sh      # current user only, no root; run it again after a Plasma update
    ./install.sh --reset-layout   # also rebuild the bar, dock and widget positions
    ./uninstall.sh    # puts back the desktop you had before installing

- **Lens:** a small KWin plugin (`lens/`) bends whatever is behind the dock, the control centre and KDE app windows, live. It also gives the top bar the colour of a maximised app. `install.sh` builds it for your exact KWin; log out and in once to start it, and again after an update that changes `lens/`.
- **Building the lens** needs a C++ compiler and the KWin development files (on Arch, `kwin` has them; elsewhere look for `kwin-devel` or `kwin-dev`). Without them everything else still works, and the glass bends the wallpaper only.
- **Safety:** if KWin crashes within 30 seconds of starting the lens, the lens stays off until you run `install.sh` again.
- **Start menu:** the grid button in the dock, the search button in the bar or the Meta key opens it. It has your pinned apps, recent apps and files, all apps, and lock, sleep, restart and shut down. Type to search. Right-click an app to pin or unpin it.
- **Icons:** folders, file types and the main apps have their own art; any other app sits on a white tile inside the dock and launcher. Edit `src/build.py` to add more.
- **Dock:** windows and icons pass behind it. It slides away while an app is maximised; push the bottom edge to bring it back.
- **Widgets:** drag them anywhere. The glass follows any wallpaper you pick in the desktop settings.
- **Weather:** click the widget to choose a city. Its coordinates go to open-meteo.com every 30 minutes.
- **Limits:** glass windows are for KDE's own apps in dark mode (the list is `APPS` in `lens/lens.cpp`). Browsers, video and image viewers stay solid because dark pixels there are content. It does not run on GNOME, Xfce or Plasma 5. Tested on Plasma 6.8.4, one screen, 100% scale only.

`uninstall.sh` restores panels, colours and window settings as they were, so Plasma changes made after installing are lost.

To change the design, edit `src/build.py` and run it. The other sources build with:

    rsvg-convert -w 2560 -h 1440 src/wallpaper.svg -o wallpaper/FableOS/contents/images/2560x1440.png
    src/build-shaders.sh
