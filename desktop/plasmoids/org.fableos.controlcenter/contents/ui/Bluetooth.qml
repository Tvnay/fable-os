import QtQuick
import org.kde.bluezqt as BluezQt

Tile {
    readonly property var manager: BluezQt.Manager
    readonly property bool present: manager.adapters.length > 0
    title: "Bluetooth"; icon: "network-bluetooth-symbolic"
    on: manager.bluetoothOperational
    detail: on ? (manager.connectedDevices.length ? manager.connectedDevices[0].name : "On") : present || manager.bluetoothBlocked ? "Off" : "Not available"
    onClicked: {
        const enable = !on
        manager.bluetoothBlocked = !enable
        manager.adapters.forEach(a => a.powered = enable)
    }
}
