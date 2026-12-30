import QtQuick
import org.kde.kirigami as Kirigami
import org.kde.plasma.plasmoid

// Glass for desktop widgets: refracts the live wallpaper, and drags the widget it belongs to.
Glass {
    id: g
    readonly property Item wall: Plasmoid.containment ? Plasmoid.containment.wallpaperGraphicsObject : null
    backdrop: wall
    origin: Qt.point(Kirigami.ScenePosition.x, Kirigami.ScenePosition.y)
    onWallChanged: Backdrop.register(Plasmoid.containment.screen, wall)
    // Text on clear glass: dark over bright wallpaper, white over dark.
    readonly property bool bright: 0.2126 * look.average.r + 0.7152 * look.average.g + 0.0722 * look.average.b > 0.5
    readonly property color ink: bright ? "#17181b" : "white"
    Kirigami.ImageColors { id: look; source: g }
    Timer { id: relook; interval: 400; running: true; onTriggered: look.update() }
    Connections { target: Backdrop; function onGrabsChanged() { relook.restart() } }
    onOriginChanged: relook.restart()
    onWidthChanged: relook.restart()
    Component.onCompleted: Backdrop.register(Plasmoid.containment.screen, wall)

    DragHandler {
        target: null
        dragThreshold: 6
        property Item box           // Plasma's container for this widget
        property point start
        function container() {
            let i = g.parent
            while (i && typeof i.cancelEdit !== "function") i = i.parent
            return i
        }
        readonly property Item layout: box ? box.layout : null
        onActiveChanged: {
            if (active) {
                box = container()
                if (!box) return
                start = Qt.point(box.x, box.y)
                layout.releaseSpace(box)
                box.z += 1
            } else if (box) {
                box.z -= 1
                layout.positionItem(box)
                layout.save()
                box = null
            }
        }
        onActiveTranslationChanged: {
            if (!box) return
            box.x = Math.max(0, Math.min(layout.width - box.width, start.x + activeTranslation.x))
            box.y = Math.max(0, Math.min(layout.height - box.height, start.y + activeTranslation.y))
        }
    }
}
