//! Everything known about this computer and the devices around it.
use crate::{packet::{self, VERSION, now, write}, tls::{self, Keys, other}};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs, io::{self, Write},
    net::IpAddr,
    os::unix::{fs::OpenOptionsExt, net::UnixStream},
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, atomic::{AtomicBool, AtomicU16, Ordering}},
};

/// What a phone may send here, and what this computer sends. Phones only offer what both sides know.
const TAKES: [&str; 9] = ["battery", "clipboard", "clipboard.connect", "notification", "ping", "share.request", "share.request.update", "telephony", "mpris.request"];
const GIVES: [&str; 11] = ["battery", "clipboard", "clipboard.connect", "notification.request", "notification.reply", "notification.action", "ping", "share.request", "share.request.update", "mpris", "findmyphone.request"];

#[derive(Serialize, Deserialize, Clone)]
pub struct Paired {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub cert: Vec<u8>,
    /// Where it was last; asking there first is faster than calling into the whole network.
    pub ip: Option<IpAddr>,
}

#[derive(Serialize, Deserialize)]
struct Me {
    id: String,
    key: Vec<u8>,
    cert: Vec<u8>,
    paired: Vec<Paired>,
}

pub struct Link {
    out: Mutex<Vec<u8>>,
    wake: UnixStream,
    pub ip: IpAddr,
    pub cert: Vec<u8>,
    pub closed: AtomicBool,
}

impl Link {
    pub fn new(ip: IpAddr, cert: Vec<u8>) -> io::Result<(Arc<Self>, UnixStream)> {
        let (wake, woken) = UnixStream::pair()?;
        wake.set_nonblocking(true)?;
        woken.set_nonblocking(true)?;
        Ok((Arc::new(Self { out: Default::default(), wake, ip, cert, closed: false.into() }), woken))
    }
    pub fn send(&self, kind: &str, body: Value, load: Option<(u16, u64)>) {
        self.out.lock().unwrap().extend(write(kind, body, load));
        let _ = (&self.wake).write(&[1]);
    }
    pub fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
        let _ = (&self.wake).write(&[1]);
    }
    pub fn take(&self) -> Vec<u8> {
        std::mem::take(&mut self.out.lock().unwrap())
    }
}

/// How far pairing is. The numbers are the time in the request, for the code, and when it runs out.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pair {
    No,
    Asked(i64, i64),
    AsksUs(i64, i64),
    Yes,
}

pub struct Device {
    pub name: String,
    pub kind: String,
    pub pair: Pair,
    pub link: Option<Arc<Link>>,
    pub takes: Vec<String>,
    pub battery: Option<(i64, bool)>,
    /// What the window says about it.
    pub says: String,
    pub stop: Arc<AtomicBool>,
    pub sending: bool,
}

pub struct Hub {
    pub keys: Keys,
    pub id: String,
    pub cert: Vec<u8>,
    pub port: AtomicU16,
    me: Mutex<Me>,
    devices: Mutex<BTreeMap<String, Device>>,
    changes: Mutex<u64>,
    changed: Condvar,
}

static HUB: OnceLock<Hub> = OnceLock::new();
pub fn hub() -> &'static Hub {
    HUB.get().expect("started")
}

pub fn file() -> PathBuf {
    let home = || PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home().join(".config"), PathBuf::from).join("fable-os/connekt.json")
}

fn save(me: &Me) -> io::Result<()> {
    let (at, new) = (file(), file().with_extension("new"));
    fs::create_dir_all(at.parent().unwrap())?;
    let _ = fs::remove_file(&new);
    let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
    f.write_all(&serde_json::to_vec(me)?)?;
    f.sync_all()?;
    fs::rename(new, at)
}

pub fn start() -> io::Result<()> {
    let me = match fs::read(file()) {
        Ok(b) => serde_json::from_slice(&b)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let (id, key, cert) = tls::create()?;
            let me = Me { id, key, cert, paired: vec![] };
            save(&me)?;
            me
        }
        Err(e) => return Err(e),
    };
    let device = |p: &Paired| Device { name: p.name.clone(), kind: p.kind.clone(), pair: Pair::Yes, link: None, takes: vec![], battery: None, says: String::new(), stop: Default::default(), sending: false };
    let devices = me.paired.iter().map(|p| (p.id.clone(), device(p))).collect();
    let hub = Hub { keys: Keys::new(&me.key, &me.cert)?, id: me.id.clone(), cert: me.cert.clone(), port: 0.into(), me: me.into(), devices: Mutex::new(devices), changes: 0.into(), changed: Condvar::new() };
    HUB.set(hub).map_err(|_| other("started twice"))
}

impl Hub {
    pub fn devices(&self) -> MutexGuard<'_, BTreeMap<String, Device>> {
        self.devices.lock().unwrap()
    }
    pub fn paired(&self) -> Vec<Paired> {
        self.me.lock().unwrap().paired.clone()
    }
    pub fn pinned(&self, id: &str) -> Option<Vec<u8>> {
        self.me.lock().unwrap().paired.iter().find(|p| p.id == id).map(|p| p.cert.clone())
    }
    /// Remembers a device, or with `None` forgets it.
    pub fn remember(&self, id: &str, new: Option<Paired>) -> io::Result<()> {
        let mut me = self.me.lock().unwrap();
        me.paired.retain(|p| p.id != id);
        me.paired.extend(new);
        save(&me)
    }
    pub fn link(&self, id: &str) -> Option<Arc<Link>> {
        self.devices().get(id)?.link.clone()
    }
    /// Links of the paired devices that understand this.
    pub fn friends(&self, takes: &str) -> Vec<(String, Arc<Link>)> {
        let takes = format!("kdeconnect.{takes}");
        self.devices().iter().filter(|(_, d)| d.pair == Pair::Yes && d.takes.contains(&takes)).filter_map(|(id, d)| Some((id.clone(), d.link.clone()?))).collect()
    }
    /// Sends to a paired device, if it is there.
    pub fn send(&self, id: &str, kind: &str, body: Value) {
        let link = self.devices().get(id).filter(|d| d.pair == Pair::Yes).and_then(|d| d.link.clone());
        if let Some(l) = link {
            l.send(kind, body, None);
        }
    }
    pub fn say(&self, id: &str, words: impl Into<String>) {
        if let Some(d) = self.devices().get_mut(id) {
            d.says = words.into();
        }
        self.touch();
    }
    pub fn touch(&self) {
        *self.changes.lock().unwrap() += 1;
        self.changed.notify_all();
    }
    /// Waits until something is different from `seen`, at most a while.
    pub fn wait(&self, seen: u64) -> u64 {
        let c = self.changes.lock().unwrap();
        *self.changed.wait_timeout_while(c, std::time::Duration::from_secs(20), |c| *c == seen).unwrap().0
    }

    fn own_name() -> String {
        let name = fs::read_to_string("/etc/hostname").unwrap_or_default();
        Some(packet::clean_name(&name)).filter(|n| !n.is_empty()).unwrap_or("Fable OS".into())
    }
    /// The call into the network, readable for everyone in it.
    pub fn hello(&self) -> Vec<u8> {
        write("identity", json!({ "deviceId": self.id, "deviceName": Self::own_name(), "protocolVersion": VERSION, "tcpPort": self.port.load(Ordering::Relaxed) }), None)
    }
    pub fn hello_to(&self, id: &str) -> Vec<u8> {
        write("identity", json!({ "deviceId": self.id, "deviceName": Self::own_name(), "protocolVersion": VERSION, "targetDeviceId": id, "targetProtocolVersion": VERSION }), None)
    }
    pub fn full(&self) -> Vec<u8> {
        let all = |c: &[&str]| c.iter().map(|c| format!("kdeconnect.{c}")).collect::<Vec<_>>();
        let kind = if fs::read_dir("/sys/class/power_supply").is_ok_and(|d| d.flatten().any(|e| e.file_name().to_string_lossy().starts_with("BAT"))) { "laptop" } else { "desktop" };
        write("identity", json!({ "deviceId": self.id, "deviceName": Self::own_name(), "deviceType": kind, "protocolVersion": VERSION, "incomingCapabilities": all(&TAKES), "outgoingCapabilities": all(&GIVES) }), None)
    }

    /// One line for each device: id, name, kind, state, code, battery, charging, words; and an empty line.
    pub fn list(&self) -> String {
        let mut s = String::new();
        for (id, d) in self.devices().iter() {
            let code = match (d.pair, &d.link) {
                (Pair::Asked(t, _) | Pair::AsksUs(t, _), Some(l)) => tls::code(&self.cert, &l.cert, t).unwrap_or_default(),
                _ => String::new(),
            };
            let state = match d.pair {
                Pair::Yes if d.link.is_some() => "here",
                Pair::Yes => "away",
                Pair::No => "new",
                Pair::Asked(..) => "asked",
                Pair::AsksUs(..) => "asks",
            };
            let (charge, plug) = d.battery.filter(|_| d.link.is_some()).unwrap_or((-1, false));
            let says = d.says.replace(['\t', '\n'], " ");
            s += &format!("{id}\t{}\t{}\t{state}\t{code}\t{charge}\t{}\t{}\t{says}\n", d.name, d.kind, plug as u8, d.sending as u8);
        }
        s + "\n"
    }

    /// Pairing that nobody answered.
    pub fn expire(&self) {
        let late: Vec<_> = self.devices().iter_mut().filter(|(_, d)| matches!(d.pair, Pair::Asked(_, end) | Pair::AsksUs(_, end) if end < now())).map(|(id, d)| {
            d.pair = Pair::No;
            d.says = "Nobody answered in time".into();
            (id.clone(), d.link.clone())
        }).collect();
        for (id, link) in late {
            if let Some(l) = link {
                l.send("pair", json!({ "pair": false }), None);
            }
            crate::desk::pair_over(&id);
            self.touch();
        }
    }
}
