// Runs inside plasmashell, twice. With clear = true it removes old Fable widgets, keeping the weather city on the desktop;
// then it replaces the panels, adds the widgets and keeps pinned apps.
var cityKeys = ["place", "latitude", "longitude", "fahrenheit"];
if (clear) desktops().forEach(function (d) {
    d.widgets().forEach(function (w) {
        if (["org.fableos.clock", "org.fableos.calendar", "org.fableos.weather"].indexOf(w.type) === -1) return;
        w.currentConfigGroup = ["General"]; d.currentConfigGroup = ["FableOS"];
        if (w.type === "org.fableos.weather") cityKeys.forEach(function (k) { d.writeConfig(k, w.readConfig(k, "")); });
        w.remove();
    });
});
else build();

function build() {
var pinned = "", ours = false;
panels().forEach(function (p) {
    p.widgets().forEach(function (w) {
        w.currentConfigGroup = ["General"];
        if (w.type === "org.fableos.dock") ours = true;
        if (["org.kde.plasma.icontasks", "org.kde.plasma.taskmanager", "org.fableos.dock"].indexOf(w.type) !== -1) pinned = String(w.readConfig("launchers", "")) || pinned;
    });
});
// First time: the pins come from the old taskbar, so the store has to be added. Later the user decides.
if (!ours && applicationExists("fable-store.desktop"))
    pinned = (pinned || "preferred://filemanager,preferred://browser,applications:org.kde.konsole.desktop,applications:systemsettings.desktop") + ",applications:fable-store.desktop";
panels().forEach(function (p) { p.remove(); });

var bar = new Panel;
bar.location = "top"; bar.height = 28; bar.floating = false; bar.hiding = "none"; bar.opacity = "translucent";
["org.fableos.menu", "org.kde.plasma.appmenu", "org.kde.plasma.panelspacer", "org.kde.plasma.systemtray", "org.fableos.launcher", "org.fableos.controlcenter", "org.kde.plasma.digitalclock"].forEach(function (id) {
    var w = bar.addWidget(id);
    if (id === "org.kde.plasma.digitalclock") {
        w.currentConfigGroup = ["Appearance"];
        w.writeConfig("dateDisplayFormat", 1); // date beside the time
        w.writeConfig("dateFormat", "custom"); w.writeConfig("customDateFormat", "ddd d MMM");
        w.writeConfig("autoFontAndSize", false); w.writeConfig("fontSize", 10); w.writeConfig("fontWeight", 600);
    }
});

var dock = new Panel;
dock.location = "bottom"; dock.alignment = "center"; dock.floating = false; dock.height = 72; dock.lengthMode = "fit"; dock.hiding = "windowsgobelow";
var tasks = dock.addWidget("org.fableos.dock");
if (pinned) { tasks.currentConfigGroup = ["General"]; tasks.writeConfig("launchers", pinned.split(",")); }

desktops().forEach(function (d) {
    if (d.screen === -1) return;
    d.currentConfigGroup = ["General"];
    d.writeConfig("alignment", 1); // desktop icons start on the right, clear of the widgets
    var s = Math.max(132, Math.round(screenGeometry(d.screen).height * 0.152)), g = Math.round(s * 0.08);
    var spot = { "org.fableos.clock": [g, g, s, s], "org.fableos.calendar": [2 * g + s, g, Math.round(s * 1.1), s], "org.fableos.weather": [g, 2 * g + s, s, s] };
    Object.keys(spot).forEach(function (type) {
        var p = spot[type], w = d.addWidget(type, p[0], p[1], p[2], p[3]);
        if (type !== "org.fableos.weather") return;
        w.currentConfigGroup = ["General"];
        d.currentConfigGroup = ["FableOS"];
        cityKeys.forEach(function (k) { var v = String(d.readConfig(k, "")); if (v !== "") w.writeConfig(k, v); });
    });
});
}
