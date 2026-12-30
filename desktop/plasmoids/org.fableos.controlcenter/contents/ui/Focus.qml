import QtQuick
import org.kde.notificationmanager as Notifications

Tile {
    Notifications.Settings { id: settings }
    title: "Focus"; icon: "weather-clear-night-symbolic"
    on: { const t = settings.notificationsInhibitedUntil; return !isNaN(t.getTime()) && t > new Date() }
    detail: on ? "On" : "Off"
    onClicked: {
        if (on) settings.notificationsInhibitedUntil = undefined
        else { const d = new Date(); d.setFullYear(d.getFullYear() + 1); settings.notificationsInhibitedUntil = d }
        settings.save()
    }
}
