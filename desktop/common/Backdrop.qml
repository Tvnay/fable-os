pragma Singleton
import QtQuick

// Shares the live wallpaper with windows that cannot sample it directly (dock, control centre).
Item {
    id: root
    property var grabs: ({})      // screen number -> grab result; must stay referenced or its url dies
    property var sources: ({})
    property date now: new Date()

    function register(screen, item) {
        if (!item || sources[screen] === item) return
        sources[screen] = item
        if (item.configuration && item.configuration.valueChanged) item.configuration.valueChanged.connect(refresh)
        refresh()
    }
    function urlFor(screen) { return grabs[screen] ? grabs[screen].url : "" }
    function refresh() { settle.runs = 0; settle.restart() }
    function grab() {
        for (const s in sources) {
            const item = sources[s]
            if (!item || !item.width) continue
            item.grabToImage(result => { const g = Object.assign({}, grabs); g[s] = result; grabs = g })
        }
    }
    // Wallpapers load late and cross-fade, so look again after the change has settled.
    Timer { id: settle; property int runs: 0; interval: 1500; repeat: true; onTriggered: { root.grab(); if (++runs >= 3) stop() } }
    // shortcut: slideshows refresh the dock's glass every 5 min, hook the slideshow signal if that lags visibly
    Timer { interval: 300000; running: true; repeat: true; onTriggered: root.grab() }
    Timer {
        interval: 1000; running: true; repeat: true
        onTriggered: { root.now = new Date(); interval = 60050 - root.now.getTime() % 60000 }
    }
}
