//! What the shell knows about the computer. Everything slow happens on its own thread and arrives as a `Msg`.
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    process::Command,
    sync::mpsc,
    time::{Duration, Instant},
};
use zbus::{blocking::Connection, zvariant::OwnedValue};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub wifi: bool,
    pub ssid: String,
    pub bluetooth: bool,
    pub device: String,
    pub volume: f32,
    pub muted: bool,
    /// 0..1, `None` without a dimmable screen.
    pub bright: Option<f32>,
    pub mode: Mode,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mode {
    Saver,
    #[default]
    Balanced,
    Ultra,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Saver, Mode::Balanced, Mode::Ultra];
    pub fn name(self) -> &'static str {
        ["Power saver", "Balanced", "Plus Ultra"][self as usize]
    }
    /// What power-profiles-daemon calls it.
    fn profile(self) -> &'static str {
        ["power-saver", "balanced", "performance"][self as usize]
    }
}

const PROFILES: (&str, &str) = ("org.freedesktop.UPower.PowerProfiles", "/org/freedesktop/UPower/PowerProfiles");

fn profiles(c: &Connection) -> Option<zbus::blocking::Proxy<'_>> {
    zbus::blocking::Proxy::new(c, PROFILES.0, PROFILES.1, PROFILES.0).ok()
}

/// Whether power-profiles-daemon really controls this processor. Without a driver it offers no performance mode.
fn managed(p: &zbus::blocking::Proxy) -> bool {
    let list: Vec<HashMap<String, OwnedValue>> = p.get_property("Profiles").unwrap_or_default();
    list.iter().any(|m| m.get("Profile").is_some_and(|v| <&str>::try_from(v) == Ok("performance")))
}

fn mode(system: Option<&Connection>) -> Mode {
    if let Some(p) = system.and_then(profiles).filter(managed) {
        let now: String = p.get_property("ActiveProfile").unwrap_or_default();
        return Mode::ALL.into_iter().find(|m| m.profile() == now).unwrap_or_default();
    }
    let read = |f: &str| fs::read_to_string(format!("/sys/devices/system/cpu/{f}")).unwrap_or_default();
    match (read("cpu0/cpufreq/scaling_governor").trim(), read("cpufreq/boost").trim()) {
        ("performance", _) => Mode::Ultra,
        (_, "0") | ("conservative", _) => Mode::Saver,
        _ => Mode::Balanced,
    }
}

fn set_mode(system: Option<&Connection>, m: Mode) {
    if let Some(p) = system.and_then(profiles).filter(managed) {
        if let Err(e) = p.set_property("ActiveProfile", m.profile()) {
            eprintln!("fable-shell: cannot change the power mode: {e}");
        }
        return;
    }
    out(&format!("pkexec /usr/lib/fable-os/fable-power {}", ["saver", "balanced", "ultra"][m as usize]));
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Media {
    pub player: String,
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub cover: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct Note {
    pub id: u32,
    pub app: String,
    pub icon: String,
    pub title: String,
    pub body: String,
    pub action: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Weather {
    pub place: String,
    pub now: Option<(f32, u32, bool, f32, f32)>,
}

pub enum Msg {
    Status(Status),
    Media(Option<Media>),
    Note(Note),
    NoteGone(u32),
    Weather(Weather),
    /// `fable-shell <words>` run by a keyboard shortcut.
    Command(String),
}

pub enum Do {
    Look,
    Volume(f32),
    Mute(bool),
    Bright(f32),
    Wifi(bool),
    Bluetooth(bool),
    Mode(Mode),
    Player(String, &'static str),
    NoteClosed(u32, bool),
}

fn out(cmd: &str) -> String {
    let o = Command::new("timeout").args(["3", "sh", "-c", cmd]).env("LC_ALL", "C").output();
    o.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned()).unwrap_or_default()
}

fn backlight() -> Option<(String, f32, f32)> {
    let dir = fs::read_dir("/sys/class/backlight").ok()?.flatten().next()?.path();
    let num = |f: &str| fs::read_to_string(dir.join(f)).ok()?.trim().parse::<f32>().ok();
    Some((dir.file_name()?.to_str()?.into(), num("brightness")?, num("max_brightness")?.max(1.)))
}

/// "Volume: 0.54 [MUTED]"
fn volume(s: &str) -> (f32, bool) {
    (s.split_whitespace().nth(1).and_then(|v| v.parse().ok()).unwrap_or(0.), s.contains("MUTED"))
}

fn status(system: Option<&Connection>) -> Status {
    let (volume, muted) = volume(&out("wpctl get-volume @DEFAULT_AUDIO_SINK@"));
    let ssid = out("nmcli -t -f ACTIVE,SSID dev wifi list --rescan no");
    Status {
        wifi: out("nmcli -t -f WIFI g") == "enabled",
        ssid: ssid.lines().find_map(|l| l.strip_prefix("yes:")).unwrap_or("").replace("\\:", ":"),
        bluetooth: out("bluetoothctl show").contains("Powered: yes"),
        device: out("bluetoothctl devices Connected").lines().next().and_then(|l| l.splitn(3, ' ').nth(2)).unwrap_or("").into(),
        volume,
        muted,
        bright: backlight().map(|(_, now, max)| now / max),
        mode: mode(system),
    }
}

/// Percent and whether it is charging; `None` on computers without a battery.
pub fn battery() -> Option<(u8, bool)> {
    let dir = fs::read_dir("/sys/class/power_supply").ok()?.flatten().map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("BAT")))?;
    let read = |f: &str| fs::read_to_string(dir.join(f)).ok();
    Some((read("capacity")?.trim().parse().ok()?, matches!(read("status")?.trim(), "Charging" | "Full" | "Not charging")))
}

fn worker(rx: mpsc::Receiver<Do>, tx: Sender<Msg>, session: Option<Connection>) {
    let system = Connection::system().ok();
    let _ = tx.send(Msg::Status(status(system.as_ref())));
    while let Ok(first) = rx.recv() {
        // A dragged slider sends many values; only the last of each kind matters.
        let mut batch = vec![first];
        batch.extend(rx.try_iter());
        let mut slide = [None, None];
        let mut look = false;
        for d in batch {
            match d {
                Do::Look => look = true,
                Do::Volume(v) => slide[0] = Some(v),
                Do::Bright(v) => slide[1] = Some(v),
                Do::Mute(m) => drop(out(&format!("wpctl set-mute @DEFAULT_AUDIO_SINK@ {}", m as u8))),
                Do::Wifi(on) => {
                    out(&format!("nmcli radio wifi {}", if on { "on" } else { "off" }));
                    look = true;
                }
                Do::Bluetooth(on) => {
                    out(&format!("{}bluetoothctl power {}", if on { "rfkill unblock bluetooth; " } else { "" }, if on { "on" } else { "off" }));
                    look = true;
                }
                Do::Mode(m) => {
                    set_mode(system.as_ref(), m);
                    look = true;
                }
                Do::Player(name, method) => {
                    if let Some(c) = &session {
                        let _ = c.call_method(Some(name.as_str()), "/org/mpris/MediaPlayer2", Some("org.mpris.MediaPlayer2.Player"), method, &());
                    }
                }
                Do::NoteClosed(id, clicked) => {
                    if let Some(c) = &session {
                        let (path, name) = ("/org/freedesktop/Notifications", "org.freedesktop.Notifications");
                        if clicked {
                            let _ = c.emit_signal(None::<&str>, path, name, "ActionInvoked", &(id, "default"));
                        }
                        let _ = c.emit_signal(None::<&str>, path, name, "NotificationClosed", &(id, if clicked { 2u32 } else { 1 }));
                    }
                }
            }
        }
        if let Some(v) = slide[0] {
            out(&format!("wpctl set-mute @DEFAULT_AUDIO_SINK@ 0; wpctl set-volume @DEFAULT_AUDIO_SINK@ {v:.2}"));
        }
        if let (Some(v), Some((name, _, max)), Some(c)) = (slide[1], backlight(), &system) {
            let _ = c.call_method(
                Some("org.freedesktop.login1"),
                "/org/freedesktop/login1/session/auto",
                Some("org.freedesktop.login1.Session"),
                "SetBrightness",
                &("backlight", name, (v * max).max(1.) as u32),
            );
        }
        if look {
            let _ = tx.send(Msg::Status(status(system.as_ref())));
        }
    }
}

struct Notes {
    tx: Sender<Msg>,
    last: u32,
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Notes {
    #[allow(clippy::too_many_arguments)]
    fn notify(&mut self, app_name: String, replaces_id: u32, app_icon: String, summary: String, body: String, actions: Vec<String>, hints: HashMap<String, OwnedValue>, _expire_timeout: i32) -> u32 {
        let id = if replaces_id > 0 {
            replaces_id
        } else {
            self.last = self.last.wrapping_add(1).max(1);
            self.last
        };
        let hint = |k: &str| hints.get(k).and_then(|v| <&str>::try_from(v).ok()).unwrap_or("").to_owned();
        let icon = [hint("image-path"), app_icon, hint("desktop-entry"), app_name.to_lowercase()].into_iter().find(|s| !s.is_empty()).unwrap_or_default();
        let icon = icon.strip_prefix("file://").unwrap_or(&icon).to_owned();
        let action = actions.iter().any(|a| a == "default");
        let _ = self.tx.send(Msg::Note(Note { id, app: app_name, icon, title: summary, body: plain(&body), action }));
        id
    }
    fn close_notification(&self, id: u32) {
        let _ = self.tx.send(Msg::NoteGone(id));
    }
    fn get_capabilities(&self) -> Vec<String> {
        vec!["body".into(), "actions".into()]
    }
    fn get_server_information(&self) -> (String, String, String, String) {
        ("Fable OS".into(), "Fable".into(), env!("CARGO_PKG_VERSION").into(), "1.2".into())
    }
}

/// Some apps send simple markup even when told not to.
fn plain(s: &str) -> String {
    let mut text = String::new();
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            '\n' if !tag => text.push(' '),
            c if !tag => text.push(c),
            _ => {}
        }
    }
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (vec![], 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn media(c: &Connection) -> Option<Media> {
    let names: Vec<String> = c.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "ListNames", &()).ok()?.body().deserialize().ok()?;
    let mut found: Vec<Media> = names
        .into_iter()
        .filter(|n| n.starts_with("org.mpris.MediaPlayer2."))
        .filter_map(|player| {
            let r = c
                .call_method(Some(player.as_str()), "/org/mpris/MediaPlayer2", Some("org.freedesktop.DBus.Properties"), "GetAll", &("org.mpris.MediaPlayer2.Player",))
                .ok()?;
            let p: HashMap<String, OwnedValue> = r.body().deserialize().ok()?;
            let state = <&str>::try_from(p.get("PlaybackStatus")?).ok()?;
            if state == "Stopped" {
                return None;
            }
            let meta: HashMap<String, OwnedValue> = p.get("Metadata")?.try_clone().ok()?.try_into().ok()?;
            let text = |k: &str| meta.get(k).and_then(|v| <&str>::try_from(v).ok()).unwrap_or("").to_owned();
            let artist = meta.get("xesam:artist").and_then(|v| Vec::<String>::try_from(v.try_clone().ok()?).ok()).unwrap_or_default().join(", ");
            // shortcut: only covers saved on this computer; web players also save theirs, add a download if one does not.
            let cover = text("mpris:artUrl").strip_prefix("file://").map(|p| PathBuf::from(percent_decode(p))).filter(|p| p.exists());
            Some(Media { playing: state == "Playing", title: text("xesam:title"), artist, cover, player })
        })
        .collect();
    found.sort_by_key(|m| !m.playing);
    found.into_iter().next()
}

fn watch_media(c: Connection, tx: Sender<Msg>) {
    let (ping, pings) = mpsc::channel();
    let players = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).path("/org/mpris/MediaPlayer2").map(|b| b.build());
    let owners = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).member("NameOwnerChanged").map(|b| b.build());
    for rule in [players, owners].into_iter().flatten() {
        let (c, ping) = (c.clone(), ping.clone());
        std::thread::spawn(move || {
            let Ok(it) = zbus::blocking::MessageIterator::for_match_rule(rule, &c, None) else { return };
            for m in it.flatten() {
                let ours = m.header().path().is_some_and(|p| p.as_str() == "/org/mpris/MediaPlayer2")
                    || m.body().deserialize::<(String, String, String)>().is_ok_and(|b| b.0.starts_with("org.mpris.MediaPlayer2."));
                if ours && ping.send(()).is_err() {
                    return;
                }
            }
        });
    }
    let mut last = None;
    loop {
        let now = media(&c);
        if now != last {
            let _ = tx.send(Msg::Media(now.clone()));
            last = now;
        }
        if pings.recv().is_err() {
            return;
        }
        // Players announce one change in several messages.
        std::thread::sleep(Duration::from_millis(120));
        pings.try_iter().for_each(drop);
    }
}

/// The city: `~/.config/fable-os/weather` (name, latitude, longitude on three lines), or the one set in the Plasma version.
fn city() -> Option<[String; 3]> {
    let dir = crate::apps::config();
    if let Ok(t) = fs::read_to_string(dir.join("fable-os/weather")) {
        let mut l = t.lines().map(|l| l.trim().to_owned());
        return Some([l.next()?, l.next()?, l.next()?]);
    }
    let t = fs::read_to_string(dir.join("plasma-org.kde.plasma.desktop-appletsrc")).ok()?;
    let get = |k: &str| t.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).map(String::from);
    Some([get("place")?, get("latitude")?, get("longitude")?])
}

fn watch_weather(tx: Sender<Msg>) {
    let Some([place, lat, lon]) = city() else { return };
    if lat.parse::<f32>().is_err() || lon.parse::<f32>().is_err() {
        return;
    }
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?current=temperature_2m,weather_code,is_day&daily=temperature_2m_max,temperature_2m_min&forecast_days=1&timezone=auto&latitude={lat}&longitude={lon}"
    );
    let _ = tx.send(Msg::Weather(Weather { place: place.clone(), now: None }));
    loop {
        let o = Command::new("curl").args(["-sfm", "15", "--", &url]).output();
        let now = o.ok().and_then(|o| forecast(&o.stdout));
        let ok = now.is_some();
        if ok {
            let _ = tx.send(Msg::Weather(Weather { place: place.clone(), now }));
        }
        std::thread::sleep(Duration::from_secs(if ok { 1800 } else { 120 }));
    }
}

fn forecast(json: &[u8]) -> Option<(f32, u32, bool, f32, f32)> {
    let v: serde_json::Value = serde_json::from_slice(json).ok()?;
    let (c, d) = (&v["current"], &v["daily"]);
    let f = |v: &serde_json::Value| v.as_f64().map(|x| x as f32);
    Some((f(&c["temperature_2m"])?, c["weather_code"].as_u64()? as u32, c["is_day"].as_u64()? == 1, f(&d["temperature_2m_max"][0])?, f(&d["temperature_2m_min"][0])?))
}

/// Starts every background thread and returns the way to ask for changes.
pub fn start(tx: Sender<Msg>) -> mpsc::Sender<Do> {
    let (to, rx) = mpsc::channel();
    let session = Connection::session().inspect_err(|e| eprintln!("fable-shell: no session bus: {e}")).ok();
    if let Some(c) = session.clone() {
        let notes = Notes { tx: tx.clone(), last: 0 };
        let r = c.object_server().at("/org/freedesktop/Notifications", notes).and_then(|_| c.request_name("org.freedesktop.Notifications"));
        if let Err(e) = r {
            eprintln!("fable-shell: another program shows notifications: {e}");
        }
        let tx = tx.clone();
        std::thread::spawn(move || watch_media(c, tx));
    }
    let t = tx.clone();
    std::thread::spawn(move || watch_weather(t));
    std::thread::spawn(move || worker(rx, tx, session));
    to
}

/// Local time from the C library, which knows the user's timezone and language.
pub struct Now {
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub day: i32,
    /// 0 is Sunday.
    pub weekday: i32,
    pub month_days: i32,
    tm: libc::tm,
}

impl Now {
    pub fn get() -> Self {
        let (tm, month_days) = unsafe {
            let t = libc::time(std::ptr::null_mut());
            let mut tm: libc::tm = std::mem::zeroed();
            libc::localtime_r(&t, &mut tm);
            // Day 0 of the next month is the last day of this one.
            let mut end = tm;
            (end.tm_mday, end.tm_mon, end.tm_hour, end.tm_isdst) = (0, tm.tm_mon + 1, 12, -1);
            libc::mktime(&mut end);
            (tm, end.tm_mday)
        };
        Now { hour: tm.tm_hour as u32, minute: tm.tm_min as u32, second: tm.tm_sec as u32, day: tm.tm_mday, weekday: tm.tm_wday, month_days, tm }
    }
    pub fn format(&self, f: &std::ffi::CStr) -> String {
        let mut b = [0u8; 128];
        let n = unsafe { libc::strftime(b.as_mut_ptr().cast(), b.len(), f.as_ptr(), &self.tm) };
        String::from_utf8_lossy(&b[..n]).trim().to_owned()
    }
    /// The time the way the user's language writes it, 12 or 24 hours.
    pub fn clock(&self) -> String {
        let f = unsafe { std::ffi::CStr::from_ptr(libc::nl_langinfo(libc::T_FMT)) }.to_string_lossy().into_owned();
        let twelve = ["%I", "%l", "%r", "%p", "%P"].iter().any(|x| f.contains(x));
        self.format(if twelve { c"%-I:%M %p" } else { c"%H:%M" })
    }
}

pub fn until_next_minute(now: &Now) -> Instant {
    Instant::now() + Duration::from_secs(60 - now.second.min(59) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_volume() {
        assert_eq!(volume("Volume: 0.54"), (0.54, false));
        assert_eq!(volume("Volume: 0.10 [MUTED]"), (0.1, true));
        assert_eq!(volume(""), (0., false));
    }
    #[test]
    fn cleans_notifications() {
        assert_eq!(plain("<b>Hi</b> a &amp; b\n<i>x</i>"), "Hi a & b x");
        assert_eq!(percent_decode("/a%20b/%zz"), "/a b/%zz");
    }
    #[test]
    fn reads_weather() {
        let j = br#"{"current":{"temperature_2m":24.4,"weather_code":2,"is_day":1},"daily":{"temperature_2m_max":[29.1],"temperature_2m_min":[17]}}"#;
        assert_eq!(forecast(j), Some((24.4, 2, true, 29.1, 17.)));
        assert_eq!(forecast(b"no"), None);
    }
}
