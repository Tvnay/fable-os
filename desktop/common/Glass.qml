import QtQuick

// A slab of liquid glass that refracts `backdrop`, an item that covers the whole screen.
Item {
    id: glass
    property Item backdrop
    property point origin              // top left of this item, in backdrop coordinates
    property real radius: 24
    property real rim: Math.min(64, Math.min(width, height) / 2)       // the curve reaches the middle: all of it bends
    property bool compositor: false     // KWin's Fable Lens draws this pane, so leave the space empty
    property real frost: 0              // blur level for panes full of text, which also dims bright backdrops
    readonly property real pad: 48

    Rectangle {
        anchors.fill: parent; radius: glass.radius; visible: !glass.backdrop && !glass.compositor
        color: "#8c26282d"; border.color: "#50ffffff"
    }
    ShaderEffectSource {
        id: capture
        visible: false; mipmap: glass.frost > 0
        sourceItem: glass.compositor ? null : glass.backdrop
        sourceRect: Qt.rect(glass.origin.x - glass.pad, glass.origin.y - glass.pad, glass.width + 2 * glass.pad, glass.height + 2 * glass.pad)
    }
    ShaderEffect {
        anchors.fill: parent; visible: !!glass.backdrop && !glass.compositor
        property variant source: capture
        property real radius: glass.radius
        property real rim: glass.rim
        property real pad: glass.pad
        property real shade: glass.frost > 0 ? 0.8 : 0
        property real frost: glass.frost
        property size size: Qt.size(width, height)
        fragmentShader: Qt.resolvedUrl("lens.frag.qsb")
    }
}
