import QtQuick
import org.kde.kirigami as Kirigami
import org.kde.plasma.private.mpris as Mpris

Tile {
    id: media
    name: "Media"
    Mpris.Mpris2Model { id: players }
    readonly property var player: players.currentPlayer
    readonly property bool playing: !!player && player.playbackStatus === Mpris.PlaybackStatus.Playing
    Image { x: 14; y: 14; width: 36; height: 36; source: media.player ? media.player.artUrl : ""; sourceSize: Qt.size(72, 72); fillMode: Image.PreserveAspectCrop }
    Text { x: 14; y: 56; width: parent.width - 28; text: media.player ? media.player.track || media.player.identity : "Not playing"; textFormat: Text.PlainText; color: "white"; font.pixelSize: 12; font.weight: Font.Bold; elide: Text.ElideRight }
    Text { x: 14; y: 72; width: parent.width - 28; text: media.player ? media.player.artist : ""; textFormat: Text.PlainText; color: "#e6e6ea"; font.pixelSize: 11; elide: Text.ElideRight }
    Row {
        anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom; bottomMargin: 12 }
        spacing: 18
        component Key: Kirigami.Icon { property string label; signal hit(); width: 22; height: 22; isMask: true; color: "white"; opacity: media.player ? 1 : 0.5; Accessible.role: Accessible.Button; Accessible.name: label; TapHandler { enabled: !!media.player; onTapped: parent.hit() } }
        Key { label: "Previous"; source: "media-skip-backward-symbolic"; onHit: media.player.Previous() }
        // not PlayPause(): some players treat it as pause only
        Key { label: media.playing ? "Pause" : "Play"; source: media.playing ? "media-playback-pause-symbolic" : "media-playback-start-symbolic"; onHit: media.playing ? media.player.Pause() : media.player.Play(); }
        Key { label: "Next"; source: "media-skip-forward-symbolic"; onHit: media.player.Next() }
    }
}
