//! When an app wants to open or save a file, Fable Files asks for it. The desktop portal calls this over D-Bus.
#[path = "../window.rs"]
mod window;

use std::{
    collections::HashMap,
    ffi::OsStr,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

type Options = HashMap<String, OwnedValue>;

fn main() -> zbus::Result<()> {
    let bus = zbus::blocking::Connection::session()?;
    let messages = zbus::blocking::MessageIterator::from(&bus);
    bus.request_name("org.freedesktop.impl.portal.desktop.fable")?;
    let open: Arc<window::Open> = Default::default();
    for m in messages {
        let m = m?;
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
            // The app has gone, or does not want to know any more.
            "Close" => {
                window::stop(&open, h.path().map_or("", |p| p.as_str()));
                bus.reply(&h, &())?;
            }
            _ => bus.reply_error(&h, "org.freedesktop.DBus.Error.UnknownMethod", &"")?,
        }
    }
    Ok(())
}

fn get<T: TryFrom<OwnedValue>>(o: &Options, key: &str) -> Option<T> {
    o.get(key)?.try_clone().ok()?.try_into().ok()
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
    let encode = |b: &u8| if b.is_ascii_alphanumeric() || b"/-._~".contains(b) { (*b as char).to_string() } else { format!("%{b:02X}") };
    picks.iter().map(|p| format!("file://{}", p.as_os_str().as_bytes().iter().map(encode).collect::<String>())).collect()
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
    fn answers_with_addresses() {
        assert_eq!(answer("OpenFile", "/a b\0/é\0".as_bytes(), &Options::new()), ["file:///a%20b", "file:///%C3%A9"]);
        let o = options(vec![("files", vec![b"passwd\0".to_vec(), b"new.txt\0".to_vec(), b"new.txt\0".to_vec()].into())]);
        assert_eq!(answer("SaveFiles", b"/etc\0", &o), ["file:///etc/passwd%202", "file:///etc/new.txt", "file:///etc/new%202.txt"]);
    }
}
