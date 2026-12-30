import QtQuick
import QtQuick.Layouts
import org.kde.plasma.plasmoid
import org.kde.plasma.core as PlasmaCore
import org.kde.plasma.extras as PlasmaExtras
import org.kde.taskmanager as TaskManager
import "../../../../fableos" as Fable

PlasmoidItem {
    id: root
    preferredRepresentation: fullRepresentation
    Plasmoid.constraintHints: Plasmoid.CanFillArea
    Component.onCompleted: Plasmoid.containment.backgroundHints = PlasmaCore.Types.NoBackground

    Fable.Shell { id: shell }
    TaskManager.TasksModel { id: tasks; groupMode: TaskManager.TasksModel.GroupDisabled }
    readonly property string appName: tasks.activeTask.valid ? tasks.data(tasks.activeTask, TaskManager.AbstractTasksModel.AppName) || "Desktop" : "Desktop"

    Fable.Maximised { id: maximised; screenGeometry: Plasmoid.containment.screenGeometry }
    Fable.LensLink { id: lens; window: ({ width: 2, height: 2 }); panes: [[0, 0, 1, 1, 1, 1]] }     // only asks whether the lens is there

    Rectangle {     // the bar's own tint, behind every widget in it; the lens paints the open app's colour under it
        parent: root.Window.window ? root.Window.window.contentItem : root
        z: -1
        width: parent.width; height: parent.height
        // without the lens a maximised app gets a plain dark bar
        color: maximised.any && !lens.active ? "#ff1f1f1f" : "#571d1e23"
        Behavior on color { ColorAnimation { duration: 160 } }
    }

    fullRepresentation: RowLayout {
        id: row
        PlasmaExtras.Menu {
            id: menu
            visualParent: logo
            placement: PlasmaExtras.Menu.BottomPosedLeftAlignedPopup
            PlasmaExtras.MenuItem { text: "About This Computer"; icon: "computer"; onClicked: shell.run("kinfocenter") }
            PlasmaExtras.MenuItem { separator: true }
            PlasmaExtras.MenuItem { text: "System Settings…"; icon: "systemsettings"; onClicked: shell.run("systemsettings") }
            PlasmaExtras.MenuItem { text: "Wallpaper…"; icon: "preferences-desktop-wallpaper"; onClicked: shell.run("systemsettings kcm_wallpaper") }
            PlasmaExtras.MenuItem { text: "Task Manager"; icon: "utilities-system-monitor"; onClicked: shell.run("plasma-systemmonitor") }
            PlasmaExtras.MenuItem { separator: true }
            PlasmaExtras.MenuItem { text: "Lock Screen"; icon: "system-lock-screen"; onClicked: shell.run("loginctl lock-session") }
            PlasmaExtras.MenuItem { text: "Sleep"; icon: "system-suspend"; onClicked: shell.run("dbus-send --session --type=method_call --dest=org.freedesktop.PowerManagement /org/freedesktop/PowerManagement org.freedesktop.PowerManagement.Suspend") }
            PlasmaExtras.MenuItem { text: "Restart…"; icon: "system-reboot"; onClicked: shell.run("dbus-send --session --type=method_call --dest=org.kde.LogoutPrompt /LogoutPrompt org.kde.LogoutPrompt.promptReboot") }
            PlasmaExtras.MenuItem { text: "Shut Down…"; icon: "system-shutdown"; onClicked: shell.run("dbus-send --session --type=method_call --dest=org.kde.LogoutPrompt /LogoutPrompt org.kde.LogoutPrompt.promptShutDown") }
            PlasmaExtras.MenuItem { text: "Log Out…"; icon: "system-log-out"; onClicked: shell.run("dbus-send --session --type=method_call --dest=org.kde.LogoutPrompt /LogoutPrompt org.kde.LogoutPrompt.promptLogout") }
        }
        spacing: 12
        Layout.minimumWidth: implicitWidth; Layout.maximumWidth: implicitWidth
        Item {
            id: logo
            Layout.leftMargin: 8
            Layout.preferredWidth: 26; Layout.fillHeight: true
            Rectangle { anchors { fill: parent; margins: 1 } radius: 6; color: "#40ffffff"; visible: hover.hovered || menu.status === PlasmaExtras.Menu.Open }
            Image { anchors.centerIn: parent; height: Math.min(20, parent.height - 6); width: height; sourceSize: Qt.size(64, 64); source: "../../../../fableos/images/trident.svg"; mipmap: true }
            HoverHandler { id: hover }
            TapHandler { onTapped: menu.open(0, logo.height) }
            Accessible.role: Accessible.ButtonMenu; Accessible.name: "Fable menu"
        }
        Text { text: root.appName; color: "white"; font.pixelSize: 13; font.weight: Font.Bold; style: Text.Raised; styleColor: "#60000000"; elide: Text.ElideRight; Layout.maximumWidth: 180; Layout.rightMargin: 6 }
    }
}
