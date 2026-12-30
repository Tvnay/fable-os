import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import org.kde.kcmutils as KCM

KCM.SimpleKCM {
    id: page
    property string cfg_place
    property double cfg_latitude
    property double cfg_longitude
    property alias cfg_fahrenheit: fahrenheit.checked
    property string message
    property var results: []

    function search() {
        message = "Searching…"; results = []
        const x = new XMLHttpRequest()
        x.onreadystatechange = () => {
            if (x.readyState !== XMLHttpRequest.DONE) return
            if (x.status !== 200) { message = "Could not reach the weather service."; return }
            results = JSON.parse(x.responseText).results || []
            message = results.length ? "" : "No place found."
        }
        x.open("GET", "https://geocoding-api.open-meteo.com/v1/search?count=6&name=" + encodeURIComponent(query.text.trim()))
        x.send()
    }
    Kirigami.FormLayout {
        QQC2.Label { Kirigami.FormData.label: "Current:"; text: page.cfg_place || "Not set" }
        Row {
            Kirigami.FormData.label: "City:"
            QQC2.TextField { id: query; onAccepted: page.search() }
            QQC2.Button { text: "Search"; enabled: query.text.trim() !== ""; onClicked: page.search() }
        }
        QQC2.Label { text: page.message; visible: text !== "" }
        Repeater {
            model: page.results
            QQC2.Button {
                text: [modelData.name, modelData.admin1, modelData.country].filter(Boolean).join(", ")
                onClicked: { page.cfg_place = modelData.name; page.cfg_latitude = modelData.latitude; page.cfg_longitude = modelData.longitude; page.results = [] }
            }
        }
        QQC2.CheckBox { id: fahrenheit; text: "Use Fahrenheit" }
        QQC2.Label { text: "The city's coordinates are sent to open-meteo.com."; opacity: 0.7 }
    }
}
