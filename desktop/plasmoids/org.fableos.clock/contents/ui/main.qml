import QtQuick
import org.kde.plasma.plasmoid
import org.kde.plasma.core as PlasmaCore
import "../../../../fableos" as Fable

PlasmoidItem {
    id: root
    Plasmoid.backgroundHints: PlasmaCore.Types.NoBackground
    preferredRepresentation: fullRepresentation
    readonly property date now: Fable.Backdrop.now
    Accessible.name: Qt.formatTime(now, Qt.locale().timeFormat(Locale.ShortFormat))

    fullRepresentation: Item {
        implicitWidth: 132; implicitHeight: 132
        Fable.DesktopGlass { anchors.fill: parent }
        Rectangle {
            id: face
            anchors.centerIn: parent
            width: Math.min(parent.width, parent.height) - 22; height: width; radius: width / 2
            color: "#f2f2f4"; antialiasing: true
            Repeater {
                model: 60
                Rectangle {
                    x: face.width / 2 - width / 2; y: 2
                    width: index % 5 ? 0.8 : 1.6; height: face.width * (index % 5 ? 0.025 : 0.04)
                    color: index % 5 ? "#9a9aa0" : "#3a3a3e"; antialiasing: true
                    transform: Rotation { origin.x: width / 2; origin.y: face.height / 2 - 2; angle: index * 6 }
                }
            }
            Repeater {
                model: 12
                Text {
                    readonly property real a: (index + 1) * Math.PI / 6
                    x: face.width / 2 + Math.sin(a) * face.width * 0.375 - width / 2
                    y: face.height / 2 - Math.cos(a) * face.width * 0.375 - height / 2
                    text: index + 1; color: "#1c1c1e"; font.pixelSize: face.width * 0.115; font.weight: Font.DemiBold
                }
            }
            component Hand: Rectangle {
                property real turn
                property real reach
                x: face.width / 2 - width / 2; y: face.height / 2 - reach
                height: reach + width / 2; radius: width / 2; color: "#111113"; antialiasing: true
                transform: Rotation { origin.x: width / 2; origin.y: reach; angle: turn }
            }
            Hand { width: face.width * 0.045; reach: face.width * 0.25; turn: (root.now.getHours() % 12) * 30 + root.now.getMinutes() / 2 }
            Hand { width: face.width * 0.032; reach: face.width * 0.39; turn: root.now.getMinutes() * 6 }
            Rectangle { anchors.centerIn: parent; width: face.width * 0.06; height: width; radius: width / 2; color: "#ff9f0a" }
        }
    }
}
