import QtQuick
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.plasma.plasmoid
import org.kde.plasma.core as PlasmaCore
import org.kde.plasma.extras as PlasmaExtras
import org.kde.taskmanager as TaskManager
import "../../../../fableos" as Fable

PlasmoidItem {
    id: root
    preferredRepresentation: fullRepresentation
    // Always above windows, but out of the way of a maximised one: push the bottom edge to bring it back.
    Fable.Maximised { id: maximised; screenGeometry: Plasmoid.containment.screenGeometry }
    Binding {
        target: root.Window.window; property: "visibilityMode"
        when: !!root.Window.window && root.Window.window.visibilityMode !== undefined
        value: maximised.any ? 1 : 3        // PanelView.AutoHide : PanelView.WindowsGoBelow
        restoreMode: Binding.RestoreNone
    }
    Component.onCompleted: Plasmoid.containment.backgroundHints = PlasmaCore.Types.NoBackground

    Fable.Shell { id: shell }
    TaskManager.VirtualDesktopInfo { id: desktops }
    TaskManager.TasksModel {
        id: tasks
        virtualDesktop: desktops.currentDesktop
        groupMode: TaskManager.TasksModel.GroupApplications
        groupInline: false
        sortMode: TaskManager.TasksModel.SortManual
        separateLaunchers: false
        launchInPlace: true
        hideActivatedLaunchers: true
        Component.onCompleted: launcherList = Plasmoid.configuration.launchers
        onLauncherListChanged: Plasmoid.configuration.launchers = launcherList
    }
    Connections {
        target: Plasmoid.configuration
        function onLaunchersChanged() {
            if (String(tasks.launcherList) !== String(Plasmoid.configuration.launchers)) tasks.launcherList = Plasmoid.configuration.launchers
        }
    }

    fullRepresentation: Item {
        id: dock
        readonly property real cell: Math.min(42, height - 26)     // resting icon size
        readonly property real gap: 11
        readonly property real grow: 0.3                           // extra size under the pointer
        property real pointer: -1                                  // x along the icons, -1 when away
        Layout.preferredWidth: icons.width + 24 + 8      // fixed while hovering, so the lens can follow it
        Layout.minimumWidth: Layout.preferredWidth; Layout.maximumWidth: Layout.preferredWidth

        Fable.ScreenCopy { id: copy }
        Fable.Glass {
            id: slab
            anchors { bottom: parent.bottom; bottomMargin: 5; horizontalCenter: parent.horizontalCenter }
            width: icons.width + 20; height: dock.cell + 17; radius: 21
            rim: height / 2
            compositor: link.active
            backdrop: copy.status === Image.Ready ? copy : null
            // The dock is centred on the bottom edge of the screen.
            origin: Qt.point((copy.width - width) / 2, copy.height - height - 5)
        }
        Fable.LensLink {
            id: link
            window: dock.Window.window
            readonly property point at: (dock.width, dock.height, slab.x, slab.y, dock.Kirigami.ScenePosition.x, dock.Kirigami.ScenePosition.y, dock.mapToItem(null, slab.x, slab.y))
            panes: [[at.x, at.y, slab.width, slab.height, slab.radius, slab.rim]]
        }
        HoverHandler { onPointChanged: dock.pointer = icons.mapFromItem(dock, point.position.x, 0).x; onHoveredChanged: if (!hovered) dock.pointer = -1 }

        component Tile: Item {
            id: tile
            property alias icon: img.source
            property string label
            property string app: "fable"
            property bool open: false
            property bool attention: false
            signal clicked()
            signal menuRequested()
            signal middleClicked()
            readonly property real near: dock.pointer < 0 ? 0 : Math.max(0, 1 - Math.abs(dock.pointer - x - width / 2) / (dock.cell * 1.9))
            property real scale_: 1 + dock.grow * near * near
            Behavior on scale_ { NumberAnimation { duration: Kirigami.Units.shortDuration; easing.type: Easing.OutQuad } }
            width: dock.cell; height: slab.height
            Accessible.role: Accessible.Button; Accessible.name: label
            Fable.AppIcon {
                id: img
                app: tile.app
                width: dock.cell * tile.scale_; height: width
                anchors { bottom: parent.bottom; bottomMargin: 10; horizontalCenter: parent.horizontalCenter }
                opacity: press.pressed ? 0.7 : 1
            }
            Rectangle {
                anchors { bottom: parent.bottom; bottomMargin: 4; horizontalCenter: parent.horizontalCenter }
                width: 4; height: 4; radius: 2; visible: tile.open; color: tile.attention ? "#ff9f0a" : "white"; border.width: 0.5; border.color: "#90000000"
            }
            PlasmaCore.ToolTipArea { id: tip; anchors.fill: parent; mainText: tile.label; location: PlasmaCore.Types.BottomEdge }
            TapHandler { id: press; onTapped: { tip.hideImmediately(); tile.clicked() } }
            TapHandler { acceptedButtons: Qt.RightButton; onTapped: tile.menuRequested() }
            TapHandler { acceptedButtons: Qt.MiddleButton; onTapped: tile.middleClicked() }
        }

        Row {
            id: icons
            anchors { bottom: slab.bottom; horizontalCenter: parent.horizontalCenter }
            spacing: dock.gap
            Tile {
                label: "Applications"; icon: "fable-apps"
                onClicked: shell.run("dbus-send --session --type=method_call --dest=org.kde.plasmashell /PlasmaShell org.kde.PlasmaShell.activateLauncherMenu")
            }
            Repeater {
                model: tasks
                Tile {
                    id: task
                    required property int index
                    required property var model
                    readonly property var idx: tasks.makeModelIndex(index)
                    label: model.AppName || model.display || ""
                    icon: model.decoration
                    app: model.AppId || ""
                    open: !model.IsLauncher && !model.IsStartup
                    attention: !!model.IsDemandingAttention
                    onClicked: {
                        if (model.IsGroupParent) {      // step through this app's windows
                            const n = tasks.rowCount(idx)
                            let next = 0
                            for (let i = 0; i < n; ++i)
                                if (tasks.data(tasks.makeModelIndex(index, i), TaskManager.AbstractTasksModel.IsActive)) next = (i + 1) % n
                            tasks.requestActivate(tasks.makeModelIndex(index, next))
                        } else if (model.IsActive) tasks.requestToggleMinimized(idx)
                        else tasks.requestActivate(idx)
                    }
                    onMiddleClicked: tasks.requestNewInstance(idx)
                    onMenuRequested: menu.show(task)
                }
            }
            Rectangle { width: 1; height: dock.cell * 0.8; anchors { bottom: parent.bottom; bottomMargin: 13 } color: "#70ffffff" }
            Tile { label: "Trash"; icon: "user-trash"; onClicked: shell.run("xdg-open trash:/") }
        }
        PlasmaExtras.Menu {
            id: menu
            property var task
            readonly property var url: task ? task.model.LauncherUrlWithoutIcon : ""
            property bool pinned: false
            placement: PlasmaExtras.Menu.TopPosedLeftAlignedPopup
            function show(t) { task = t; pinned = tasks.launcherPosition(t.model.LauncherUrlWithoutIcon) !== -1; visualParent = t; openRelative() }
            PlasmaExtras.MenuItem { text: "New Window"; icon: "window-new"; onClicked: tasks.requestNewInstance(menu.task.idx) }
            PlasmaExtras.MenuItem {
                text: menu.pinned ? "Remove from Dock" : "Keep in Dock"; icon: menu.pinned ? "window-unpin" : "window-pin"
                onClicked: menu.pinned ? tasks.requestRemoveLauncher(menu.url) : tasks.requestAddLauncher(menu.url)
            }
            PlasmaExtras.MenuItem { text: "Close"; icon: "window-close"; visible: !!menu.task && menu.task.open; onClicked: tasks.requestClose(menu.task.idx) }
        }
    }
}
