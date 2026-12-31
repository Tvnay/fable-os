//! When an app wants to open or save a file, Fable Files asks for it; when one wants to share the screen, `fable-share` does.
//! `fable-shot` takes the pictures apps ask for. The desktop portal calls this over D-Bus.
#[allow(dead_code)] // the shell uses the rest
#[path = "../apps.rs"]
mod apps;
#[path = "../cast.rs"]
mod cast;
#[allow(dead_code)]
#[path = "../draw.rs"]
mod draw;
#[allow(dead_code)]
#[path = "../theme.rs"]
mod theme;
#[path = "../window.rs"]
mod window;

use std::{
    collections::HashMap,
    ffi::OsStr,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

type Options = HashMap<String, OwnedValue>;

fn main() -> zbus::Result<()> {
    let bus = zbus::blocking::Connection::session()?;
    let messages = zbus::blocking::MessageIterator::from(&bus);
    bus.request_name("org.freedesktop.impl.portal.desktop.fable")?;
    let open: Arc<window::Open> = Default::default();
    let shares: Shares = Default::default();
    let _ = bus.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "AddMatch", &"type='signal',interface='org.freedesktop.Notifications',member='ActionInvoked'");
    for m in messages {
        let m = m?;
        if m.message_type() == zbus::message::Type::Signal && m.header().member().is_some_and(|x| x == "ActionInvoked") {
            let note = m.body().deserialize::<(u32, String)>().map_or(0, |b| b.0);
            let l = shares.lock().unwrap();
            if let Some((_, s)) = l.iter().find(|(_, s)| note != 0 && s.note == note) {
                s.stop();
            }
        }
        if m.message_type() != zbus::message::Type::MethodCall {
            continue;
        }
        let h = m.header();
        let what = h.member().map_or("", |x| x.as_str()).to_owned();
        match what.as_str() {
            "OpenFile" | "SaveFile" | "SaveFiles" => {
                let Ok((handle, _, _, title, options)) = m.body().deserialize::<(OwnedObjectPath, String, String, String, Options)>() else {
                    bus.reply_error(&h, "org.freedesktop.DBus.Error.InvalidArgs", &"")?;
                    continue;
                };
                open.lock().unwrap().insert(handle.to_string(), None);
                let (bus, m, open) = (bus.clone(), m.clone(), open.clone());
                std::thread::spawn(move || {
                    let out = window::run(&open, handle.as_str(), Command::new("fable-files").args(question(&what, &title, &options)), "");
                    let uris = out.map(|o| answer(&what, &o, &options));
                    let results = uris.iter().map(|u| ("uris", Value::from(u.clone()))).collect::<HashMap<_, _>>();
                    // 1 means that somebody pressed Cancel.
                    let _ = bus.reply(&m.header(), &(uris.is_none() as u32, results));
                });
            }
            // The person chooses what the app gets, so there is nothing else to allow.
            "Screenshot" => {
                let Ok((handle, _, _, _)) = m.body().deserialize::<(OwnedObjectPath, String, String, Options)>() else {
                    bus.reply_error(&h, "org.freedesktop.DBus.Error.InvalidArgs", &"")?;
                    continue;
                };
                open.lock().unwrap().insert(handle.to_string(), None);
                let (bus, m, open) = (bus.clone(), m.clone(), open.clone());
                std::thread::spawn(move || {
                    let out = window::run(&open, handle.as_str(), &mut Command::new("fable-shot"), "").unwrap_or_default();
                    let uri = Some(out.trim_ascii()).filter(|o| !o.is_empty()).map(address);
                    let results = uri.iter().map(|u| ("uri", Value::from(u.as_str()))).collect::<HashMap<_, _>>();
                    let _ = bus.reply(&m.header(), &(uri.is_none() as u32, results));
                });
            }
            "PickColor" => bus.reply(&h, &(2u32, HashMap::<&str, Value>::new()))?,
            "CreateSession" | "SelectSources" => {
                let b = m.body();
                let named = b.deserialize::<(OwnedObjectPath, OwnedObjectPath, String, Options)>();
                let Ok((_, session, _, o)) = named else {
                    bus.reply_error(&h, "org.freedesktop.DBus.Error.InvalidArgs", &"")?;
                    continue;
                };
                let mut l = shares.lock().unwrap();
                let s = l.entry(session.to_string()).or_default();
                if what == "SelectSources" {
                    s.kinds = get(&o, "types").unwrap_or(SCREEN);
                    s.many = get(&o, "multiple").unwrap_or(false);
                    s.keep = get::<u32>(&o, "persist_mode").unwrap_or(0) != 0;
                    s.again = last_time(&o);
                    s.pointer = get::<u32>(&o, "cursor_mode").unwrap_or(1) == POINTER_IN_PICTURE;
                }
                drop(l);
                bus.reply(&h, &(0u32, HashMap::from([("session_id", Value::from(session.as_str()))])))?;
            }
            "Start" => {
                let Ok((handle, session, app, _, _)) = m.body().deserialize::<(OwnedObjectPath, OwnedObjectPath, String, String, Options)>() else {
                    bus.reply_error(&h, "org.freedesktop.DBus.Error.InvalidArgs", &"")?;
                    continue;
                };
                open.lock().unwrap().insert(handle.to_string(), None);
                let (bus, m, open, shares) = (bus.clone(), m.clone(), open.clone(), shares.clone());
                std::thread::spawn(move || {
                    let (streams, kept) = share(&bus, &open, &shares, handle.as_str(), session.as_str(), &app);
                    let mut results = if streams.is_empty() { HashMap::new() } else { HashMap::from([("streams", Value::from(streams.clone()))]) };
                    if let Some(k) = kept.filter(|_| !streams.is_empty()) {
                        // Never longer than the app runs, whatever it asked for.
                        results.extend([("persist_mode", Value::from(1u32)), ("restore_data", Value::from((KEPT.0, KEPT.1, Value::from(k))))]);
                    }
                    let _ = bus.reply(&m.header(), &(streams.is_empty() as u32, results));
                });
            }
            "Get" | "GetAll" if h.interface().is_some_and(|i| i == "org.freedesktop.DBus.Properties") => {
                let of = m.body().deserialize::<(String, String)>().map(|b| b.0).or_else(|_| m.body().deserialize::<String>()).unwrap_or_default();
                let version = if of.ends_with("Screenshot") { 1 } else { 4 };
                let all = [("AvailableSourceTypes", SCREEN | WINDOW), ("AvailableCursorModes", 1 | POINTER_IN_PICTURE), ("version", version)];
                match m.body().deserialize::<(String, String)>().ok().filter(|_| what == "Get") {
                    Some((_, name)) => match all.iter().find(|p| p.0 == name) {
                        Some(p) => bus.reply(&h, &Value::from(p.1))?,
                        None => bus.reply_error(&h, "org.freedesktop.DBus.Error.UnknownProperty", &"")?,
                    },
                    None => bus.reply(&h, &all.iter().map(|p| (p.0, Value::from(p.1))).collect::<HashMap<_, _>>())?,
                };
            }
            // The app has gone, or does not want to know any more.
            "Close" => {
                if let Some(s) = shares.lock().unwrap().get(h.path().map_or("", |p| p.as_str())) {
                    s.stop();
                }
                window::stop(&open, h.path().map_or("", |p| p.as_str()));
                bus.reply(&h, &())?;
            }
            _ => bus.reply_error(&h, "org.freedesktop.DBus.Error.UnknownMethod", &"")?,
        }
    }
    Ok(())
}

// ---- Sharing the screen

const SCREEN: u32 = 1;
const WINDOW: u32 = 2;
const POINTER_IN_PICTURE: u32 = 2;
/// Marks a choice that comes back from the desktop portal as ours.
const KEPT: (&str, u32) = ("Fable", 1);
/// One app's sharing, by the name of its session.
#[derive(Default)]
struct Share {
    kinds: u32,
    many: bool,
    pointer: bool,
    /// The app may ask for the same thing again without a question.
    keep: bool,
    /// What was chosen last time.
    again: Option<String>,
    stop: Arc<AtomicBool>,
    /// The notification that says so.
    note: u32,
}
impl Share {
    fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
type Shares = Arc<Mutex<HashMap<String, Share>>>;
type Stream = (u32, HashMap<String, Value<'static>>);

/// Asks what to share and starts it. No streams mean that somebody said no. The text is the choice, for the next time.
fn share(bus: &zbus::blocking::Connection, open: &window::Open, shares: &Shares, handle: &str, session: &str, app: &str) -> (Vec<Stream>, Option<String>) {
    let (kinds, many, pointer, keep, again, stop) = match shares.lock().unwrap().get(session) {
        Some(s) => (s.kinds, s.many, s.pointer, s.keep, s.again.clone(), s.stop.clone()),
        None => return (vec![], None),
    };
    let (screens, windows) = cast::all().unwrap_or_else(|e| {
        eprintln!("fable-portal: {e}");
        Default::default()
    });
    let mut apps = apps::Apps::load();
    let name = apps.of_window(app).map(|a| a.name.clone()).unwrap_or_else(|| if app.is_empty() { "An app".into() } else { app.into() });
    let clean = |t: &str| t.replace(['\t', '\n'], " ");
    let mut list: Vec<(cast::What, String)> = vec![];
    if kinds & SCREEN != 0 {
        for (i, s) in screens.iter().enumerate() {
            let title = if screens.len() == 1 { "Whole screen".into() } else { format!("Screen {}", i + 1) };
            list.push((cast::What::Screen(s.name.clone()), format!("{title}\t{}\t", clean(&s.about))));
        }
    }
    if kinds & WINDOW != 0 {
        for w in &windows {
            let of = apps.of_window(&w.app).cloned();
            let icon = of.as_ref().and_then(|a| apps.icon(&a.icon)).map(|i| i.0.display().to_string()).unwrap_or_default();
            let of = of.map_or(w.app.clone(), |a| a.name);
            list.push((cast::What::Window(w.id.clone()), format!("{}\t{}\t{icon}", clean(if w.title.is_empty() { &of } else { &w.title }), clean(&of))));
        }
    }
    let lines = list.iter().map(|l| l.1.as_str()).collect::<Vec<_>>().join("\n");
    let names: Vec<String> = list.iter().map(|l| l.0.text()).collect();
    let picker = std::env::current_exe().ok().map(|e| e.with_file_name("fable-share")).filter(|p| p.exists()).unwrap_or("fable-share".into());
    let picked = match again.and_then(|a| same(&a, &names)) {
        Some(p) => p,
        None => match window::run(open, handle, Command::new(picker).arg(&name).args(many.then_some("--many")), &lines) {
            Some(out) => picks(&out, list.len(), many),
            None => return (vec![], None),
        },
    };
    let kept = keep.then(|| picked.iter().map(|i| names[*i].as_str()).collect::<Vec<_>>().join("\n"));
    let left = Arc::new(std::sync::atomic::AtomicUsize::new(picked.len()));
    let mut streams: Vec<Stream> = vec![];
    for i in picked {
        let what = list[i].0.clone();
        let kind = if matches!(what, cast::What::Screen(_)) { SCREEN } else { WINDOW };
        let (bus, shares, session, left) = (bus.clone(), shares.clone(), session.to_owned(), left.clone());
        let over = move || {
            // The last one to end takes the session with it.
            if left.fetch_sub(1, Ordering::Relaxed) == 1 {
                let note = shares.lock().unwrap().remove(&session).map_or(0, |s| s.note);
                let _ = bus.call_method(Some(NOTES), "/org/freedesktop/Notifications", Some(NOTES), "CloseNotification", &note);
                let _ = bus.emit_signal(None::<&str>, session.as_str(), "org.freedesktop.impl.portal.Session", "Closed", &());
            }
        };
        if let Some((node, (w, h))) = cast::start(what, pointer, stop.clone(), over) {
            streams.push((node, HashMap::from([("size".into(), Value::from((w as i32, h as i32))), ("source_type".into(), kind.into())])));
        }
    }
    if !streams.is_empty() {
        let hints = HashMap::from([("urgency", Value::from(2u8))]);
        let said = (&name, 0u32, "fable-settings", "Your screen is shared", format!("{name} can see what you chose."), vec!["stop", "Stop sharing"], hints, 0i32);
        let note = bus.call_method(Some(NOTES), "/org/freedesktop/Notifications", Some(NOTES), "Notify", &said).ok().and_then(|r| r.body().deserialize::<u32>().ok()).unwrap_or(0);
        if let Some(s) = shares.lock().unwrap().get_mut(session) {
            s.note = note
        }
    }
    (streams, kept)
}
/// Where the things of the last time are in the list. If one is gone, the question comes again.
fn same(kept: &str, names: &[String]) -> Option<Vec<usize>> {
    kept.lines().map(|k| names.iter().position(|n| n == k)).collect::<Option<Vec<_>>>().filter(|l| !l.is_empty())
}
const NOTES: &str = "org.freedesktop.Notifications";
/// The numbers `fable-share` printed that are in the list.
fn picks(out: &[u8], of: usize, many: bool) -> Vec<usize> {
    String::from_utf8_lossy(out).lines().filter_map(|l| l.parse().ok()).filter(|i| *i < of).take(if many { of } else { 1 }).collect()
}

fn get<T: TryFrom<OwnedValue>>(o: &Options, key: &str) -> Option<T> {
    o.get(key)?.try_clone().ok()?.try_into().ok()
}
/// What `Start` gave the app to keep, if it is ours: (who, version, a text inside a variant).
fn last_time(o: &Options) -> Option<String> {
    let Value::Structure(s) = &**o.get("restore_data")? else { return None };
    let [Value::Str(who), Value::U32(version), Value::Value(what)] = s.fields() else { return None };
    let Value::Str(what) = &**what else { return None };
    ((who.as_str(), *version) == KEPT).then(|| what.to_string())
}
/// A path as D-Bus carries it: bytes with a zero at the end.
fn path(b: Vec<u8>) -> PathBuf {
    PathBuf::from(OsStr::from_bytes(b.split(|b| *b == 0).next().unwrap_or(&[])))
}

/// How Fable Files is called for one question.
fn question(what: &str, title: &str, o: &Options) -> Vec<std::ffi::OsString> {
    let yes = |k| get::<bool>(o, k).unwrap_or(false);
    let pick = match what {
        "SaveFile" => "save",
        "SaveFiles" => "folder",
        _ if yes("directory") => "folder",
        _ if yes("multiple") => "many",
        _ => "open",
    };
    let file = get::<Vec<u8>>(o, "current_file").map(path);
    let folder = get::<Vec<u8>>(o, "current_folder").map(path).or_else(|| Some(file.as_ref()?.parent()?.into())).filter(|d| d.is_dir());
    let name = get::<String>(o, "current_name").or_else(|| Some(file.as_ref()?.file_name()?.to_string_lossy().into_owned()));
    // Every kind the app can read at once; Fable Files has no list to choose one kind from.
    let kinds = get::<Vec<(String, Vec<(u32, String)>)>>(o, "filters").unwrap_or_default();
    let mut suit: Vec<String> = kinds.into_iter().flat_map(|k| k.1).map(|k| k.1).filter(|k| !k.contains(' ')).collect();
    if what != "OpenFile" {
        suit.clear()
    }
    let label = get::<String>(o, "accept_label").unwrap_or_default().replace('_', "");
    let mut args: Vec<std::ffi::OsString> = ["--pick", pick, "--title", title, "--button", &label, "--name", &name.unwrap_or_default(), "--suit", &suit.join(" ")].map(Into::into).into();
    args.extend(folder.map(Into::into));
    args
}

/// Addresses of what was chosen. For several files to save it is a folder, and each gets a free name in it.
fn answer(what: &str, out: &[u8], o: &Options) -> Vec<String> {
    let mut picks: Vec<PathBuf> = out.split(|b| *b == 0).filter(|p| !p.is_empty()).map(|p| OsStr::from_bytes(p).into()).collect();
    if what == "SaveFiles" && let Some(dir) = picks.pop() {
        for f in get::<Vec<Vec<u8>>>(o, "files").unwrap_or_default().into_iter().map(path) {
            let Some(name) = f.file_name().map(Path::new) else { continue };
            let (stem, end) = (name.file_stem().unwrap_or_default().to_string_lossy(), name.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default());
            let free = |p: &PathBuf| p.symlink_metadata().is_err() && !picks.contains(p);
            let to = std::iter::once(dir.join(name)).chain((2..).map(|n| dir.join(format!("{stem} {n}{end}")))).find(free);
            picks.extend(to);
        }
    }
    picks.iter().map(|p| address(p.as_os_str().as_bytes())).collect()
}
fn address(path: &[u8]) -> String {
    let encode = |b: &u8| if b.is_ascii_alphanumeric() || b"/-._~".contains(b) { (*b as char).to_string() } else { format!("%{b:02X}") };
    format!("file://{}", path.iter().map(encode).collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(v: Vec<(&str, Value<'static>)>) -> Options {
        v.into_iter().map(|(k, v)| (k.into(), v.try_into().unwrap())).collect()
    }
    #[test]
    fn asks_what_the_app_asked() {
        let o = options(vec![
            ("multiple", true.into()),
            ("accept_label", "_Attach".into()),
            ("current_folder", b"/usr\0".to_vec().into()),
            ("filters", vec![("Pictures", vec![(1u32, "image/png"), (0u32, "*.jpg")])].into()),
        ]);
        let q: Vec<String> = question("OpenFile", "Attach", &o).into_iter().map(|s| s.into_string().unwrap()).collect();
        assert_eq!(q, ["--pick", "many", "--title", "Attach", "--button", "Attach", "--name", "", "--suit", "image/png *.jpg", "/usr"]);
        let o = options(vec![("current_name", "a b.txt".into())]);
        assert_eq!(question("SaveFile", "", &o)[1..8].iter().filter(|s| !s.is_empty()).last().unwrap(), "a b.txt");
    }
    #[test]
    fn shares_only_what_was_listed() {
        assert_eq!((picks(b"2\n0\n9\nx\n", 3, true), picks(b"2\n0\n", 3, false), picks(b"", 3, true)), (vec![2, 0], vec![2], vec![]));
    }
    #[test]
    fn remembers_only_what_is_still_there() {
        let names = ["screen DP-1".to_string(), "window a".into(), "window b".into()];
        assert_eq!((same("window b\nscreen DP-1", &names), same("window a\nwindow gone", &names), same("", &names)), (Some(vec![2, 0]), None, None));
        let back = |who: &'static str| last_time(&options(vec![("restore_data", Value::from((who, KEPT.1, Value::from("window a"))))]));
        assert_eq!((back(KEPT.0).as_deref(), back("GNOME"), last_time(&options(vec![]))), (Some("window a"), None, None));
    }
    #[test]
    fn answers_with_addresses() {
        assert_eq!(answer("OpenFile", "/a b\0/é\0".as_bytes(), &Options::new()), ["file:///a%20b", "file:///%C3%A9"]);
        let o = options(vec![("files", vec![b"passwd\0".to_vec(), b"new.txt\0".to_vec(), b"new.txt\0".to_vec()].into())]);
        assert_eq!(answer("SaveFiles", b"/etc\0", &o), ["file:///etc/passwd%202", "file:///etc/new.txt", "file:///etc/new%202.txt"]);
    }
}
