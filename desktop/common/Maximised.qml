import QtQuick
import org.kde.taskmanager as TaskManager

// `any` is true while a maximised window is showing on this screen.
Item {
    id: watch
    property alias screenGeometry: tasks.screenGeometry
    property bool any: false
    TaskManager.VirtualDesktopInfo { id: desktops }
    TaskManager.TasksModel {
        id: tasks
        groupMode: TaskManager.TasksModel.GroupDisabled
        filterByScreen: true
        filterByVirtualDesktop: true; virtualDesktop: desktops.currentDesktop
        filterMinimized: false
        onDataChanged: soon.restart()
        onCountChanged: soon.restart()
    }
    Timer {
        id: soon
        interval: 60; running: true
        onTriggered: {
            const M = TaskManager.AbstractTasksModel
            let found = false
            for (let i = 0; i < tasks.count && !found; ++i) {
                const t = tasks.index(i, 0)
                found = !!tasks.data(t, M.IsWindow) && !!tasks.data(t, M.IsMaximized) && !tasks.data(t, M.IsMinimized)
            }
            watch.any = found
        }
    }
}
