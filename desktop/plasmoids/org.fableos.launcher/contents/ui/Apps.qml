import QtQuick
import org.kde.kirigami as Kirigami
import org.kde.kitemmodels as KItemModels
import org.kde.plasma.plasmoid
import org.kde.coreaddons as KCoreAddons
import org.kde.plasma.private.kicker as Kicker
import org.kde.plasma.private.sessions as Sessions
import "../../../../fableos" as Fable

FocusScope {
    id: apps
    property point windowPos
    property rect screen
    signal done()
    focus: true
    property bool all: false                    // the full grid instead of the start page
    readonly property bool start: !all && field.text === ""

    Fable.ScreenCopy { id: copy }
    Fable.Glass {
        id: slab
        anchors.fill: parent; radius: 34; rim: 34; frost: 3.2
        compositor: link.active
        backdrop: copy.status === Image.Ready ? copy : null
        origin: Qt.point(apps.windowPos.x - apps.screen.x, apps.windowPos.y - apps.screen.y)
    }
    Fable.LensLink {
        id: link
        window: apps.Window.window
        readonly property point at: (apps.width, apps.height, apps.mapToItem(null, 0, 0))
        panes: [[at.x, at.y, apps.width, apps.height, slab.radius, slab.rim, slab.frost]]
    }

    Kicker.RootModel {
        id: menu
        autoPopulate: false; flat: true; sorted: true
        appletInterface: Plasmoid
        showAllApps: true; showAllAppsCategorized: false; showTopLevelItems: false
        showRecentApps: false; showRecentDocs: false; showPowerSession: false; showFavoritesPlaceholder: false
        Component.onCompleted: refresh()
        onRefreshed: { found.sourceModel = modelForRow(0); apps.pinDefaults() }
    }
    readonly property var pins: menu.favoritesModel
    Component.onCompleted: { pins.initForClient("org.fableos.launcher.instance-" + Plasmoid.id); pinDefaults() }
    // First run only: pin the everyday apps that are installed.
    function pinDefaults() {
        const list = found.sourceModel
        if (Plasmoid.configuration.pinned || !list || !list.count) return
        const have = new Set(), idRole = found.KItemModels.KRoleNames.role("favoriteId")
        for (let i = 0; i < found.count; ++i) have.add(String(found.data(found.index(i, 0), idRole)))
        const wanted = ["brave-browser", "firefox", "com.anthropic.Claude", "org.kde.dolphin", "fable-store", "systemsettings", "kdesystemsettings", "org.kde.konsole", "org.kde.kate", "discord", "org.kde.gwenview", "org.kde.haruna", "vlc", "org.kde.kcalc", "org.kde.spectacle"]
        // KDE pins a "preferred browser" placeholder; the browser itself can be unpinned and has its own icon.
        if (have.has("applications:brave-browser.desktop") || have.has("applications:firefox.desktop")) pins.removeFavorite("preferred://browser")
        wanted.map(n => "applications:" + n + ".desktop").filter(id => have.has(id)).slice(0, 14).forEach(id => pins.addFavorite(id))
        Plasmoid.configuration.pinned = true
    }
    Kicker.RecentUsageModel { id: recent; shownItems: Kicker.RecentUsageModel.AppsAndDocs }
    KCoreAddons.KUser { id: user }
    Sessions.SessionManagement { id: session }
    KItemModels.KSortFilterProxyModel { id: found; filterRoleName: "display"; filterString: field.text; filterCaseSensitivity: Qt.CaseInsensitive }
    readonly property var shown: start ? pinned : grid
    function enter() {
        if (!start) return launch(Math.max(0, grid.currentIndex))
        if (pinned.currentIndex >= 0) { pins.trigger(pinned.currentIndex, "", null); done() }
    }
    function launch(row) {
        if (row < 0 || row >= grid.count) return
        const at = found.mapToSource(found.index(row, 0)).row
        found.sourceModel.trigger(at, "", null)
        apps.done()
    }

    Rectangle {
        id: search
        anchors { top: parent.top; topMargin: 22; horizontalCenter: parent.horizontalCenter }
        width: 320; height: 36; radius: 18; color: "#30ffffff"; border.color: "#70ffffff"
        Kirigami.Icon { x: 12; anchors.verticalCenter: parent.verticalCenter; width: 16; height: 16; source: "search"; isMask: true; color: "white" }
        TextInput {
            id: field
            anchors { fill: parent; leftMargin: 36; rightMargin: 14 }
            verticalAlignment: TextInput.AlignVCenter
            focus: true; clip: true; color: "white"; font.pixelSize: 15; selectionColor: "#0a84ff"
            Accessible.name: "Search apps"
            onTextChanged: grid.currentIndex = text ? 0 : -1
            Text { anchors.verticalCenter: parent.verticalCenter; visible: !field.text; text: "Search apps"; color: "white"; opacity: 0.8; font: field.font }
            Keys.onEscapePressed: if (text) text = ""; else if (apps.all) apps.all = false; else apps.done()
            Keys.onReturnPressed: apps.enter()
            Keys.onEnterPressed: apps.enter()
            Keys.onDownPressed: if (apps.start) pinned.currentIndex < 0 ? pinned.currentIndex = 0 : pinned.moveCurrentIndexDown(); else grid.currentIndex < 0 ? grid.currentIndex = 0 : grid.moveCurrentIndexDown()
            Keys.onUpPressed: apps.shown.moveCurrentIndexUp()
            Keys.onTabPressed: apps.shown.currentIndex < 0 ? apps.shown.currentIndex = 0 : apps.shown.moveCurrentIndexRight()
            Keys.onPressed: event => {
                const grid = apps.shown
                if (grid.currentIndex < 0 || (event.key !== Qt.Key_Left && event.key !== Qt.Key_Right)) return
                event.key === Qt.Key_Left ? grid.moveCurrentIndexLeft() : grid.moveCurrentIndexRight()
                event.accepted = true
            }
        }
    }
    GridView {
        id: grid
        visible: !apps.start
        anchors { top: heading.bottom; topMargin: 6; bottom: footer.top; horizontalCenter: parent.horizontalCenter }
        width: Math.floor((parent.width - 48) / cellWidth) * cellWidth
        cellWidth: 110; cellHeight: 108; clip: true; currentIndex: -1
        model: found
        delegate: Tile { width: grid.cellWidth; height: grid.cellHeight; current: grid.currentIndex === index; pins: apps.pins; onLaunched: apps.launch(index) }
    }
    Text { anchors.centerIn: grid; visible: grid.count === 0 && field.text; text: "No apps match “" + field.text + "”"; textFormat: Text.PlainText; color: "white"; font.pixelSize: 15 }

    component Heading: Text { color: "white"; font.pixelSize: 14; font.weight: Font.Bold }
    component Pill: Rectangle {
        id: pill
        property string text
        signal clicked()
        width: words.implicitWidth + 26; height: 26; radius: 13; color: tap.pressed ? "#60ffffff" : at.hovered ? "#48ffffff" : "#2cffffff"
        Text { id: words; anchors.centerIn: parent; text: pill.text; color: "white"; font.pixelSize: 12; font.weight: Font.DemiBold }
        HoverHandler { id: at } TapHandler { id: tap; onTapped: pill.clicked() }
        Accessible.role: Accessible.Button; Accessible.name: text
    }
    component Round: Rectangle {
        id: round
        property string icon
        property string name
        signal clicked()
        width: 34; height: 34; radius: 17; color: tap.pressed ? "#60ffffff" : at.hovered ? "#48ffffff" : "transparent"
        Kirigami.Icon { anchors.centerIn: parent; width: 18; height: 18; source: round.icon; isMask: true; color: "white" }
        Text { visible: at.hovered; anchors { bottom: parent.top; bottomMargin: 2; horizontalCenter: parent.horizontalCenter } text: round.name; color: "white"; font.pixelSize: 11; font.weight: Font.DemiBold }
        HoverHandler { id: at } TapHandler { id: tap; onTapped: round.clicked() }
        Accessible.role: Accessible.Button; Accessible.name: name
    }

    Item {
        id: heading
        anchors { top: search.bottom; topMargin: 12; horizontalCenter: parent.horizontalCenter }
        width: grid.width - 24; height: 26
        Heading { anchors.verticalCenter: parent.verticalCenter; text: field.text ? "Results" : apps.all ? "All apps" : "Pinned" }
        Pill { anchors.right: parent.right; visible: !field.text; text: apps.all ? "‹  Back" : "All apps  ›"; onClicked: { apps.all = !apps.all; field.forceActiveFocus() } }
    }
    GridView {
        id: pinned
        visible: apps.start
        anchors { top: heading.bottom; topMargin: 6; horizontalCenter: parent.horizontalCenter }
        width: grid.width; height: cellHeight * 2
        cellWidth: 110; cellHeight: 108; clip: true; currentIndex: -1
        model: apps.pins
        delegate: Tile { width: pinned.cellWidth; height: pinned.cellHeight; current: pinned.currentIndex === index; pins: apps.pins; onLaunched: { apps.pins.trigger(index, "", null); apps.done() } }
        Text { anchors.centerIn: parent; visible: pinned.count === 0; text: "Right-click an app in All apps to pin it here"; color: "white"; font.pixelSize: 13 }
    }
    Heading { id: recentTitle; visible: apps.start; anchors { top: pinned.bottom; topMargin: 10; left: heading.left } text: "Recent" }
    GridView {
        id: recents
        visible: apps.start
        anchors { top: recentTitle.bottom; topMargin: 6; bottom: footer.top; bottomMargin: 4; horizontalCenter: parent.horizontalCenter }
        width: grid.width; cellWidth: Math.floor(width / 3); cellHeight: 46
        interactive: false; clip: true
        model: recent
        delegate: Item {
            id: item
            required property int index
            required property var model
            width: recents.cellWidth; height: recents.cellHeight
            Accessible.role: Accessible.Button; Accessible.name: model.display
            Rectangle { anchors { fill: parent; margins: 3 } radius: 12; color: "white"; opacity: hit.pressed ? 0.34 : near.hovered ? 0.18 : 0 }
            Kirigami.Icon { id: art; x: 14; anchors.verticalCenter: parent.verticalCenter; width: 28; height: 28; source: item.model.decoration }
            Text { anchors { left: art.right; leftMargin: 10; right: parent.right; rightMargin: 10; verticalCenter: parent.verticalCenter } text: item.model.display; textFormat: Text.PlainText; color: "white"; font.pixelSize: 12; elide: Text.ElideMiddle }
            HoverHandler { id: near } TapHandler { id: hit; onTapped: { recent.trigger(item.index, "", null); apps.done() } }
        }
        Text { x: 14; y: 8; visible: recents.count === 0; text: "Apps and files you open show up here"; color: "white"; font.pixelSize: 12 }
    }
    Item {
        id: footer
        anchors { left: heading.left; right: heading.right; bottom: parent.bottom; bottomMargin: 12 }
        height: 44
        Rectangle { width: parent.width; height: 1; color: "#30ffffff" }
        Kirigami.Icon { id: face; anchors { bottom: parent.bottom } width: 32; height: 32; source: user.faceIconUrl.toString() || "user-identity" }
        Text { anchors { left: face.right; leftMargin: 10; verticalCenter: face.verticalCenter } text: user.fullName || user.loginName; textFormat: Text.PlainText; color: "white"; font.pixelSize: 13; font.weight: Font.DemiBold }
        Row {
            anchors { right: parent.right; bottom: parent.bottom } spacing: 4
            Round { icon: "system-lock-screen-symbolic"; name: "Lock"; onClicked: { apps.done(); session.lock() } }
            Round { icon: "system-suspend-symbolic"; name: "Sleep"; onClicked: { apps.done(); session.suspend() } }
            Round { icon: "system-reboot-symbolic"; name: "Restart"; onClicked: { apps.done(); session.requestReboot() } }
            Round { icon: "system-shutdown-symbolic"; name: "Shut down"; onClicked: { apps.done(); session.requestShutdown() } }
        }
    }
}
