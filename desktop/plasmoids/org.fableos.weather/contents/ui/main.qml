import QtQuick
import org.kde.kirigami as Kirigami
import org.kde.plasma.plasmoid
import org.kde.plasma.core as PlasmaCore
import "../../../../fableos" as Fable

PlasmoidItem {
    id: root
    Plasmoid.backgroundHints: PlasmaCore.Types.NoBackground
    preferredRepresentation: fullRepresentation
    readonly property var cfg: Plasmoid.configuration
    readonly property string query: cfg.place ? "latitude=" + cfg.latitude + "&longitude=" + cfg.longitude + (cfg.fahrenheit ? "&temperature_unit=fahrenheit" : "") : ""
    property var data_
    property bool failed: false
    onQueryChanged: load()
    Component.onCompleted: load()

    function load() {
        if (!query) return
        const x = new XMLHttpRequest()
        x.onreadystatechange = () => {
            if (x.readyState !== XMLHttpRequest.DONE) return
            failed = x.status !== 200
            if (!failed) data_ = JSON.parse(x.responseText)
            timer.interval = failed ? 120000 : 1800000
            timer.restart()
        }
        x.open("GET", "https://api.open-meteo.com/v1/forecast?current=temperature_2m,weather_code,is_day&daily=temperature_2m_max,temperature_2m_min&forecast_days=1&timezone=auto&" + query)
        x.send()
    }
    // WMO weather codes
    function describe(c, day) {
        const n = day ? "" : "-night"
        if (c === 0) return [day ? "Sunny" : "Clear", "weather-clear" + n]
        if (c <= 2) return ["Partly cloudy", "weather-few-clouds" + n]
        if (c === 3) return ["Cloudy", "weather-overcast"]
        if (c <= 48) return ["Fog", "weather-fog"]
        if (c <= 57) return ["Drizzle", "weather-showers-scattered"]
        if (c <= 67 || (c >= 80 && c <= 82)) return ["Rain", "weather-showers"]
        if (c <= 86) return ["Snow", "weather-snow"]
        return ["Thunderstorm", "weather-storm"]
    }
    Timer { id: timer; repeat: true; interval: 1800000; running: root.query !== ""; onTriggered: root.load() }

    fullRepresentation: Item {
        id: full
        implicitWidth: 132; implicitHeight: 132
        readonly property var d: root.data_
        readonly property var look: d ? root.describe(d.current.weather_code, d.current.is_day) : ["", ""]
        component Label: Text { color: pane.ink; font.pixelSize: full.height * 0.082; font.weight: Font.DemiBold; elide: Text.ElideRight; width: parent.width }
        Fable.DesktopGlass { id: pane; anchors.fill: parent }
        Column {
            anchors { fill: parent; margins: full.height * 0.1 }
            Label { text: root.cfg.place || "Weather" }
            Label { text: full.d ? Math.round(full.d.current.temperature_2m) + "°" : "–"; font.pixelSize: full.height * 0.25; font.weight: Font.Normal; lineHeight: 0.95 }
            Kirigami.Icon { width: full.height * 0.16; height: width; source: full.look[1]; isMask: true; color: pane.ink; visible: !!full.d }
            Label { text: full.d ? full.look[0] : !root.cfg.place ? "Click to set city" : root.failed ? "Offline" : "Loading…" }
            Label { visible: !!full.d; text: full.d ? "H:" + Math.round(full.d.daily.temperature_2m_max[0]) + "°  L:" + Math.round(full.d.daily.temperature_2m_min[0]) + "°" : "" }
        }
        TapHandler { enabled: !root.cfg.place; onTapped: Plasmoid.internalAction("configure").trigger() }
    }
}
