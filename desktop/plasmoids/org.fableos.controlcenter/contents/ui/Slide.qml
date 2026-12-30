import QtQuick
import org.kde.kirigami as Kirigami

Tile {
    id: slide
    property real value: 0          // 0..1
    property string low
    property string high
    signal moved(real value)
    signal lowClicked()
    Text { x: 16; y: 5; text: slide.name; color: "white"; font.pixelSize: 11; font.weight: Font.Bold }
    Kirigami.Icon { x: 14; y: 22; width: 16; height: 16; source: slide.low; isMask: true; color: "white"; TapHandler { onTapped: slide.lowClicked() } }
    Kirigami.Icon { x: parent.width - 30; y: 22; width: 16; height: 16; source: slide.high; isMask: true; color: "white" }
    Item {
        id: track
        x: 38; y: 20; width: parent.width - 76; height: 20
        Rectangle { anchors.verticalCenter: parent.verticalCenter; width: parent.width; height: 4; radius: 2; color: "#60ffffff" }
        Rectangle { anchors.verticalCenter: parent.verticalCenter; width: parent.width * Math.min(1, slide.value); height: 4; radius: 2; color: "white" }
        MouseArea {
            anchors.fill: parent
            function set(mx) { slide.moved(Math.max(0, Math.min(1, mx / width))) }
            onPressed: e => set(e.x)
            onPositionChanged: e => set(e.x)
            onWheel: e => slide.moved(Math.max(0, Math.min(1, slide.value + (e.angleDelta.y > 0 ? 0.05 : -0.05))))
        }
        Accessible.role: Accessible.Slider; Accessible.name: slide.name
    }
}
