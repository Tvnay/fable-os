import QtQuick
import org.kde.plasma.plasmoid
import org.kde.plasma.core as PlasmaCore
import "../../../../fableos" as Fable

PlasmoidItem {
    id: root
    Plasmoid.backgroundHints: PlasmaCore.Types.NoBackground
    preferredRepresentation: fullRepresentation
    readonly property date now: Fable.Backdrop.now
    readonly property int today: now.getDate()
    readonly property int first: Qt.locale().firstDayOfWeek % 7
    readonly property int offset: (new Date(now.getFullYear(), now.getMonth(), 1).getDay() - first + 7) % 7
    readonly property int days: new Date(now.getFullYear(), now.getMonth() + 1, 0).getDate()

    fullRepresentation: Item {
        id: full
        implicitWidth: 146; implicitHeight: 132
        Fable.DesktopGlass { id: pane; anchors.fill: parent }
        Column {
            anchors { fill: parent; margins: full.height * 0.09 }
            Text {
                width: parent.width; height: full.height * 0.13; leftPadding: 3
                text: root.now.toLocaleDateString(Qt.locale(), "MMMM").toUpperCase()
                color: pane.bright ? "#b3190f" : "#ffb4ad"; font.pixelSize: full.height * 0.082; font.weight: Font.Bold
            }
            Grid {
                columns: 7
                Repeater {
                    model: 49
                    Item {
                        readonly property int day: index - 6 - root.offset
                        readonly property bool head: index < 7
                        readonly property int dow: (index + root.first) % 7
                        width: full.height * (full.width / full.height - 0.18) / 7; height: full.height * 0.098
                        Rectangle {
                            anchors.centerIn: parent; visible: !head && day === root.today
                            width: full.height * 0.112; height: width; radius: width / 2; color: "#ff453a"
                        }
                        Text {
                            anchors.centerIn: parent
                            text: head ? Qt.locale().dayName(dow, Locale.NarrowFormat) : day > 0 && day <= root.days ? day : ""
                            color: !head && day === root.today ? "white" : pane.ink
                            opacity: head || (day !== root.today && (dow === 0 || dow === 6)) ? 0.72 : 1
                            font.pixelSize: full.height * 0.078; font.weight: Font.DemiBold
                        }
                    }
                }
            }
        }
    }
}
