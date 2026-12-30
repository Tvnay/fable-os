import QtQuick
import org.kde.plasma.private.volume as Vol

Slide {
    readonly property var sink: Vol.PreferredDevice.sink
    readonly property int full: 65536       // PulseAudio's 100%
    name: "Sound"
    value: sink && !sink.muted ? sink.volume / full : 0
    low: "audio-volume-muted-symbolic"; high: "audio-volume-high-symbolic"
    onMoved: v => { if (sink) { sink.muted = false; sink.volume = Math.round(v * full) } }
    onLowClicked: if (sink) sink.muted = !sink.muted
}
