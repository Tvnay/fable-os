//! What the shell knows about the computer. Everything slow happens on its own thread and arrives as a `Msg`.
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::{net::UnixStream, process::CommandExt},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{OnceLock, mpsc},
    thread::Thread,
    time::Duration,
};
use zbus::{blocking::Connection, zvariant::OwnedValue};

pub use crate::hw::{Mode, battery};
pub use crate::now::{Now, until_next_minute};
use crate::hw::{backlight, mode, out, set_bright, set_mode};
use crate::radio;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub wifi: bool,
    pub ssid: String,
    /// On its way into a network.
    pub joining: bool,
    pub bluetooth: bool,
    pub device: String,
    pub volume: f32,
    pub muted: bool,
    /// 0..1, `None` without a dimmable screen.
    pub bright: Option<f32>,
    pub mode: Mode,
    /// Name and battery of a phone that is connected through Fab Connekt.
    pub phone: Option<(String, String)>,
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
    /// What the app does when asked: its own word for it, and the button's. "default" is a click on the notification.
    pub actions: Vec<(String, String)>,
    /// Goes to the list of notifications when the island is done with it.
    pub keep: bool,
    pub time: String,
}

/// Which apps use the speakers and the microphone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sound {
    /// Program and name of the app that listens, and whether it also plays sound, as a call does.
    pub call: Option<(String, String, bool)>,
    /// Program and name of an app that plays.
    pub playing: Option<(String, String)>,
}

#[derive(Clone, Debug, Default)]
pub struct Weather {
    pub place: String,
    pub now: Option<(f32, u32, bool, f32, f32)>,
}

pub enum Msg {
    Status(Status),
    Media(Option<Media>),
    Sound(Sound),
    Note(Note),
    NoteGone(u32),
    Weather(Weather),
    /// What Fable Store has for the words typed in the Start menu.
    Offers(Vec<crate::apps::Offer>),
    /// `fable-shell <words>` run by a keyboard shortcut.
    Command(String),
    /// Files from any window, over one of the panels.
    Drag(crate::dnd::Drag),
    /// Something in the desktop folder changed.
    Desk,
    /// The networks (or with true the devices) in reach, and whether the search for them is over.
    Reach(bool, Vec<Row>, bool),
    /// What came of a click on one of them.
    Joined(Row, Result<String, String>),
}

/// A network or device in the lists of the control centre.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// The name of a network, the address of a device.
    pub id: String,
    pub name: String,
    pub note: String,
    pub how: How,
}
/// What a click on it does.
#[derive(Clone, Debug, PartialEq)]
pub enum How {
    /// With the id of the saved connection.
    Up(String),
    Down(String),
    Open,
    Password,
    /// Wants a user name too, which Fable Settings asks for.
    Work,
    Device(&'static str),
}

pub fn reach(blue: bool) -> Vec<Row> {
    if blue {
        let mut l = radio::devices();
        l.sort_by_key(|d| (!d.connected, !d.paired));
        let row = |d: radio::Device| {
            let (note, how) = if d.connected { ("Connected", "disconnect") } else if d.paired { ("", "connect") } else { ("New", "pair") };
            let note = d.charge.map_or(note.into(), |c| format!("{note} {c} %"));
            Row { id: d.mac, name: d.name, note, how: How::Device(how) }
        };
        return l.into_iter().map(row).collect();
    }
    let row = |(n, id): (radio::Net, Option<String>)| {
        let (note, how) = match id {
            Some(id) if n.active => ("Connected", How::Down(id)),
            Some(id) => ("Saved", How::Up(id)),
            None if n.security.is_empty() => ("Open", How::Open),
            None if n.security.contains("802.1X") => ("", How::Work),
            None => ("", How::Password),
        };
        Row { id: n.ssid.clone(), name: n.ssid, note: note.into(), how }
    };
    radio::nets().into_iter().map(row).collect()
}

/// Searches for a few seconds.
pub fn search(blue: bool) {
    if blue {
        let _ = radio::run(&["bluetoothctl", "--timeout", "8", "scan", "on"]);
    } else {
        let _ = radio::run(&["nmcli", "dev", "wifi", "rescan"]);
        std::thread::sleep(Duration::from_secs(3));
    }
}

pub fn join(row: &Row, password: &str) -> Result<String, String> {
    match &row.how {
        How::Up(id) => radio::run(&["nmcli", "--wait", "30", "con", "up", "uuid", id]),
        How::Down(id) => radio::run(&["nmcli", "con", "down", "uuid", id]),
        How::Open => radio::run(&["nmcli", "--wait", "30", "dev", "wifi", "connect", &row.id]),
        How::Password => radio::connect(&Connection::system().map_err(|e| e.to_string())?, &row.id, radio::Login { password, ..Default::default() }),
        How::Work => Ok(String::new()),
        How::Device("pair") => {
            // Headphones, speakers and mice need no code. Others are paired in Fable Settings, which can show one.
            let pair = radio::run(&["bluetoothctl", "--agent", "NoInputNoOutput", "--timeout", "30", "pair", &row.id]);
            pair.map_err(|_| "Pairing did not work. Try it in Settings.")?;
            let _ = radio::run(&["bluetoothctl", "trust", &row.id]);
            radio::run(&["bluetoothctl", "connect", &row.id])
        }
        How::Device(what) => radio::run(&["bluetoothctl", what, &row.id]).map_err(|_| "It did not answer. Is it on and close by?".into()),
    }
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
    /// The person is done with it, or (false) it only ran out. With the action they chose.
    NoteClosed(u32, bool, Option<String>),
}

/// "Volume: 0.54 [MUTED]"
fn volume(s: &str) -> (f32, bool) {
    (s.split_whitespace().nth(1).and_then(|v| v.parse().ok()).unwrap_or(0.), s.contains("MUTED"))
}

fn status(system: Option<&Connection>) -> Status {
    let (volume, muted) = volume(&out("wpctl get-volume @DEFAULT_AUDIO_SINK@"));
    // Without an adapter bluetoothctl waits for seconds.
    let blue = |cmd| if fs::read_dir("/sys/class/bluetooth").is_ok_and(|mut d| d.next().is_some()) { out(cmd) } else { String::new() };
    let ssid = out("nmcli -t -f ACTIVE,SSID dev wifi list --rescan no");
    Status {
        wifi: out("nmcli -t -f WIFI g") == "enabled",
        joining: out("nmcli -t -f TYPE,STATE dev").contains("wifi:connecting"),
        ssid: ssid.lines().find_map(|l| l.strip_prefix("yes:")).unwrap_or("").replace("\\:", ":"),
        bluetooth: blue("bluetoothctl show").contains("Powered: yes"),
        device: blue("bluetoothctl devices Connected").lines().next().and_then(|l| l.splitn(3, ' ').nth(2)).unwrap_or("").into(),
        volume,
        muted,
        bright: backlight().map(|(_, now, max)| now / max),
        mode: mode(system),
        phone: phone().unwrap_or_default(),
    }
}

fn phone() -> Option<Option<(String, String)>> {
    let mut s = UnixStream::connect(std::path::Path::new(&std::env::var_os("XDG_RUNTIME_DIR")?).join("fab-connekt.sock")).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(1))).ok()?;
    let mut list = String::new();
    s.write_all(b"list\n").ok()?;
    s.read_to_string(&mut list).ok()?;
    Some(list.lines().find_map(connected))
}

/// Reads one line of `fab-connektd`: id, name, kind, state, code, battery, charging and more.
fn connected(line: &str) -> Option<(String, String)> {
    let f: Vec<&str> = line.split('\t').collect();
    (f.get(3) == Some(&"here")).then(|| {
        let charge = match (f.get(5), f.get(6)) {
            (Some(&"-1") | None, _) => "Connected".into(),
            (Some(c), Some(&"1")) => format!("{c} %, charging"),
            (Some(c), _) => format!("{c} %"),
        };
        (f[1].into(), charge)
    })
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
                Do::NoteClosed(id, clicked, action) => {
                    if let Some(c) = &session {
                        let (path, name) = ("/org/freedesktop/Notifications", "org.freedesktop.Notifications");
                        if let Some(a) = action {
                            let _ = c.emit_signal(None::<&str>, path, name, "ActionInvoked", &(id, a));
                        }
                        let _ = c.emit_signal(None::<&str>, path, name, "NotificationClosed", &(id, if clicked { 2u32 } else { 1 }));
                    }
                }
            }
        }
        if let Some(v) = slide[0] {
            out(&format!("wpctl set-mute @DEFAULT_AUDIO_SINK@ 0; wpctl set-volume @DEFAULT_AUDIO_SINK@ {v:.2}"));
        }
        if let (Some(v), Some(c)) = (slide[1], &system) {
            set_bright(c, v);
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
        let flag = |k: &str| hints.get(k).and_then(|v| bool::try_from(v).ok()).unwrap_or(false);
        let actions = actions.chunks_exact(2).map(|a| (a[0].clone(), a[1].clone())).collect();
        let _ = self.tx.send(Msg::Note(Note { id, app: app_name, icon, title: summary, body: plain(&body), actions, keep: !flag("transient"), time: Now::get().clock() }));
        id
    }
    fn close_notification(&self, id: u32) {
        let _ = self.tx.send(Msg::NoteGone(id));
    }
    fn get_capabilities(&self) -> Vec<String> {
        vec!["body".into(), "actions".into(), "persistence".into()]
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

/// Joining a network or finding headphones takes seconds, so the answer to a click comes too early to show it.
fn watch_radios(to: mpsc::Sender<Do>) {
    let Ok(c) = Connection::system() else { return };
    let (ping, pings) = mpsc::channel();
    let rule = |path: &str, whole: bool| {
        let b = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).interface("org.freedesktop.DBus.Properties")?.member("PropertiesChanged")?;
        zbus::Result::Ok(if whole { b.path_namespace(path.to_owned())? } else { b.path(path.to_owned())? }.build())
    };
    // Below the path of NetworkManager every access point reports its strength all the time.
    for rule in [rule("/org/freedesktop/NetworkManager", false), rule("/org/bluez", true)].into_iter().flatten() {
        let (c, ping) = (c.clone(), ping.clone());
        std::thread::spawn(move || {
            let Ok(it) = zbus::blocking::MessageIterator::for_match_rule(rule, &c, None) else { return };
            for m in it.flatten() {
                let body = m.body();
                let Ok((_, new, _)) = body.deserialize::<(&str, HashMap<&str, zbus::zvariant::Value>, Vec<&str>)>() else { continue };
                let tells = ["State", "ActiveConnections", "WirelessEnabled", "Powered", "Connected"].iter().any(|k| new.contains_key(k));
                if tells && ping.send(()).is_err() {
                    return;
                }
            }
        });
    }
    while pings.recv().is_ok() {
        std::thread::sleep(Duration::from_millis(250));
        pings.try_iter().for_each(drop);
        if to.send(Do::Look).is_err() {
            return;
        }
    }
}

/// Asks once for every program that other devices cannot reach because of the firewall.
fn watch_doors() {
    const FILE: &str = "firewall-asked";
    let mut asked = crate::apps::list(FILE).unwrap_or_default();
    loop {
        std::thread::sleep(Duration::from_secs(15));
        if !crate::doors::on() {
            continue;
        }
        for (name, ports) in crate::doors::kept_out() {
            if asked.contains(&name) {
                continue;
            }
            asked.push(name.clone());
            // On its own, so that a question nobody answers does not hold up the next one.
            std::thread::spawn(move || {
                let body = "The firewall keeps them away. Allow it only when you know why it asks.";
                let title = format!("May other devices reach {name}?");
                let answer = crate::radio::run_for(600, &["notify-send", "-a", "Fable Firewall", "-i", "fable-firewall", "-A", "yes=Allow", "-A", "no=Keep away", &title, body]);
                match answer.as_deref() {
                    Ok("yes") => {
                        if let Err(e) = crate::doors::open(&ports, &name) {
                            drop(crate::radio::run(&["notify-send", "-a", "Fable Firewall", "-i", "fable-firewall", "The firewall was not changed", &e]));
                        }
                    }
                    Ok("no") => {}
                    // Nobody saw it; ask again after the next login.
                    _ => return,
                }
                let mut known = crate::apps::list(FILE).unwrap_or_default();
                known.push(name);
                crate::apps::save(FILE, &known);
            });
        }
    }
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

fn sound(plays: &str, listens: &str) -> Sound {
    let apps = |json: &str| -> Vec<(String, String)> {
        let list: Vec<serde_json::Value> = serde_json::from_str(json).unwrap_or_default();
        list.iter()
            .filter(|s| s["corked"] != true)
            .filter_map(|s| {
                let text = |k: &str| s["properties"][k].as_str().unwrap_or("").to_owned();
                // Volume meters and screen recorders listen to the speakers, not to the microphone.
                let meter = text("stream.monitor") == "true" || text("stream.capture.sink") == "true" || text("media.name").to_lowercase().contains("peak detect");
                let event = text("media.role") == "event";
                let name = [text("application.name"), text("node.name")].into_iter().find(|n| !n.is_empty())?;
                // The filter for a clear voice listens whenever an app does; the app is in the list too.
                let filter = text("node.name").starts_with("fable_microphone");
                (!meter && !event && !filter).then(|| (text("application.process.binary"), name))
            })
            .collect()
    };
    let (plays, listens) = (apps(plays), apps(listens));
    let call = listens.into_iter().map(|(app, name)| (plays.iter().any(|p| p.0 == app), app, name)).max_by_key(|c| c.0);
    Sound { call: call.map(|(both, app, name)| (app, name, both)), playing: plays.into_iter().next() }
}

fn watch_sound(tx: Sender<Msg>) {
    let (ping, pings) = mpsc::channel();
    std::thread::spawn(move || {
        loop {
            let mut c = Command::new("pactl");
            c.arg("subscribe").env("LC_ALL", "C").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
            // It ends together with the shell.
            unsafe {
                c.pre_exec(|| {
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                    Ok(())
                })
            };
            if let Ok(mut c) = c.spawn() {
                for l in c.stdout.take().into_iter().flat_map(|o| BufReader::new(o).lines()).map_while(Result::ok) {
                    if (l.contains("sink-input") || l.contains("source-output")) && ping.send(()).is_err() {
                        return;
                    }
                }
                let _ = c.wait();
            }
            // The sound system was started again.
            std::thread::sleep(Duration::from_secs(5));
            let _ = ping.send(());
        }
    });
    let mut last = Sound::default();
    loop {
        let now = sound(&out("pactl -f json list sink-inputs"), &out("pactl -f json list source-outputs"));
        if now != last {
            let _ = tx.send(Msg::Sound(now.clone()));
            last = now;
        }
        if pings.recv().is_err() {
            return;
        }
        std::thread::sleep(Duration::from_millis(250));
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

static WEATHER: OnceLock<Thread> = OnceLock::new();
/// The city may be another one now.
pub fn look_at_weather() {
    if let Some(t) = WEATHER.get() {
        t.unpark();
    }
}

fn watch_weather(tx: Sender<Msg>) {
    let mut shown = String::new();
    loop {
        let Some([place, lat, lon]) = city().filter(|c| c[1].parse::<f32>().is_ok() && c[2].parse::<f32>().is_ok()) else {
            std::thread::park();
            continue;
        };
        if place != shown {
            shown = place.clone();
            let _ = tx.send(Msg::Weather(Weather { place: place.clone(), now: None }));
        }
        let url = format!(
            "https://api.open-meteo.com/v1/forecast?current=temperature_2m,weather_code,is_day&daily=temperature_2m_max,temperature_2m_min&forecast_days=1&timezone=auto&latitude={lat}&longitude={lon}"
        );
        let o = Command::new("curl").args(["-sfm", "15", "--", &url]).output();
        let now = o.ok().and_then(|o| forecast(&o.stdout));
        let ok = now.is_some();
        if ok {
            let _ = tx.send(Msg::Weather(Weather { place, now }));
        }
        std::thread::park_timeout(Duration::from_secs(if ok { 1800 } else { 120 }));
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
    std::thread::spawn(move || watch_sound(t));
    let t = to.clone();
    std::thread::spawn(move || watch_radios(t));
    std::thread::spawn(watch_doors);
    let t = tx.clone();
    let _ = WEATHER.set(std::thread::spawn(move || watch_weather(t)).thread().clone());
    std::thread::spawn(move || worker(rx, tx, session));
    to
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_phone() {
        let line = |state, charge, plug| super::connected(&format!("id\tPixel\tphone\t{state}\t\t{charge}\t{plug}\t0\t")).map(|p| p.1);
        assert_eq!([line("here", 76, 1), line("here", 5, 0), line("here", -1, 0), line("away", 76, 0)], [Some("76 %, charging".into()), Some("5 %".into()), Some("Connected".into()), None]);
        assert_eq!(super::connected(""), None);
    }

    #[test]
    fn reads_volume() {
        assert_eq!(volume("Volume: 0.54"), (0.54, false));
        assert_eq!(volume("Volume: 0.10 [MUTED]"), (0.1, true));
        assert_eq!(volume(""), (0., false));
    }
    #[test]
    fn hears_calls() {
        let s = |app: &str, more: &str| format!(r#"{{"index":1,"corked":false,"properties":{{"application.name":"{app} name","application.process.binary":"{app}"{more}}}}}"#);
        let list = |v: &[String]| format!("[{}]", v.join(","));
        let (chat, song) = (s("chat", ""), s("song", ""));
        let call = sound(&list(&[song.clone(), chat.clone()]), &list(&[s("rec", ""), chat]));
        assert_eq!(call.call, Some(("chat".into(), "chat name".into(), true)));
        assert_eq!(call.playing, Some(("song".into(), "song name".into())));
        assert_eq!(sound("[]", &list(&[s("meter", r#","stream.monitor":"true""#)])), Sound::default());
        assert_eq!(sound(&list(&[song.replace("false", "true")]), "no"), Sound::default());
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
