import QtQuick
import org.kde.plasma.extras as PlasmaExtras
import "../../../../fableos" as Fable

// One app in the pinned or full grid.
Item {
    id: cell
    required property int index
    required property var model
    property bool current: false
    property var pins                       // the favourites model
    readonly property string appId: String(model.favoriteId || "")
    signal launched()
    Accessible.role: Accessible.Button; Accessible.name: model.display
    Rectangle { anchors { fill: parent; margins: 4 } radius: 18; color: "white"; opacity: press.pressed ? 0.34 : cell.current ? 0.26 : over.hovered ? 0.16 : 0 }
    Fable.AppIcon {
        anchors { horizontalCenter: parent.horizontalCenter; top: parent.top; topMargin: 11 }
        width: 58; height: 58
        source: cell.model.decoration
        app: cell.appId.replace(/^applications:/, "")
    }
    Text {
        anchors { left: parent.left; right: parent.right; bottom: parent.bottom; margins: 10 }
        text: cell.model.display; textFormat: Text.PlainText; color: "white"; font.pixelSize: 12; font.weight: Font.Medium
        horizontalAlignment: Text.AlignHCenter; elide: Text.ElideRight
    }
    HoverHandler { id: over }
    TapHandler { id: press; onTapped: cell.launched() }
    TapHandler { acceptedButtons: Qt.RightButton; onTapped: point => menu.open(point.position.x, point.position.y) }
    PlasmaExtras.Menu {
        id: menu
        visualParent: cell
        readonly property bool pinned: !!cell.pins && cell.pins.count >= 0 && status !== undefined && cell.pins.isFavorite(cell.appId)
        PlasmaExtras.MenuItem { text: "Open"; onClicked: cell.launched() }
        PlasmaExtras.MenuItem { text: menu.pinned ? "Unpin" : "Pin to Start"; enabled: cell.appId !== ""; onClicked: menu.pinned ? cell.pins.removeFavorite(cell.appId) : cell.pins.addFavorite(cell.appId) }
    }
}
