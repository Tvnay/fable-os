import QtQuick
import org.kde.plasma.plasmoid

// The wallpaper as drawn on this screen, for glass in other windows.
Image {
    readonly property rect screen: Plasmoid.containment ? Plasmoid.containment.screenGeometry : Qt.rect(0, 0, 1, 1)
    source: Plasmoid.containment ? Backdrop.urlFor(Plasmoid.containment.screen) : ""
    width: screen.width; height: screen.height
    visible: false; cache: false
}
