import QtQuick
import org.kde.plasma.networkmanagement as PlasmaNM

Tile {
    PlasmaNM.EnabledConnections { id: enabled_ }
    PlasmaNM.WirelessStatus { id: wireless }
    PlasmaNM.Handler { id: handler }
    title: "Wi-Fi"; icon: "network-wireless-symbolic"
    on: enabled_.wirelessEnabled
    detail: !on ? "Off" : wireless.wifiSSID || "Not connected"
    onClicked: handler.enableWireless(!on)
}
