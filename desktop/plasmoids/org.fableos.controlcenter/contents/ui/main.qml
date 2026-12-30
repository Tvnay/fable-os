import QtQuick
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.plasma.plasmoid
import org.kde.plasma.core as PlasmaCore
import "../../../../fableos" as Fable

PlasmoidItem {
    id: root
    preferredRepresentation: fullRepresentation
    fullRepresentation: Item {
        id: button
        Layout.minimumWidth: 38; Layout.maximumWidth: 38
        Rectangle { anchors.centerIn: parent; width: 34; height: Math.min(20, parent.height - 4); radius: height / 2; color: popup.visible || hover.hovered ? "#70ffffff" : "#38ffffff"; border.color: "#60ffffff" }
        Kirigami.Icon { anchors.centerIn: parent; width: 14; height: 14; source: "configure-symbolic"; fallback: "configure"; isMask: true; color: "white" }
        HoverHandler { id: hover }
        TapHandler { onTapped: popup.visible = !popup.visible }
        Accessible.role: Accessible.Button; Accessible.name: "Control centre"
        Connections { target: Plasmoid; function onActivated() { popup.visible = !popup.visible } }

        PlasmaCore.Dialog {
            id: popup
            visualParent: button
            location: PlasmaCore.Types.TopEdge
            type: PlasmaCore.Dialog.PopupMenu
            flags: Qt.WindowStaysOnTopHint
            backgroundHints: PlasmaCore.Dialog.NoBackground
            hideOnWindowDeactivate: true
            mainItem: Loader { active: popup.visible; width: 292; height: 312; sourceComponent: Component { Centre { windowPos: Qt.point(popup.x, popup.y) } } }
        }
    }
}
