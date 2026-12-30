import QtQuick
import org.kde.kirigami as Kirigami
import "../../../../fableos" as Fable

Item {
    id: tile
    property var centre
    property string icon
    property string name
    property string title
    property string detail
    property bool on: false
    default property alias content: extra.data
    signal clicked()
    Accessible.role: Accessible.Button; Accessible.name: name || title

    Fable.Glass {
        anchors.fill: parent; radius: Math.min(28, height / 2); rim: Math.min(34, height / 2); frost: 1.6
        compositor: !!tile.centre && tile.centre.lens
        backdrop: tile.centre ? tile.centre.backdrop : null
        origin: tile.centre ? Qt.point(tile.centre.offset.x + (tile.parent.x || tile.x), tile.centre.offset.y + (tile.parent.y || tile.y)) : Qt.point(0, 0)
    }
    Rectangle { anchors.fill: parent; radius: Math.min(28, height / 2); color: tap.pressed ? "#50ffffff" : "transparent" }
    TapHandler { id: tap; enabled: tile.icon !== ""; onTapped: tile.clicked() }
    Rectangle {
        id: bubble
        visible: tile.icon !== ""
        width: 34; height: 34; radius: 17
        anchors.verticalCenter: parent.verticalCenter
        x: tile.title ? 11 : (parent.width - width) / 2
        color: !tile.title ? "transparent" : tile.on ? "white" : "#38ffffff"
        Kirigami.Icon { anchors.centerIn: parent; width: 20; height: 20; source: tile.icon; isMask: true; color: tile.on ? "#0a6be0" : "white" }
    }
    Column {
        anchors { left: bubble.right; leftMargin: 8; right: parent.right; rightMargin: 10; verticalCenter: parent.verticalCenter }
        Text { width: parent.width; text: tile.title; color: "white"; font.pixelSize: 12; font.weight: Font.Bold; elide: Text.ElideRight }
        Text { width: parent.width; text: tile.detail; visible: text !== ""; color: "#e6e6ea"; font.pixelSize: 11; elide: Text.ElideRight }
    }
    Item { id: extra; anchors.fill: parent }
}
