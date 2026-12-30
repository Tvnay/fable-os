import QtQuick
import org.kde.plasma.private.brightnesscontrolplugin as Bright

Slide {
    id: slide
    Bright.ScreenBrightnessControl { id: control; isSilent: true }
    property var display            // the first screen that can be dimmed
    Instantiator { model: control.displays; delegate: QtObject { required property var model } onObjectAdded: (i, o) => { if (i === 0) slide.display = o } onObjectRemoved: i => { if (i === 0) slide.display = null } }
    name: "Display"
    value: display ? display.model.brightness / display.model.maxBrightness : 0
    opacity: display ? 1 : 0.55
    low: "low-brightness"; high: "high-brightness"
    onMoved: v => { if (display) control.setBrightness(display.model.displayName, Math.max(1, Math.round(v * display.model.maxBrightness))) }
}
