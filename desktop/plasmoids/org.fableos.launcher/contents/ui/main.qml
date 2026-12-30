import QtQuick
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.plasma.plasmoid
import org.kde.plasma.core as PlasmaCore

PlasmoidItem {
    id: root
    preferredRepresentation: fullRepresentation
    fullRepresentation: Item {
        id: button
        Layout.minimumWidth: 28; Layout.maximumWidth: 28
        Kirigami.Icon { anchors.centerIn: parent; width: 16; height: 16; source: "search"; isMask: true; color: "white"; opacity: hover.hovered || popup.visible ? 1 : 0.9 }
        HoverHandler { id: hover }
        TapHandler { onTapped: popup.visible = !popup.visible }
        Accessible.role: Accessible.Button; Accessible.name: "Applications"
        Connections { target: Plasmoid; function onActivated() { popup.visible = !popup.visible } }     // Meta key and the dock's Applications tile

        PlasmaCore.Dialog {
            id: popup
            readonly property rect screen: Plasmoid.containment.screenGeometry
            location: PlasmaCore.Types.Floating
            flags: Qt.WindowStaysOnTopHint | Qt.FramelessWindowHint
            backgroundHints: PlasmaCore.Dialog.NoBackground
            hideOnWindowDeactivate: true
            onVisibleChanged: if (visible) { place(); requestActivate() }
            onWidthChanged: place()
            onHeightChanged: place()
            function place() { x = screen.x + (screen.width - width) / 2; y = screen.y + (screen.height - 84 + 28 - height) / 2 }    // between bar and dock
            mainItem: Loader {
                active: popup.visible; focus: true
                width: Math.min(820, popup.screen.width - 60); height: Math.min(600, popup.screen.height - 150)
                sourceComponent: Component { Apps { windowPos: Qt.point(popup.x, popup.y); screen: popup.screen; onDone: popup.visible = false } }
            }
        }
    }
}
