//! The wallet of Fable OS: programs keep their passwords and keys here, through the Secret Service that all Linux desktops share.
//! `fable-wallet` opens it with the login password and leaves it running. When it cannot do its work it ends, and another wallet may serve.
#[path = "hand.rs"]
mod hand;
mod kde;
mod store;
mod wire;

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::UnixListener,
    path::PathBuf,
    process::{Command, Stdio, exit},
    sync::{Arc, Mutex, atomic::{AtomicU64, Ordering::Relaxed}},
    time::{Duration, Instant, SystemTime},
};
use store::{Attributes, Item, Store};
use zbus::{
    ObjectServer, blocking, fdo, interface,
    object_server::SignalEmitter,
    zvariant::{self, ObjectPath, OwnedObjectPath, OwnedValue, Value},
};
use zeroize::Zeroizing;

const NAME: &str = "org.freedesktop.secrets";
const PORTAL: &str = "org.freedesktop.impl.portal.desktop.fablewallet";
const ROOT: &str = "/org/freedesktop/secrets";
const LOGIN: &str = "/org/freedesktop/secrets/collection/login";
const DEFAULT: &str = "/org/freedesktop/secrets/aliases/default";

type Packed = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);
type Paths = Vec<OwnedObjectPath>;

pub fn data() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME").filter(|d| !d.is_empty()).map_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"), PathBuf::from)
}
pub fn portal(app: &str) -> Attributes {
    Attributes::from([("xdg:schema".into(), "org.fableos.Portal".into()), ("app_id".into(), app.into())])
}
fn path(s: impl Into<String>) -> OwnedObjectPath {
    ObjectPath::try_from(s.into()).expect("our own names are fine").into()
}
fn item_path(id: u64) -> OwnedObjectPath {
    path(format!("{LOGIN}/{id}"))
}
fn none() -> OwnedObjectPath {
    path("/")
}
fn id_of(p: &str) -> Option<u64> {
    p.strip_prefix(LOGIN)?.strip_prefix('/')?.parse().ok()
}
fn now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
fn failed(e: impl std::fmt::Display) -> fdo::Error {
    fdo::Error::Failed(e.to_string())
}

#[derive(zbus::DBusError, Debug)]
#[zbus(prefix = "org.freedesktop.Secret.Error")]
enum Error {
    #[zbus(error)]
    ZBus(zbus::Error),
    IsLocked(String),
    NoSession(String),
    NoSuchObject(String),
}

struct Wallet {
    store: Mutex<Store>,
    sessions: Mutex<HashMap<String, wire::Key>>,
    next: AtomicU64,
    /// The login password, when it did not open the wallet because it has been changed.
    newer: Mutex<Option<Zeroizing<Vec<u8>>>>,
    /// One password window at a time.
    asking: Mutex<()>,
}
type W = Arc<Wallet>;

impl Wallet {
    fn pack(&self, session: &str, i: &Item) -> Result<Packed, Error> {
        let sessions = self.sessions.lock().unwrap();
        let key = sessions.get(session).ok_or_else(|| Error::NoSession(session.into()))?;
        let (iv, secret) = wire::pack(key, &i.secret);
        Ok((path(session), iv, secret, i.kind.clone()))
    }
    fn unpack(&self, p: &Packed) -> Result<Vec<u8>, Error> {
        let sessions = self.sessions.lock().unwrap();
        let key = sessions.get(p.0.as_str()).ok_or_else(|| Error::NoSession(p.0.to_string()))?;
        wire::unpack(key, &p.1, &p.2).ok_or_else(|| Error::ZBus(failed("the secret did not arrive whole").into()))
    }
    fn locked(&self) -> bool {
        self.store.lock().unwrap().locked()
    }

    /// Asks the person until the wallet is open. False: they do not want to.
    fn open(&self, who: &str) -> bool {
        let _turn = self.asking.lock().unwrap();
        if !self.locked() {
            return true;
        }
        let changed = self.newer.lock().unwrap().is_some();
        let new = !self.store.lock().unwrap().exists();
        let text = match (new, changed) {
            (true, _) => format!("{who} wants to keep a password for you. Type your login password, so your wallet opens when you log in."),
            (_, true) => "Your login password has changed. Type the old one once, to open your wallet.".into(),
            _ => format!("{who} needs your wallet. Type your login password to open it."),
        };
        ask(&text, |p| {
            let mut s = self.store.lock().unwrap();
            match s.unlock(p) {
                Ok(true) => {
                    if let Some(n) = self.newer.lock().unwrap().take() {
                        let _ = s.change(&n).inspect_err(|e| eprintln!("fable-wallet: {e}"));
                    }
                    Ok(true)
                }
                other => other,
            }
        })
    }
}

/// Our password window speaks with whatever checks the password over a socket; here that is this program.
fn ask(text: &str, mut check: impl FnMut(&[u8]) -> std::io::Result<bool>) -> bool {
    let run = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default());
    let mut b = [0; 16];
    getrandom::fill(&mut b).expect("the system gives no random numbers");
    let cookie: String = b.iter().map(|b| format!("{b:02x}")).collect();
    let at = run.join(format!("fable-wallet-{cookie}"));
    let Ok(door) = UnixListener::bind(&at) else { return false };
    let window = std::env::var("FABLE_WALLET_WINDOW").unwrap_or("/usr/lib/fable-os/fable-polkit".into());
    let question = serde_json::json!({"action": "Fable Wallet", "text": text, "cookie": cookie, "users": [unsafe { libc::getuid() }]}).to_string();
    let child = Command::new(&window).arg("ask").env("FABLE_POLKIT_HELPER", &at).stdin(Stdio::piped()).stdout(Stdio::null()).spawn();
    let mut open = false;
    if let Ok(mut child) = child {
        let _ = child.stdin.take().map(|mut i| i.write_all(question.as_bytes()));
        let _ = door.set_nonblocking(true);
        while !open && matches!(child.try_wait(), Ok(None)) {
            let Ok((mut s, _)) = door.accept() else {
                std::thread::sleep(Duration::from_millis(30));
                continue;
            };
            let _ = s.set_nonblocking(false);
            let Ok(read) = s.try_clone() else { continue };
            let mut read = BufReader::new(read);
            let mut line = || {
                let mut l = Zeroizing::new(Vec::with_capacity(1024));
                read.by_ref().take(1000).read_until(b'\n', &mut l).ok()?;
                (l.pop() == Some(b'\n')).then_some(l)
            };
            // The person's name, then the word that only our window knows.
            if line().is_none() || line().is_none_or(|l| *l != cookie.as_bytes()) || s.write_all(b"PAM_PROMPT_ECHO_OFF Password:\n").is_err() {
                continue;
            }
            let Some(password) = line() else { continue };
            let say = match check(&password) {
                Ok(yes) => {
                    open = yes;
                    if yes { "SUCCESS\n".into() } else { "FAILURE\n".into() }
                }
                Err(e) => format!("PAM_ERROR_MSG {e}\nFAILURE\n"),
            };
            let _ = s.write_all(say.as_bytes());
        }
        let _ = child.wait();
    }
    let _ = std::fs::remove_file(&at);
    open
}

/// The program behind a call, for the question.
async fn caller(bus: &zbus::Connection, h: &zbus::message::Header<'_>) -> String {
    let pid = async {
        let sender = h.sender()?.to_owned();
        fdo::DBusProxy::new(bus).await.ok()?.get_connection_unix_process_id(sender.into()).await.ok()
    }
    .await;
    let name = pid.and_then(|p| std::fs::read_to_string(format!("/proc/{p}/comm")).ok()).unwrap_or_default();
    let name = name.trim();
    let mut c = name.chars();
    c.next().map_or("A program".into(), |f| f.to_uppercase().chain(c).collect())
}

/// Runs something slow beside the bus, so other programs need not wait for a person.
async fn aside<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (to, from) = async_channel::bounded(1);
    std::thread::spawn(move || to.send_blocking(f()));
    from.recv().await.ok()
}

/// Shows an item on the bus, or takes it off.
async fn show(server: &ObjectServer, w: &W, id: u64) -> zbus::Result<bool> {
    server.at(item_path(id), ItemFace { w: w.clone(), id }).await
}
async fn changed(bus: &zbus::Connection, what: &str, id: u64) -> zbus::Result<()> {
    for at in [LOGIN, DEFAULT] {
        bus.emit_signal(None::<()>, at, "org.freedesktop.Secret.Collection", what, &item_path(id)).await?
    }
    Ok(())
}
/// Tells programs that keep a picture of the wallet that it is open now, or closed.
async fn told(bus: &zbus::Connection, w: &W) -> zbus::Result<()> {
    let news = HashMap::from([("Locked", Value::from(w.locked()))]);
    let ids = w.store.lock().unwrap().ids();
    let all = [LOGIN, DEFAULT].map(|p| (path(p), "org.freedesktop.Secret.Collection")).into_iter().chain(ids.into_iter().map(|i| (item_path(i), "org.freedesktop.Secret.Item")));
    for (at, face) in all {
        bus.emit_signal(None::<()>, &at, "org.freedesktop.DBus.Properties", "PropertiesChanged", &(face, &news, Vec::<&str>::new())).await?
    }
    bus.emit_signal(None::<()>, ROOT, "org.freedesktop.Secret.Service", "CollectionChanged", &path(LOGIN)).await
}

struct Service(W);

#[interface(name = "org.freedesktop.Secret.Service")]
impl Service {
    async fn open_session(&self, algorithm: &str, input: Value<'_>, #[zbus(object_server)] server: &ObjectServer) -> fdo::Result<(OwnedValue, OwnedObjectPath)> {
        let (out, key) = match algorithm {
            "plain" => (Value::from(""), None),
            wire::DH => {
                let theirs: Vec<u8> = input.try_into().map_err(|_| fdo::Error::InvalidArgs("a number was expected".into()))?;
                let (mine, key) = wire::agree(&theirs).ok_or_else(|| fdo::Error::InvalidArgs("not a safe number".into()))?;
                (Value::from(mine), key)
            }
            _ => return Err(fdo::Error::NotSupported(format!("unknown algorithm {algorithm}"))),
        };
        // shortcut: a program that never closes its session leaves 16 bytes behind, clean up when it leaves the bus if that ever adds up
        let at = format!("{ROOT}/session/{}", self.0.next.fetch_add(1, Relaxed));
        self.0.sessions.lock().unwrap().insert(at.clone(), key);
        server.at(path(at.clone()), Session(self.0.clone(), at.clone())).await?;
        Ok((out.try_to_owned().map_err(failed)?, path(at)))
    }
    /// There is one collection; whoever asks for another one gets it.
    fn create_collection(&self, _properties: HashMap<String, OwnedValue>, _alias: &str) -> (OwnedObjectPath, OwnedObjectPath) {
        (path(LOGIN), none())
    }
    fn search_items(&self, attributes: Attributes) -> (Paths, Paths) {
        let s = self.0.store.lock().unwrap();
        let found = s.search(&attributes).into_iter().map(item_path).collect();
        if s.locked() { (vec![], found) } else { (found, vec![]) }
    }
    async fn unlock(&self, objects: Paths, #[zbus(object_server)] server: &ObjectServer, #[zbus(header)] h: zbus::message::Header<'_>, #[zbus(connection)] bus: &zbus::Connection) -> fdo::Result<(Paths, OwnedObjectPath)> {
        if !self.0.locked() || objects.is_empty() {
            return Ok((objects, none()));
        }
        let at = path(format!("{ROOT}/prompt/{}", self.0.next.fetch_add(1, Relaxed)));
        server.at(&at, Prompt { w: self.0.clone(), at: at.clone(), objects, who: caller(bus, &h).await }).await?;
        Ok((vec![], at))
    }
    async fn lock(&self, objects: Paths, #[zbus(connection)] bus: &zbus::Connection) -> fdo::Result<(Paths, OwnedObjectPath)> {
        self.0.store.lock().unwrap().lock();
        told(bus, &self.0).await?;
        Ok((objects, none()))
    }
    fn get_secrets(&self, items: Paths, session: OwnedObjectPath) -> Result<HashMap<OwnedObjectPath, Packed>, Error> {
        let s = self.0.store.lock().unwrap();
        if s.locked() {
            return Err(Error::IsLocked("the wallet is locked".into()));
        }
        items.into_iter().filter_map(|p| s.items().iter().find(|i| Some(i.id) == id_of(&p)).map(|i| (p, i))).map(|(p, i)| Ok((p, self.0.pack(&session, i)?))).collect()
    }
    fn read_alias(&self, name: &str) -> OwnedObjectPath {
        if ["default", "login"].contains(&name) { path(LOGIN) } else { none() }
    }
    fn set_alias(&self, _name: &str, _collection: OwnedObjectPath) {}
    #[zbus(property)]
    fn collections(&self) -> Paths {
        vec![path(LOGIN)]
    }
    #[zbus(signal)]
    async fn collection_created(e: &SignalEmitter<'_>, collection: OwnedObjectPath) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn collection_deleted(e: &SignalEmitter<'_>, collection: OwnedObjectPath) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn collection_changed(e: &SignalEmitter<'_>, collection: OwnedObjectPath) -> zbus::Result<()>;
}

struct Session(W, String);
#[interface(name = "org.freedesktop.Secret.Session")]
impl Session {
    async fn close(&self, #[zbus(object_server)] server: &ObjectServer) -> fdo::Result<()> {
        self.0.sessions.lock().unwrap().remove(&self.1);
        let (server, at) = (server.clone(), self.1.clone());
        // Not before this answer is out.
        std::thread::spawn(move || zbus::block_on(async move { drop(server.remove::<Session, _>(at.as_str()).await) }));
        Ok(())
    }
}

struct Collection(W);
#[interface(name = "org.freedesktop.Secret.Collection")]
impl Collection {
    fn delete(&self) -> fdo::Result<OwnedObjectPath> {
        Err(fdo::Error::NotSupported("Programs cannot delete the whole wallet".into()))
    }
    fn search_items(&self, attributes: Attributes) -> Paths {
        self.0.store.lock().unwrap().search(&attributes).into_iter().map(item_path).collect()
    }
    async fn create_item(&self, properties: HashMap<String, OwnedValue>, secret: Packed, replace: bool, #[zbus(object_server)] server: &ObjectServer, #[zbus(connection)] bus: &zbus::Connection) -> Result<(OwnedObjectPath, OwnedObjectPath), Error> {
        let get = |k: &str| properties.get(&format!("org.freedesktop.Secret.Item.{k}")).and_then(|v| v.try_clone().ok());
        let label = get("Label").and_then(|v| String::try_from(v).ok()).unwrap_or_default();
        let attributes: Attributes = get("Attributes").and_then(|v| HashMap::<String, String>::try_from(v).ok()).unwrap_or_default().into_iter().collect();
        if self.0.locked() {
            return Err(Error::IsLocked("the wallet is locked".into()));
        }
        let bytes = self.0.unpack(&secret)?;
        let (id, new) = put(&self.0, label, attributes, bytes, secret.3, replace).map_err(|e| Error::ZBus(failed(e).into()))?;
        if new {
            show(server, &self.0, id).await?;
        }
        changed(bus, if new { "ItemCreated" } else { "ItemChanged" }, id).await?;
        Ok((item_path(id), none()))
    }
    #[zbus(property)]
    fn items(&self) -> Paths {
        self.0.store.lock().unwrap().ids().into_iter().map(item_path).collect()
    }
    #[zbus(property)]
    fn label(&self) -> &str {
        "Login"
    }
    #[zbus(property)]
    fn locked(&self) -> bool {
        self.0.locked()
    }
    #[zbus(property)]
    fn created(&self) -> u64 {
        0
    }
    #[zbus(property)]
    fn modified(&self) -> u64 {
        self.0.store.lock().unwrap().items().iter().map(|i| i.modified).max().unwrap_or(0)
    }
    #[zbus(signal)]
    async fn item_created(e: &SignalEmitter<'_>, item: OwnedObjectPath) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn item_deleted(e: &SignalEmitter<'_>, item: OwnedObjectPath) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn item_changed(e: &SignalEmitter<'_>, item: OwnedObjectPath) -> zbus::Result<()>;
}

/// Keeps a secret. The number of its item, and whether that is a new one.
fn put(w: &W, label: String, attributes: Attributes, secret: Vec<u8>, kind: String, replace: bool) -> std::io::Result<(u64, bool)> {
    w.store.lock().unwrap().edit(|items| {
        let same = |i: &&mut Item| i.attributes.len() == attributes.len() && store::fits(&i.attributes, &attributes);
        if let Some(i) = items.iter_mut().find(same).filter(|_| replace) {
            (i.label, i.secret, i.kind, i.modified) = (label, secret, kind, now());
            return (i.id, false);
        }
        let id = items.iter().map(|i| i.id).max().unwrap_or(0) + 1;
        items.push(Item { id, label, attributes, secret, kind, created: now(), modified: now() });
        (id, true)
    })
}

struct ItemFace {
    w: W,
    id: u64,
}
impl ItemFace {
    fn with<T>(&self, f: impl FnOnce(&Item) -> T) -> Option<T> {
        self.w.store.lock().unwrap().items().iter().find(|i| i.id == self.id).map(f)
    }
    fn edit(&self, f: impl FnOnce(&mut Item)) -> std::io::Result<()> {
        let id = self.id;
        self.w.store.lock().unwrap().edit(|all| {
            if let Some(i) = all.iter_mut().find(|i| i.id == id) {
                f(i);
                i.modified = now()
            }
        })
    }
}
#[interface(name = "org.freedesktop.Secret.Item")]
impl ItemFace {
    async fn delete(&self, #[zbus(connection)] bus: &zbus::Connection) -> Result<OwnedObjectPath, Error> {
        if self.w.locked() {
            return Err(Error::IsLocked("the wallet is locked".into()));
        }
        let id = self.id;
        self.w.store.lock().unwrap().edit(|all| all.retain(|i| i.id != id)).map_err(|e| Error::ZBus(failed(e).into()))?;
        changed(bus, "ItemDeleted", id).await?;
        let server = bus.object_server().clone();
        std::thread::spawn(move || zbus::block_on(async move { drop(server.remove::<ItemFace, _>(item_path(id)).await) }));
        Ok(none())
    }
    fn get_secret(&self, session: OwnedObjectPath) -> Result<(Packed,), Error> {
        if self.w.locked() {
            return Err(Error::IsLocked("the wallet is locked".into()));
        }
        let packed = self.with(|i| self.w.pack(&session, i)).ok_or_else(|| Error::NoSuchObject("it is gone".into()))??;
        Ok((packed,))
    }
    fn set_secret(&self, secret: Packed) -> Result<(), Error> {
        if self.w.locked() {
            return Err(Error::IsLocked("the wallet is locked".into()));
        }
        let bytes = self.w.unpack(&secret)?;
        self.edit(|i| (i.secret, i.kind) = (bytes, secret.3)).map_err(|e| Error::ZBus(failed(e).into()))
    }
    #[zbus(property)]
    fn locked(&self) -> bool {
        self.w.locked()
    }
    #[zbus(property)]
    fn attributes(&self) -> HashMap<String, String> {
        self.with(|i| i.attributes.clone().into_iter().collect()).unwrap_or_default()
    }
    #[zbus(property)]
    fn set_attributes(&self, a: HashMap<String, String>) -> zbus::Result<()> {
        self.edit(|i| i.attributes = a.into_iter().collect()).map_err(|e| failed(e).into())
    }
    #[zbus(property)]
    fn label(&self) -> String {
        self.with(|i| i.label.clone()).unwrap_or_default()
    }
    #[zbus(property)]
    fn set_label(&self, l: String) -> zbus::Result<()> {
        self.edit(|i| i.label = l).map_err(|e| failed(e).into())
    }
    #[zbus(property)]
    fn created(&self) -> u64 {
        self.with(|i| i.created).unwrap_or(0)
    }
    #[zbus(property)]
    fn modified(&self) -> u64 {
        self.with(|i| i.modified).unwrap_or(0)
    }
}

struct Prompt {
    w: W,
    at: OwnedObjectPath,
    objects: Paths,
    who: String,
}
#[interface(name = "org.freedesktop.Secret.Prompt")]
impl Prompt {
    fn prompt(&self, _window: &str, #[zbus(connection)] bus: &zbus::Connection) {
        let (w, at, objects, who, bus) = (self.w.clone(), self.at.clone(), self.objects.clone(), self.who.clone(), bus.clone());
        std::thread::spawn(move || {
            let open = w.open(&who);
            zbus::block_on(async {
                if open {
                    let _ = told(&bus, &w).await;
                }
                let done = Value::from(if open { objects } else { vec![] });
                let _ = bus.emit_signal(None::<()>, &at, "org.freedesktop.Secret.Prompt", "Completed", &(!open, done)).await;
                let _ = bus.object_server().remove::<Prompt, _>(&at).await;
            })
        });
    }
    fn dismiss(&self) {}
    #[zbus(signal)]
    async fn completed(e: &SignalEmitter<'_>, dismissed: bool, result: Value<'_>) -> zbus::Result<()>;
}

/// One secret for every sandboxed app, which it makes its own keys from.
struct Portal(W);
#[interface(name = "org.freedesktop.impl.portal.Secret")]
impl Portal {
    async fn retrieve_secret(&self, _handle: OwnedObjectPath, app_id: String, fd: zvariant::OwnedFd, _options: HashMap<String, OwnedValue>, #[zbus(object_server)] server: &ObjectServer) -> fdo::Result<(u32, HashMap<String, OwnedValue>)> {
        let w = self.0.clone();
        let who = if app_id.is_empty() { "A program".into() } else { app_id.clone() };
        let done = aside(move || {
            if !w.open(&who) {
                return Ok(None);
            }
            let wanted = portal(&app_id);
            let has = {
                let s = w.store.lock().unwrap();
                s.items().iter().find(|i| i.attributes == wanted).map(|i| Zeroizing::new(i.secret.clone()))
            };
            let (secret, new) = match has {
                Some(s) => (s, None),
                None => {
                    let mut b = Zeroizing::new(vec![0; 64]);
                    getrandom::fill(&mut b).map_err(|e| e.to_string())?;
                    let (id, _) = put(&w, format!("Key of {app_id}"), wanted, b.to_vec(), "application/octet-stream".into(), true).map_err(|e| e.to_string())?;
                    (b, Some(id))
                }
            };
            let fd: std::os::fd::OwnedFd = fd.into();
            std::fs::File::from(fd).write_all(&secret).map_err(|e| e.to_string())?;
            Ok::<_, String>(Some(new))
        })
        .await;
        match done {
            Some(Ok(Some(new))) => {
                if let Some(id) = new {
                    show(server, &self.0, id).await?;
                }
                Ok((0, HashMap::new()))
            }
            Some(Ok(None)) => Ok((1, HashMap::new())),
            Some(Err(e)) => Err(failed(e)),
            None => Err(failed("it stopped")),
        }
    }
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        1
    }
}

/// Copies KDE's wallet once. Only then may this one take its place.
fn import(store: &mut Store) -> Result<usize, String> {
    // Gives KDE's wallet the login password.
    let _ = Command::new("/usr/lib/pam_kwallet_init").stdin(Stdio::null()).stdout(Stdio::null()).status();
    let new = kde::read(Duration::from_secs(12))?;
    let n = new.len();
    store
        .edit(|items| {
            for mut i in new {
                items.retain(|o| o.attributes != i.attributes || i.attributes.is_empty());
                i.id = items.iter().map(|i| i.id).max().unwrap_or(0) + 1;
                items.push(i)
            }
        })
        .and_then(|_| store.mark_imported())
        .map_err(|e| e.to_string())?;
    Ok(n)
}

/// KDE's service holds the name in the login that copies it. It comes back under its other name when a KDE program needs it.
fn make_room(bus: &blocking::Connection) -> Result<(), String> {
    let dbus = blocking::fdo::DBusProxy::new(bus).map_err(|e| e.to_string())?;
    let end = Instant::now() + Duration::from_secs(4);
    while let Ok(pid) = dbus.get_connection_unix_process_id(NAME.try_into().expect("a bus name")) {
        let who = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
        if who.trim() != "ksecretd" || Instant::now() > end {
            return Err(format!("{} is the wallet already", who.trim()));
        }
        unsafe { libc::kill(pid as i32, libc::SIGTERM) };
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn serve() -> Result<(), String> {
    // Other programs cannot read this one's memory, and a crash does not write it to disk.
    unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0) };
    let mut store = Store::load(&data().join("fable-os/wallet")).map_err(|e| e.to_string())?;
    let mut newer = None;
    if let Some(p) = hand::take()
        && !store.unlock(&p).map_err(|e| e.to_string())?
    {
        newer = Some(p)
    }
    if kde::there() && !store.imported() {
        if store.locked() {
            return Err("KDE's wallet stays in use until this one can be opened with the login password".into());
        }
        eprintln!("fable-wallet: copied {} entries of KDE's wallet", import(&mut store)?);
    }
    let ids = store.ids();
    let w: W = Arc::new(Wallet { store: Mutex::new(store), sessions: Default::default(), next: AtomicU64::new(1), newer: Mutex::new(newer), asking: Mutex::new(()) });
    let no = |e: zbus::Error| e.to_string();
    let bus = blocking::Connection::session().map_err(no)?;
    make_room(&bus)?;
    let server = bus.object_server();
    server.at(ROOT, Service(w.clone())).map_err(no)?;
    server.at(LOGIN, Collection(w.clone())).map_err(no)?;
    server.at(DEFAULT, Collection(w.clone())).map_err(no)?;
    server.at("/org/freedesktop/portal/desktop", Portal(w.clone())).map_err(no)?;
    for id in ids {
        server.at(item_path(id), ItemFace { w: w.clone(), id }).map_err(no)?;
    }
    for name in [NAME, PORTAL] {
        bus.request_name(name).map_err(no)?
    }
    // Whoever started us waits for this word, and may be gone afterwards.
    let _ = writeln!(std::io::stdout(), "ready");
    if kde::there() {
        let _ = Command::new("/usr/lib/pam_kwallet_init").stdin(Stdio::null()).stdout(Stdio::null()).status();
    }
    // The wallet ends with the login it belongs to.
    for m in blocking::MessageIterator::from(&bus) {
        if m.is_err() { break }
    }
    Ok(())
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        // Comes back once the wallet can be used, or with a failure when it cannot.
        None => {
            let me = Command::new(std::env::current_exe().unwrap_or("fable-wallet".into())).arg("serve").stdin(Stdio::null()).stdout(Stdio::piped()).spawn();
            let mut word = [0; 5];
            let ready = me.ok().and_then(|c| c.stdout).is_some_and(|mut o| o.read_exact(&mut word).is_ok() && &word == b"ready");
            exit(!ready as i32)
        }
        Some("serve") => {
            if let Err(e) = serve() {
                eprintln!("fable-wallet: {e}");
                exit(1)
            }
        }
        Some(_) => {
            eprintln!("usage: fable-wallet");
            exit(2)
        }
    }
}
