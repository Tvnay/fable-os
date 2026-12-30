import QtQuick
import org.kde.plasma.plasmoid
import "../../../../fableos" as Fable

// Each tile loads on its own, so a missing service on some distro only hides that tile.
Item {
    id: hub
    property point windowPos
    Fable.ScreenCopy { id: copy }
    Fable.Shell { id: shell }
    readonly property var backdrop: copy.status === Image.Ready ? copy : null
    readonly property point offset: Qt.point(windowPos.x - copy.screen.x, windowPos.y - copy.screen.y)
    readonly property var run: shell.run
    property alias lens: link.active
    Fable.LensLink {
        id: link
        window: hub.Window.window
        // Same rectangles as the tiles below.
        panes: [[6, 8, 136, 62], [6, 78, 136, 62], [150, 8, 136, 132], [6, 148, 136, 56], [150, 148, 64, 56], [222, 148, 64, 56], [6, 212, 280, 44], [6, 262, 280, 44]]
            .map(r => { const at = hub.mapToItem(null, r[0], r[1]); return [at.x, at.y, r[2], r[3], Math.min(28, r[3] / 2), Math.min(34, r[3] / 2), 1.6] })
    }

    component Slot: Loader { onLoaded: item.centre = hub }
    Slot { x: 6;   y: 8;   width: 136; height: 62; source: "Wifi.qml" }
    Slot { x: 6;   y: 78;  width: 136; height: 62; source: "Bluetooth.qml" }
    Slot { x: 150; y: 8;   width: 136; height: 132; source: "Media.qml" }
    Slot { x: 6;   y: 148; width: 136; height: 56; source: "Focus.qml" }
    Tile {
        x: 150; y: 148; width: 64; height: 56; centre: hub; icon: "contrast"; name: "Light or dark"
        onClicked: hub.run("if [ \"$(kreadconfig6 --file kdeglobals --group General --key ColorScheme)\" = FableOS ]; then plasma-apply-colorscheme BreezeLight; else plasma-apply-colorscheme FableOS; fi")
    }
    Tile { x: 222; y: 148; width: 64; height: 56; centre: hub; icon: "camera-photo-symbolic"; name: "Screenshot"; onClicked: hub.run("spectacle") }
    Slot { x: 6; y: 212; width: 280; height: 44; source: "Brightness.qml" }
    Slot { x: 6; y: 262; width: 280; height: 44; source: "Sound.qml" }
}
