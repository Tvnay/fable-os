import QtQuick
import org.kde.plasma.plasma5support as P5Support

// Runs fixed commands. Never pass it text from outside.
P5Support.DataSource {
    engine: "executable"
    property var waiting: ({})
    onNewData: (source, data) => {
        disconnectSource(source)
        const then = waiting[source]
        delete waiting[source]
        if (then) then(data["exit code"] === 0)
    }
    function run(cmd, then) { if (then) waiting[cmd] = then; connectSource(cmd) }
}
