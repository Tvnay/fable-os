//! The desktop's side: notifications and music players. One worker does it all in order, so a slow program never holds up a phone.
use crate::{files, hub::hub, packet::Packet, plug};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    io::Read,
    net::IpAddr,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{Mutex, OnceLock, mpsc::{Sender, channel}},
    thread,
};
use zbus::{blocking::{Connection, MessageIterator}, message::Type, zvariant::{OwnedValue, Value as Var}};

const NOTES: (&str, &str) = ("org.freedesktop.Notifications", "/org/freedesktop/Notifications");
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PLAYERS: &str = "/org/mpris/MediaPlayer2";
const PROPS: &str = "org.freedesktop.DBus.Properties";

/// What a notification on the screen belongs to.
#[derive(Clone, PartialEq)]
enum Of {
    Pairing(String),
    Phone { id: String, note: String, reply: String, clear: bool, title: String, words: String },
    Call(String),
    Files(PathBuf),
}

type Job = Box<dyn FnOnce(&Connection) + Send>;
static WORK: OnceLock<Sender<Job>> = OnceLock::new();
static SHOWN: Mutex<Option<HashMap<u32, Of>>> = Mutex::new(None);

pub fn later(f: impl FnOnce(&Connection) + Send + 'static) {
    if let Some(w) = WORK.get() {
        let _ = w.send(Box::new(f));
    }
}

pub fn start() -> zbus::Result<()> {
    let bus = Connection::session()?;
    for rule in [
        "type='signal',interface='org.freedesktop.Notifications'",
        "type='signal',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged',path='/org/mpris/MediaPlayer2'",
        "type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg0namespace='org.mpris.MediaPlayer2'",
    ] {
        bus.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "AddMatch", &rule)?;
    }
    let (tx, rx) = channel::<Job>();
    let _ = WORK.set(tx);
    let c = bus.clone();
    thread::spawn(move || rx.iter().for_each(|job| job(&c)));
    thread::spawn(move || {
        for m in MessageIterator::from(bus).flatten().filter(|m| m.message_type() == Type::Signal) {
            let h = m.header();
            match h.member().map(|m| m.as_str()) {
                Some("ActionInvoked") => {
                    if let Ok((n, key)) = m.body().deserialize::<(u32, String)>() {
                        pressed(n, &key);
                    }
                }
                Some("NotificationClosed") => {
                    if let Ok((n, why)) = m.body().deserialize::<(u32, u32)>() {
                        closed(n, why);
                    }
                }
                Some("NameOwnerChanged") => later(|c| tell_players(c, None)),
                Some("PropertiesChanged") => {
                    let from = h.sender().map(|s| s.to_string());
                    later(move |c| tell_players(c, from));
                }
                _ => {}
            }
        }
    });
    Ok(())
}

fn show(c: &Connection, replaces: u32, app: &str, icon: &str, title: &str, words: &str, actions: &[(&str, &str)], of: Option<Of>) {
    let actions: Vec<&str> = actions.iter().flat_map(|a| [a.0, a.1]).collect();
    let words = words.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let hints: HashMap<&str, Var> = HashMap::from([("desktop-entry", Var::from("fab-connekt"))]);
    // Held until it is known by its number: its button could be pressed at once.
    let mut shown = SHOWN.lock().unwrap();
    match c.call_method(Some(NOTES.0), NOTES.1, Some(NOTES.0), "Notify", &(app, replaces, icon, title, words, actions, hints, -1i32)).and_then(|m| m.body().deserialize::<u32>()) {
        Ok(n) => {
            let shown = shown.get_or_insert_default();
            shown.remove(&n);
            shown.extend(of.map(|of| (n, of)));
        }
        Err(e) => eprintln!("notification: {e}"),
    }
}

fn find(is: impl Fn(&Of) -> bool) -> Option<(u32, Of)> {
    SHOWN.lock().unwrap().as_ref()?.iter().find(|(_, of)| is(of)).map(|(n, of)| (*n, of.clone()))
}
fn forget(n: u32) -> Option<Of> {
    SHOWN.lock().unwrap().as_mut()?.remove(&n)
}
fn close(c: &Connection, is: impl Fn(&Of) -> bool) {
    if let Some((n, _)) = find(is) {
        forget(n);
        let _ = c.call_method(Some(NOTES.0), NOTES.1, Some(NOTES.0), "CloseNotification", &n);
    }
}

pub fn tell(app: &str, icon: &str, title: &str, words: &str) {
    let (app, icon, title, words) = (app.to_owned(), icon.to_owned(), title.to_owned(), words.to_owned());
    later(move |c| show(c, 0, &app, &icon, &title, &words, &[], None));
}

pub fn received(from: &str, what: &str, files: &[PathBuf]) {
    let (from, what) = (from.to_owned(), what.to_owned());
    let at = if files.len() == 1 { files[0].clone() } else { files::downloads() };
    later(move |c| show(c, 0, &from, "fab-connekt", &format!("Received from {from}"), &what, &[("open", "Open")], Some(Of::Files(at))));
}

pub fn ask_pair(id: &str) {
    let id = id.to_owned();
    later(move |c| {
        let Some(line) = hub().list().lines().find(|l| l.starts_with(&id)).map(str::to_owned) else { return };
        let f: Vec<&str> = line.split('\t').collect();
        // Over already.
        if f[3] == "asks" {
            show(c, 0, "Fab Connekt", "fab-connekt", &format!("{} wants to pair", f[1]), &format!("Only if it shows {} too", f[4]), &[("no", "Refuse"), ("yes", "Pair")], Some(Of::Pairing(id)));
        }
    });
}
pub fn pair_over(id: &str) {
    let id = id.to_owned();
    later(move |c| {
        close(c, |of| *of == Of::Pairing(id.clone()));
        close(c, |of| *of == Of::Call(id.clone()));
    });
}

fn pressed(n: u32, key: &str) {
    match forget(n) {
        Some(Of::Pairing(id)) if key == "yes" => plug::pair(&id, true),
        Some(Of::Pairing(id)) => plug::unpair(&id),
        Some(Of::Files(at)) => drop(Command::new("xdg-open").arg(at).stdin(Stdio::null()).spawn().map(|mut c| thread::spawn(move || c.wait()))),
        Some(Of::Phone { id, reply, title, words, .. }) if key == "reply" => {
            drop(Command::new("fab-connekt").args(["reply", &id, &reply, &title, &words]).stdin(Stdio::null()).spawn().map(|mut c| thread::spawn(move || c.wait())))
        }
        Some(Of::Phone { id, note, .. }) => hub().send(&id, "notification.action", json!({ "key": note, "action": key })),
        _ => {}
    }
}
fn closed(n: u32, why: u32) {
    // 2: a person closed it, so it can go on the phone as well.
    if let Some(Of::Phone { id, note, clear: true, .. }) = forget(n)
        && why == 2
    {
        hub().send(&id, "notification.request", json!({ "cancel": note }));
    }
}

/// The picture of a notification, kept by its checksum.
fn picture(id: &str, p: &Packet, ip: IpAddr) -> Option<PathBuf> {
    let (port, size) = p.load.filter(|l| l.1 <= 2 << 20)?;
    let hash = Some(p.text("payloadHash")).filter(|h| (16..=128).contains(&h.len()) && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let dir = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("fab-connekt-pictures");
    let at = dir.join(format!("{hash}.png"));
    if !at.exists() {
        let mut b = vec![];
        files::fetch(id, ip, port).ok()?.take(size).read_to_end(&mut b).ok()?;
        fs::create_dir_all(&dir).ok()?;
        fs::write(&at, b).ok()?;
    }
    Some(at)
}

pub fn phone_note(id: &str, name: &str, p: Packet, ip: IpAddr) {
    let note = p.text("id").to_owned();
    let same = |id: String, note: String| move |of: &Of| matches!(of, Of::Phone { id: i, note: n, .. } if *i == id && *n == note);
    if p.yes("isCancel") {
        let (id, note) = (id.to_owned(), note);
        return later(move |c| close(c, same(id, note)));
    }
    let first = |keys: &[&str]| keys.iter().map(|k| p.text(k)).find(|t| !t.is_empty()).unwrap_or("").chars().take(600).collect::<String>();
    let (title, words, app) = (first(&["title", "appName", "ticker"]), first(&["text", "ticker"]), first(&["appName"]));
    let old = find(same(id.into(), note.clone()));
    // "Silent" ones were there before this computer came; and many apps repeat themselves without news.
    if note.is_empty() || title.is_empty() || (old.is_none() && p.yes("silent")) || old.as_ref().is_some_and(|o| matches!(&o.1, Of::Phone { title: t, words: w, .. } if *t == title && *w == words)) {
        return;
    }
    let (id, app) = (id.to_owned(), if app.is_empty() { name.to_owned() } else { format!("{app} · {name}") });
    thread::spawn(move || {
        let icon = picture(&id, &p, ip).map_or("fab-connekt".into(), |p| p.to_string_lossy().into_owned());
        later(move |c| {
            let reply = p.text("requestReplyId").to_owned();
            let mut actions: Vec<(&str, &str)> = vec![];
            if !reply.is_empty() {
                actions.push(("reply", "Reply"));
            }
            actions.extend(p.body["actions"].as_array().into_iter().flatten().filter_map(|a| a.as_str()).map(|a| (a, a)).take(3 - actions.len()));
            let of = Of::Phone { id: id.clone(), note: note.clone(), reply, clear: p.yes("isClearable"), title: title.clone(), words: words.clone() };
            let old = find(same(id, note)).map_or(0, |o| o.0);
            show(c, old, &app, &icon, &title, &words, &actions, Some(of));
        });
    });
}

pub fn call(id: &str, name: &str, p: &Packet) {
    /// Players this program paused for a call.
    static PAUSED: Mutex<Vec<String>> = Mutex::new(vec![]);
    let who = [p.text("contactName"), p.text("phoneNumber"), "Unknown number"].into_iter().find(|t| !t.is_empty()).unwrap_or("").to_owned();
    let (id, name, event, over) = (id.to_owned(), name.to_owned(), p.text("event").to_owned(), p.yes("isCancel"));
    later(move |c| {
        let method = |bus: &str, what: &str| drop(c.call_method(Some(bus), PLAYERS, Some(PLAYER), what, &()));
        if over || event == "missedCall" {
            close(c, |of| *of == Of::Call(id.clone()));
            for bus in PAUSED.lock().unwrap().drain(..) {
                method(&bus, "Play");
            }
        }
        if over {
            return;
        }
        match event.as_str() {
            "ringing" => show(c, 0, &name, "call-start", &who, "is calling", &[], Some(Of::Call(id))),
            "missedCall" => show(c, 0, &name, "call-stop", &who, "Missed call", &[], None),
            "talking" => {}
            _ => return,
        }
        if event != "missedCall" {
            for (bus, _) in players(c) {
                if props(c, &bus, PLAYER).get("PlaybackStatus").is_some_and(|s| text(s) == "Playing") {
                    method(&bus, "Pause");
                    PAUSED.lock().unwrap().push(bus);
                }
            }
        }
    });
}

fn text(v: &OwnedValue) -> String {
    <&str>::try_from(v).unwrap_or("").to_owned()
}
fn props(c: &Connection, bus: &str, of: &str) -> HashMap<String, OwnedValue> {
    c.call_method(Some(bus), PLAYERS, Some(PROPS), "GetAll", &of).ok().and_then(|m| m.body().deserialize().ok()).unwrap_or_default()
}
/// Bus name and shown name of every player. Two with the same name get numbers.
fn players(c: &Connection) -> Vec<(String, String)> {
    let names: Vec<String> = c.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "ListNames", &()).ok().and_then(|m| m.body().deserialize().ok()).unwrap_or_default();
    let mut all: Vec<(String, String)> = vec![];
    for bus in names.into_iter().filter(|n| n.starts_with("org.mpris.MediaPlayer2.")) {
        let name = props(c, &bus, "org.mpris.MediaPlayer2").get("Identity").map(text).unwrap_or_default();
        let twins = all.iter().filter(|p| p.1 == name || p.1.starts_with(&format!("{name} ("))).count();
        all.push((bus, if twins > 0 { format!("{name} ({})", twins + 1) } else { name }));
    }
    all
}

fn number(v: Option<&OwnedValue>) -> Option<i64> {
    let v = v?;
    i64::try_from(v).ok().or_else(|| u64::try_from(v).ok()?.try_into().ok()).or_else(|| i32::try_from(v).ok().map(Into::into))
}

/// What a player plays, in the phone's words. Times are thousandths of a second there.
fn playing(c: &Connection, bus: &str, name: &str) -> Value {
    let p = props(c, bus, PLAYER);
    let meta: HashMap<String, OwnedValue> = p.get("Metadata").and_then(|m| m.try_clone().ok()).and_then(|m| m.try_into().ok()).unwrap_or_default();
    let word = |k: &str| meta.get(k).map(text).unwrap_or_default();
    let artist = meta.get("xesam:artist").and_then(|a| Vec::<String>::try_from(a.try_clone().ok()?).ok()).unwrap_or_default().join(", ");
    let can = |k: &str| p.get(k).and_then(|v| bool::try_from(v).ok()).unwrap_or(false);
    let pos = c.call_method(Some(bus), PLAYERS, Some(PROPS), "Get", &(PLAYER, "Position")).ok().and_then(|m| m.body().deserialize::<OwnedValue>().ok());
    json!({
        "player": name, "title": word("xesam:title"), "artist": artist, "album": word("xesam:album"), "albumArtUrl": word("mpris:artUrl"), "url": word("xesam:url"),
        "length": number(meta.get("mpris:length")).map_or(-1, |l| l / 1000), "pos": number(pos.as_ref()).unwrap_or(0) / 1000,
        "isPlaying": p.get("PlaybackStatus").is_some_and(|s| text(s) == "Playing"),
        "canPause": can("CanPause"), "canPlay": can("CanPlay"), "canGoNext": can("CanGoNext"), "canGoPrevious": can("CanGoPrevious"), "canSeek": can("CanSeek"),
        "volume": p.get("Volume").and_then(|v| f64::try_from(v).ok()).map_or(100, |v| (v * 100.).round() as i64),
    })
}

/// Tells phones about the player with this address on the bus, or without one which players there are.
fn tell_players(c: &Connection, from: Option<String>) {
    let phones = hub().friends("mpris");
    if phones.is_empty() {
        return;
    }
    let all = players(c);
    let body = match from {
        None => json!({ "playerList": all.iter().map(|p| &p.1).collect::<Vec<_>>(), "supportAlbumArtPayload": true }),
        Some(from) => {
            let owner = |bus: &str| c.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "GetNameOwner", &bus).ok().and_then(|m| m.body().deserialize::<String>().ok());
            let Some((bus, name)) = all.iter().find(|p| owner(&p.0).as_ref() == Some(&from)) else { return };
            playing(c, bus, name)
        }
    };
    for (_, l) in phones {
        l.send("mpris", body.clone(), None);
    }
}

fn unescape(s: &str) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    let (b, mut out, mut i) = (s.as_bytes(), vec![], 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| u8::from_str_radix(s.get(i + 1..i + 3)?, 16).ok()).flatten();
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    std::ffi::OsString::from_vec(out).into()
}

/// The phone as a remote control.
pub fn player(id: &str, p: Packet) {
    let id = id.to_owned();
    later(move |c| {
        let all = players(c);
        let list = || hub().send(&id, "mpris", json!({ "playerList": all.iter().map(|p| &p.1).collect::<Vec<_>>(), "supportAlbumArtPayload": true }));
        if p.yes("requestPlayerList") {
            list();
        }
        if p.text("player").is_empty() {
            return;
        }
        let Some((bus, name)) = all.iter().find(|a| a.1 == p.text("player")) else { return list() };
        if let Some(url) = p.body["albumArtUrl"].as_str() {
            // Only the picture this player shows right now, never just any file.
            let now = playing(c, bus, name);
            if let Some(path) = url.strip_prefix("file://").filter(|_| now["albumArtUrl"] == url).map(unescape) {
                let (id, body) = (id.clone(), json!({ "player": name, "albumArtUrl": url, "transferringAlbumArt": true }));
                thread::spawn(move || files::give(&id, "mpris", &[(path, body)], &false.into(), false));
            }
            return;
        }
        let call = |what: &str| c.call_method(Some(bus.as_str()), PLAYERS, Some(PLAYER), what, &());
        if let Some(what) = ["PlayPause", "Play", "Pause", "Stop", "Next", "Previous"].into_iter().find(|a| *a == p.text("action")) {
            let _ = call(what);
        }
        if let Some(v) = p.number("setVolume") {
            let _ = c.call_method(Some(bus.as_str()), PLAYERS, Some(PROPS), "Set", &(PLAYER, "Volume", Var::from(v.clamp(0, 100) as f64 / 100.)));
        }
        let seek = |by: i64| drop(c.call_method(Some(bus.as_str()), PLAYERS, Some(PLAYER), "Seek", &by));
        if let Some(by) = p.number("Seek") {
            seek(by);
        }
        if let Some(to) = p.number("SetPosition") {
            seek(to.saturating_sub(playing(c, bus, name)["pos"].as_i64().unwrap_or(0)).saturating_mul(1000));
        }
        if p.yes("requestNowPlaying") || p.yes("requestVolume") {
            hub().send(&id, "mpris", playing(c, bus, name));
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_file_addresses() {
        assert_eq!(super::unescape("/a%20b/%C3%BC%zz%"), std::path::PathBuf::from("/a b/ü%zz%"));
    }
}
