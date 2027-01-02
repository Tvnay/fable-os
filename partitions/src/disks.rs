//! The disks, what is on them, and the changes a person can make. UDisks does the work and asks for the password.
use std::collections::HashMap;
use zbus::{blocking::{Connection, Proxy}, zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value}};

/// What happened, or why not.
pub type Done = Result<String, String>;
pub const MB: u64 = 1 << 20;
const BUS: &str = "org.freedesktop.UDisks2";
/// What a new partition can hold: what the person reads, and its name for the tools.
pub const FORMATS: [(&str, &str); 5] = [("Every computer (exFAT)", "exfat"), ("Fable OS and Linux (ext4)", "ext4"), ("Fable OS and Linux (Btrfs)", "btrfs"), ("Windows (NTFS)", "ntfs"), ("Old devices, TVs and cars (FAT32)", "vfat")];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    /// Where UDisks keeps it. Empty for free space.
    pub path: String,
    pub name: String,
    pub fs: String,
    pub start: u64,
    pub size: u64,
    /// Free space right behind it.
    pub room: u64,
    /// Why it has to stay as it is.
    pub fixed: &'static str,
    pub mounted: bool,
    /// How much its files take. Only known while it is open.
    pub used: Option<u64>,
}
impl Part {
    pub fn free(&self) -> bool { self.path.is_empty() }
    /// What can get another size without losing files.
    pub fn bends(&self) -> bool { self.fs == "btrfs" && self.fixed == OURS || self.fixed.is_empty() && ["ext4", "btrfs", "ntfs"].contains(&self.fs.as_str()) }
    /// The smallest size worth trying: its files and some air, which a running system needs more of.
    pub fn least(&self) -> u64 { let u = self.used.unwrap_or(0); (u + u / 8 + if self.fixed == OURS { 4 << 30 } else { 256 * MB }).min(self.size) }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Disk {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub usb: bool,
    /// "gpt", "dos", or nothing when the whole disk is one piece.
    pub table: String,
    pub parts: Vec<Part>,
}
impl Disk {
    pub fn fixed(&self) -> bool { self.parts.iter().any(|p| !p.fixed.is_empty() && p.fixed != START) }
}
pub const START: &str = "Computers start from it";
/// Btrfs can change its size even then.
pub const OURS: &str = "Fable OS is using it";

type Objects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;
struct Seen<'a>(&'a str, &'a HashMap<String, HashMap<String, OwnedValue>>);
impl Seen<'_> {
    fn has(&self, face: &str) -> bool { self.1.contains_key(&format!("{BUS}.{face}")) }
    fn get(&self, face: &str, key: &str) -> Option<&OwnedValue> { self.1.get(&format!("{BUS}.{face}"))?.get(key) }
    fn text(&self, face: &str, key: &str) -> String { self.get(face, key).and_then(|v| <&str>::try_from(v).ok()).unwrap_or("").trim().into() }
    fn path(&self, face: &str, key: &str) -> String { self.get(face, key).and_then(|v| <&ObjectPath>::try_from(v).ok()).map_or(String::new(), |p| p.to_string()) }
    fn num(&self, face: &str, key: &str) -> u64 { self.get(face, key).and_then(|v| u64::try_from(v).ok()).unwrap_or(0) }
    fn yes(&self, face: &str, key: &str) -> bool { self.get(face, key).and_then(|v| bool::try_from(v).ok()).unwrap_or(false) }
    /// Paths come as bytes with a zero at the end.
    fn mounts(&self) -> Vec<String> {
        let all = self.get("Filesystem", "MountPoints").and_then(|v| Vec::<Vec<u8>>::try_from(v.try_clone().ok()?).ok()).unwrap_or_default();
        all.iter().map(|m| String::from_utf8_lossy(m).trim_end_matches('\0').into()).collect()
    }
    fn part(&self, opened: bool) -> Part {
        let (fs, usage, mounts) = (self.text("Block", "IdType"), self.text("Block", "IdUsage"), self.mounts());
        let kind = self.text("Partition", "Type").to_lowercase();
        let ours = |m: &String| ["/run/media/", "/media/", "/mnt"].iter().any(|d| m.starts_with(d));
        let fixed = if mounts.iter().any(|m| !ours(m)) || self.yes("Swapspace", "Active") { OURS }
            else if kind == "c12a7328-f81f-11d2-ba4b-00a0c93ec93b" || kind == "0xef" { START }
            else if opened { "It is unlocked right now" }
            else if usage == "raid" { "Belongs to a group of disks" }
            else if self.yes("Block", "ReadOnly") { "It cannot be written to" } else { "" };
        let name = [self.text("Block", "IdLabel"), self.text("Partition", "Name")].into_iter().find(|n| !n.is_empty());
        let name = name.unwrap_or_else(|| match (fs.as_str(), usage.as_str()) { _ if fixed == START || mounts.iter().any(|m| ["/boot", "/efi", "/boot/efi"].contains(&m.as_str())) => "Start partition", _ if mounts.iter().any(|m| m == "/") => "Fable OS", ("", _) => "Unknown contents", ("swap", _) => "Swap", (_, "crypto") => "Locked with a password", _ => "No name" }.into());
        Part { path: self.0.into(), name, fs, start: self.num("Partition", "Offset"), size: self.num("Partition", "Size").max(if self.has("Partition") { 0 } else { self.num("Block", "Size") }), room: 0, fixed, mounted: !mounts.is_empty(), used: mounts.first().and_then(|m| used(m)) }
    }
}

fn used(mount: &str) -> Option<u64> {
    let (path, mut s) = (std::ffi::CString::new(mount).ok()?, unsafe { std::mem::zeroed::<libc::statvfs>() });
    (unsafe { libc::statvfs(path.as_ptr(), &mut s) } == 0).then(|| (s.f_blocks - s.f_bfree) * s.f_frsize)
}

pub fn disks(bus: &Connection) -> Result<Vec<Disk>, String> {
    let p = Proxy::new(bus, BUS, "/org/freedesktop/UDisks2", "org.freedesktop.DBus.ObjectManager").map_err(why)?;
    let all: Objects = p.call("GetManagedObjects", &()).map_err(why)?;
    Ok(read(&all))
}
fn read(all: &Objects) -> Vec<Disk> {
    let seen: Vec<Seen> = all.iter().map(|(p, o)| Seen(p.as_str(), o)).filter(|s| s.has("Block") && s.num("Block", "Size") > 0).collect();
    let opened = |path: &str| seen.iter().any(|s| s.path("Block", "CryptoBackingDevice") == path);
    let mut out: Vec<Disk> = seen.iter().filter(|s| !s.has("Partition") && s.path("Block", "Drive").len() > 1).filter_map(|d| {
        let drive = d.path("Block", "Drive");
        let (_, o) = all.iter().find(|(p, _)| p.as_str() == drive)?;
        let drive = Seen(&drive, o);
        if drive.yes("Drive", "Optical") { return None }
        let name = [drive.text("Drive", "Vendor"), drive.text("Drive", "Model")].join(" ").trim().to_owned();
        // Any other kind, or half of one, only leaves starting over.
        let (size, table) = (d.num("Block", "Size"), Some(d.text("PartitionTable", "Type")).filter(|t| ["gpt", "dos"].contains(&t.as_str())).unwrap_or_default());
        let mut parts: Vec<Part> = seen.iter().filter(|p| p.path("Partition", "Table") == d.0 && !p.yes("Partition", "IsContainer")).map(|p| p.part(opened(p.0))).collect();
        // shortcut: no free space on old disks with partitions inside a partition, add it when somebody still has one.
        let nested = seen.iter().any(|p| p.path("Partition", "Table") == d.0 && p.yes("Partition", "IsContainer"));
        if table.is_empty() && !d.text("Block", "IdType").is_empty() { parts.push(d.part(opened(d.0))) } else if !nested { parts = with_gaps(parts, if table.is_empty() { 0 } else { size }) }
        Some(Disk { path: d.0.into(), name: if name.is_empty() { "Disk".into() } else { name }, size, usb: drive.text("Drive", "ConnectionBus") == "usb" || drive.yes("Drive", "Removable"), table, parts })
    }).collect();
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}
/// Puts the free pieces between the partitions, in whole megabytes. The first and the last one hold the table.
fn with_gaps(mut parts: Vec<Part>, size: u64) -> Vec<Part> {
    parts.sort_by_key(|p| p.start);
    let (mut out, mut from): (Vec<Part>, u64) = (vec![], MB);
    for p in parts.into_iter().map(Some).chain([None]) {
        let to = p.as_ref().map_or(size.saturating_sub(MB), |p| p.start) / MB * MB;
        let free = to.saturating_sub(from);
        if free >= 8 * MB {
            if let Some(last) = out.last_mut() { last.room = free }
            out.push(Part { name: "Free space".into(), start: from, size: free, ..Default::default() });
        }
        if let Some(p) = p { from = from.max((p.start + p.size).div_ceil(MB) * MB); out.push(p) }
    }
    out
}

fn why(e: zbus::Error) -> String {
    let t = match e { zbus::Error::MethodError(name, text, _) => { if name.contains("NotAuthorized") { return "This needs the password of an administrator".into() } text.unwrap_or_else(|| name.to_string()) } e => e.to_string() };
    if t.contains("busy") { return "A program still uses it. Close its files and try again".into() }
    if ["smaller than minimum", "New size", "No space left", "unable to resize"].iter().any(|w| t.contains(w)) { return "The files on it need more room than that".into() }
    t.lines().rfind(|l| !l.trim().is_empty()).unwrap_or("It did not work").trim().into()
}
/// Calls UDisks; large disks take their time.
fn ask<B: zbus::export::serde::Serialize + zbus::zvariant::DynamicType>(bus: &Connection, path: &str, face: &str, method: &str, body: &B) -> Result<(), String> {
    Proxy::new(bus, BUS, path, format!("{BUS}.{face}")).map_err(why)?.call_method(method, body).map(drop).map_err(why)
}
type Options<'a> = HashMap<&'a str, Value<'a>>;
fn format<'a>(name: &'a str, fs: &str) -> Options<'a> {
    let mut o = Options::from([("label", name.into()), ("update-partition-type", true.into())]);
    // Without it only the administrator could save files there.
    if ["ext4", "btrfs"].contains(&fs) { o.insert("take-ownership", true.into()); }
    o
}
/// FAT takes 11 letters, exFAT 15, ext4 16.
fn label(v: &str, fs: &str) -> Result<String, String> {
    let most = match fs { "vfat" => 11, "exfat" => 15, "ext4" => 16, _ => 32 };
    let v = v.trim();
    if v.len() > most { return Err(format!("This name is too long, {most} letters fit")) }
    if !v.chars().all(|c| c.is_alphanumeric() || " -_".contains(c)) || fs == "vfat" && !v.is_ascii() { return Err("Use letters, digits, spaces, - and _ only".into()) }
    Ok(if fs == "vfat" { v.to_uppercase() } else { v.into() })
}
/// "50", "50 GB" or "0.5" to whole megabytes.
fn gigabytes(v: &str) -> Option<u64> {
    let n: f64 = v.to_lowercase().trim().trim_end_matches("gb").trim().replace(',', ".").parse().ok()?;
    (n.is_finite() && n > 0. && n < 1e6).then(|| (n * 1e9) as u64 / MB * MB)
}

/// `id` says what to do and to what: the piece as it was on the screen, so that another disk in its place stays safe.
pub fn change(bus: &Connection, what: &str, id: &str, v: &str, fs: &str) -> Done {
    let moved = "The disk has changed. Look at the list again.";
    let mut w = id.split('|');
    let (path, start, size) = (w.next().unwrap_or(""), w.next().and_then(|n| n.parse::<u64>().ok()).ok_or(moved)?, w.next().and_then(|n| n.parse::<u64>().ok()).ok_or(moved)?);
    let all = disks(bus)?;
    let none = Options::new();
    if what == "disk-erase" {
        let d = all.iter().find(|d| d.path == path && d.size == size).ok_or(moved)?;
        if d.fixed() { return Err("Fable OS is using this disk".into()) }
        let name = label(v, fs)?;
        for p in d.parts.iter().filter(|p| p.mounted) { ask(bus, &p.path, "Filesystem", "Unmount", &none)? }
        // Devices that only read FAT often know only the old kind of table.
        ask(bus, path, "Block", "Format", &(if fs == "vfat" { "dos" } else { "gpt" }, &none))?;
        ask(bus, path, "PartitionTable", "CreatePartitionAndFormat", &(MB, 0u64, "", "", &none, fs, format(&name, fs)))?;
        return Ok(format!("{} is empty and ready", d.name));
    }
    let d = all.iter().find(|d| d.path == path || d.parts.iter().any(|p| p.path == path)).ok_or(moved)?;
    let p = d.parts.iter().find(|p| p.start == start && p.size == size && (p.path == path || p.free() && d.path == path)).ok_or(moved)?;
    let ours = p.fixed == OURS && what == "part-size" && p.bends();
    if !p.fixed.is_empty() && !ours { return Err(p.fixed.into()) }
    let shut = || if p.mounted { ask(bus, path, "Filesystem", "Unmount", &none) } else { Ok(()) };
    match what {
        "part-new" if p.free() => {
            let (size, name) = v.split_once('\n').map(|(n, s)| (s, n)).unwrap_or((v, ""));
            let size = if size.trim().is_empty() { p.size } else { gigabytes(size).ok_or("Write the size in GB, like 50")?.min(p.size) };
            if size < 8 * MB { return Err("This is too small".into()) }
            let name = label(name, fs)?;
            ask(bus, path, "PartitionTable", "CreatePartitionAndFormat", &(p.start, size, "", "", &none, fs, format(&name, fs)))?;
            Ok("The new partition is ready".into())
        }
        "part-erase" if !p.free() => {
            let name = label(v, fs)?;
            shut()?;
            ask(bus, path, "Block", "Format", &(fs, format(&name, fs)))?;
            Ok("It is empty and ready".into())
        }
        "part-name" if !p.free() => {
            let name = label(v, &p.fs)?;
            shut()?;
            ask(bus, path, "Filesystem", "SetLabel", &(name, &none))?;
            Ok("It has its new name".into())
        }
        "part-delete" if !p.free() => {
            shut()?;
            ask(bus, path, "Partition", "Delete", &none)?;
            Ok("Its space is free now".into())
        }
        "part-size" if p.bends() => {
            let new = gigabytes(v).ok_or("Write the size in GB, like 50")?.min((p.size + p.room) / MB * MB);
            if new == p.size { return Ok(String::new()) }
            if new < p.least() { return Err(format!("It needs at least {:.1} GB", p.least() as f64 / 1e9)) }
            if !ours { shut()? }
            let call = |method: &str| ask(bus, path, "Filesystem", method, &none);
            let files = |to: u64| {
                let resize = || ask(bus, path, "Filesystem", "Resize", &(to, &none));
                match p.fs.as_str() {
                    // Btrfs changes its size only while it is open.
                    "btrfs" if ours => resize(),
                    "btrfs" => { call("Mount")?; let done = resize(); call("Unmount")?; done }
                    // Changed NTFS waits for a check by Windows, and nothing opens it before that.
                    "ntfs" => { call("Repair")?; resize()?; call("Repair") }
                    _ => { call("Repair")?; resize() }
                }
            };
            let border = || ask(bus, path, "Partition", "Resize", &(new, &none));
            // Files first, then the border around them. This fails, and changes nothing, when they do not fit.
            if new < p.size { files(new)?; border().or_else(|e| { files(0)?; Err(e) })?; } else { border()?; files(0)?; }
            Ok("Done. All files are still there.".into())
        }
        _ => Err(moved.into()),
    }
}

/// Opens a partition and says where its files are.
pub fn open(bus: &Connection, path: &str) -> Done {
    let face = Proxy::new(bus, BUS, path, format!("{BUS}.Filesystem")).map_err(why)?;
    let mounts: Vec<Vec<u8>> = face.get_property("MountPoints").map_err(why)?;
    if let Some(m) = mounts.first() { return Ok(String::from_utf8_lossy(m).trim_end_matches('\0').into()) }
    face.call("Mount", &(Options::new(),)).map_err(why)
}

#[cfg(test)]
mod tests {
    use super::*;
    const GB: u64 = 1 << 30;

    #[test]
    fn finds_free_space() {
        let p = |start, size| Part { path: "x".into(), start, size, ..Default::default() };
        let l = with_gaps(vec![p(30 * GB, 5 * GB), p(MB, 300 * MB + 512)], 40 * GB);
        assert_eq!(l.iter().map(|p| (p.free(), p.start, p.size, p.room)).collect::<Vec<_>>(), [
            (false, MB, 300 * MB + 512, 30 * GB - 302 * MB), (true, 302 * MB, 30 * GB - 302 * MB, 0), (false, 30 * GB, 5 * GB, 5 * GB - MB), (true, 35 * GB, 5 * GB - MB, 0)]);
        assert_eq!(with_gaps(vec![p(MB, 10 * GB - 2 * MB)], 10 * GB).len(), 1, "full");
        assert_eq!(with_gaps(vec![], 0), [], "no table, nothing to put a partition in");
    }
    #[test]
    fn keeps_what_is_in_use() {
        let part = |mount: &str, kind: &str, usage: &str| {
            let v = |v: Value<'_>| v.try_to_owned().unwrap();
            let o = HashMap::from([
                (format!("{BUS}.Block"), HashMap::from([("IdType".into(), v("ext4".into())), ("IdUsage".into(), v(usage.into()))])),
                (format!("{BUS}.Partition"), HashMap::from([("Type".into(), v(kind.into())), ("Size".into(), v(GB.into()))])),
                (format!("{BUS}.Filesystem"), HashMap::from([("MountPoints".into(), v(Value::from(if mount.is_empty() { vec![] } else { vec![[mount.as_bytes(), b"\0"].concat()] })))])),
            ]);
            Seen("/p", &o).part(false)
        };
        for (mount, kind, usage) in [("/", "", "filesystem"), ("/home", "", ""), ("/boot", "", ""), ("", "C12A7328-F81F-11D2-BA4B-00A0C93EC93B", ""), ("", "", "raid"), ("/mediator", "", "")] { assert!(!part(mount, kind, usage).fixed.is_empty(), "{mount}{kind}{usage}") }
        for mount in ["", "/run/media/asha/USB"] { let p = part(mount, "", "filesystem"); assert_eq!((p.fixed, p.mounted, p.size), ("", !mount.is_empty(), GB)) }
        let disk = |fixed| Disk { parts: vec![Part { fixed, ..Default::default() }], ..Default::default() };
        let p = Part { fs: "btrfs".into(), fixed: OURS, size: 200 * GB, used: Some(40 * GB), ..Default::default() };
        assert!(p.bends() && p.least() == 49 * GB && !Part { fs: "ext4".into(), ..p.clone() }.bends() && !Part { fixed: START, ..p }.bends());
        assert!(disk("Fable OS is using it").fixed() && !disk(START).fixed() && !disk("").fixed());
    }
    #[test]
    fn reads_answers() {
        assert_eq!([gigabytes("50"), gigabytes(" 0,5 GB")], [Some(50_000_000_000 / MB * MB), Some(500_000_000 / MB * MB)]);
        for bad in ["", "-1", "0", "ten", "inf", "nan", "1e9"] { assert_eq!(gigabytes(bad), None, "{bad}") }
        assert_eq!((label(" Trip ", "vfat"), label("Reise Ü", "ext4")), (Ok("TRIP".into()), Ok("Reise Ü".into())));
        for (bad, fs) in [("a/b", "ext4"), ("twelveletter", "vfat"), ("Ü", "vfat"), ("x;y", "ntfs")] { assert!(label(bad, fs).is_err(), "{bad}") }
    }
}
