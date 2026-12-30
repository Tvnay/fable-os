import QtQuick

// Tells KWin's Fable Lens where the glass is in this window. `active` stays false if the lens is not loaded.
Item {
    id: link
    property var window                 // the window that holds the panes
    property var panes: []              // [x, y, width, height, radius, rim, frost] in window coordinates
    property bool active: false
    readonly property string spec: panes.map(p => p.map(v => Math.round(v * 10) / 10).join(",")).join(";")
    readonly property string size: window ? Math.round(window.width) + " " + Math.round(window.height) : ""
    onSpecChanged: soon.restart()
    onSizeChanged: soon.restart()
    Shell { id: shell }
    Timer {
        id: soon
        interval: 60; running: true
        onTriggered: {
            const [w, h] = link.size.split(" ")
            if (!link.spec || !(w > 1) || !(h > 1)) return
            shell.run("dbus-send --session --print-reply=literal --dest=org.kde.KWin /FableLens org.fableos.Lens.setGlass int32:" + w + " int32:" + h + " string:'" + link.spec + "' | grep -q true", ok => link.active = ok)
        }
    }
    Timer { interval: 8000; running: !link.active; onTriggered: soon.restart() }     // KWin may load the lens after the shell
}
