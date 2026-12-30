import QtQuick
import org.kde.kirigami as Kirigami
import "icons.js" as Icons

// An app's icon. Apps without Fable art are set on a white tile so the whole set matches.
Item {
    id: root
    property alias source: icon.source
    property string app                 // desktop file name, with or without ".desktop"
    readonly property bool plain: Icons.own.has(app.replace(/\.desktop$/, ""))
    Rectangle {
        anchors { fill: parent; margins: parent.width * 0.047 }
        visible: !root.plain; radius: width * 0.25; antialiasing: true
        gradient: Gradient { GradientStop { position: 0; color: "#ffffff" } GradientStop { position: 1; color: "#dde3ec" } }
        border.width: Math.max(1, width / 60); border.color: "#b0ffffff"
    }
    Kirigami.Icon { id: icon; roundToIconSize: false; anchors.centerIn: parent; width: parent.width * (root.plain ? 1 : 0.7); height: width }
}
