//! What the person chose. The window fills it in; the part that runs as root checks every word of it again.
#[path = "../../settings/src/places.rs"]
mod places;
#[allow(unused_imports)] // the window lists them, the root part only checks
pub use places::{layouts, locales, zones};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub locale: String,
    pub layout: String,
    pub zone: String,
    pub disk: String,
    /// Only the space no partition uses, next to other systems. Otherwise the whole disk is erased.
    pub beside: bool,
    pub name: String,
    pub login: String,
    pub password: String,
    pub host: String,
}
impl Plan {
    pub fn text(&self) -> String {
        json!({"locale": self.locale, "layout": self.layout, "zone": self.zone, "disk": self.disk, "beside": self.beside, "name": self.name, "login": self.login, "password": self.password, "host": self.host}).to_string()
    }
    pub fn read(t: &str) -> Result<Self, String> {
        let v: Value = serde_json::from_str(t).map_err(|e| e.to_string())?;
        let s = |k: &str| v[k].as_str().map(String::from).ok_or(format!("{k} is missing"));
        Ok(Plan { locale: s("locale")?, layout: s("layout")?, zone: s("zone")?, disk: s("disk")?, beside: v["beside"].as_bool().ok_or("beside is missing")?, name: s("name")?, login: s("login")?, password: s("password")?, host: s("host")? })
    }
    /// The answers about the person. What is wrong, in words for that person.
    pub fn check_person(&self) -> Result<(), String> {
        let small = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_';
        if self.name.contains([':', ',', '=', '\n']) || self.name.chars().any(char::is_control) { return Err("Your name cannot contain : , or =".into()) }
        if self.login.is_empty() || self.login.len() > 32 || !self.login.starts_with(|c: char| c.is_ascii_lowercase()) || !self.login.chars().all(small) { return Err("The login name starts with a small letter, then small letters, digits, - and _".into()) }
        // Names the system itself uses, and the one of the live system.
        if self.login == "live" || fs::read_to_string("/etc/passwd").unwrap_or_default().lines().any(|l| l.split(':').next() == Some(&self.login)) { return Err(format!("The system itself uses the name {}. Choose another one.", self.login)) }
        if self.password.is_empty() { return Err("Choose a password".into()) }
        if self.password.len() > 500 || self.password.chars().any(char::is_control) { return Err("This password has characters that cannot be typed at login".into()) }
        if self.host.is_empty() || self.host.len() > 63 || self.host.starts_with('-') || self.host.ends_with('-') || !self.host.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') { return Err("The computer name has letters, digits and - only".into()) }
        Ok(())
    }
    pub fn check(&self) -> Result<(), String> {
        self.check_person()?;
        if !locales().iter().any(|l| l.0 == self.locale) { return Err("Unknown language".into()) }
        if !layouts().iter().any(|l| l.0 == self.layout) { return Err("Unknown keyboard".into()) }
        if self.zone.contains("..") || !Path::new("/usr/share/zoneinfo").join(&self.zone).is_file() || self.zone.starts_with('/') { return Err("Unknown time zone".into()) }
        let disk = disks().into_iter().find(|d| d.path == self.disk).ok_or("This disk is not there any more")?;
        if self.beside && !disk.beside() { return Err("There is not enough free space on this disk".into()) }
        if !self.beside && disk.size < NEED { return Err("This disk is too small".into()) }
        Ok(())
    }
}

/// Fable OS takes about 9 GB; this leaves room for updates and files.
pub const NEED: u64 = 20_000_000_000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Disk {
    pub path: String,
    pub model: String,
    pub size: u64,
    /// What is on it, for the person.
    pub holds: Vec<String>,
    /// The largest piece no partition uses: first sector and number of sectors.
    pub gap: (u64, u64),
    pub sector: u64,
    /// The partition other systems start from.
    pub esp: Option<String>,
    pub gpt: bool,
}
impl Disk {
    pub fn free(&self) -> u64 { self.gap.1 * self.sector }
    /// Whether Fable OS fits next to what is there. That needs a computer that starts the modern way.
    pub fn beside(&self) -> bool { self.gpt && self.esp.is_some() && self.free() >= NEED && Path::new("/sys/firmware/efi").exists() }
}

pub fn output(cmd: &str, args: &[&str]) -> String {
    Command::new(cmd).env("LC_ALL", "C.UTF-8").args(args).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}
const ESP: &str = "c12a7328-f81f-11d2-ba4b-00a0c93ec93b";

/// Disks Fable OS can go on: not the one it runs from, nothing that is in use.
pub fn disks() -> Vec<Disk> {
    let v: Value = serde_json::from_str(&output("lsblk", &["-Jbpo", "NAME,TYPE,SIZE,MODEL,RO,FSTYPE,LABEL,PARTTYPE,PARTTYPENAME,PTTYPE,MOUNTPOINTS,LOG-SEC,START"])).unwrap_or_default();
    read_disks(&v)
}
fn read_disks(v: &Value) -> Vec<Disk> {
    fn used(v: &Value) -> bool { v["mountpoints"].as_array().into_iter().flatten().any(|m| m.is_string()) || v["children"].as_array().into_iter().flatten().any(used) }
    v["blockdevices"].as_array().into_iter().flatten().filter(|d| d["type"] == "disk" && d["ro"] != true && !used(d) && !d["name"].as_str().unwrap_or("").starts_with("/dev/zram")).map(|d| {
        let word = |v: &Value, k: &str| v[k].as_str().unwrap_or("").trim().to_owned();
        let parts: Vec<&Value> = d["children"].as_array().into_iter().flatten().collect();
        let holds = parts.iter().map(|p| { let size = bytes(p["size"].as_u64().unwrap_or(0)); let l = [word(p, "label"), word(p, "parttypename"), word(p, "fstype")].into_iter().find(|s| !s.is_empty()).unwrap_or("Partition".into()); format!("{l} ({size})") }).collect();
        let (size, sector) = (d["size"].as_u64().unwrap_or(0), d["log-sec"].as_u64().unwrap_or(512));
        // Linux counts the start in units of 512 bytes on every disk. Without it nothing counts as free.
        let taken = parts.iter().map(|p| Some((p["start"].as_u64()? * 512, p["size"].as_u64()?))).collect::<Option<Vec<_>>>();
        Disk { path: word(d, "name"), model: Some(word(d, "model")).filter(|m| !m.is_empty()).unwrap_or("Disk".into()), size, holds, gap: taken.map_or((0, 0), |t| gap(t, size, sector)), sector, esp: parts.iter().find(|p| word(p, "parttype") == ESP).map(|p| word(p, "name")), gpt: word(d, "pttype") == "gpt" }
    }).collect()
}
/// The largest piece between the partitions (start and size in bytes), in whole megabytes, given in the disk's sectors.
/// It is read from Linux, because looking at the disk itself needs an administrator. The first and last megabyte hold the table.
fn gap(mut taken: Vec<(u64, u64)>, size: u64, sector: u64) -> (u64, u64) {
    const MB: u64 = 1 << 20;
    taken.push((size.saturating_sub(MB), MB));
    taken.sort();
    let (mut from, mut best) = (MB, (0, 0));
    for (start, len) in taken {
        let free = (start / MB * MB).saturating_sub(from);
        if free > best.1 { best = (from, free) }
        from = from.max((start + len).div_ceil(MB) * MB);
    }
    (best.0 / sector.max(1), best.1 / sector.max(1))
}

pub fn bytes(n: u64) -> String { let g = n as f64 / 1e9; if g >= 1000. { format!("{:.1} TB", g / 1000.) } else if g >= 1. { format!("{g:.0} GB") } else { format!("{:.0} MB", n as f64 / 1e6) } }

#[cfg(test)]
mod tests {
    use super::*;
    fn person() -> Plan { Plan { name: "Asha Rao".into(), login: "asha".into(), password: "a b:c\"é".into(), host: "asha-laptop".into(), ..Default::default() } }

    #[test] fn survives_the_way_to_root() { let p = Plan { beside: true, ..person() }; assert_eq!(Plan::read(&p.text()), Ok(p)); assert!(Plan::read("{}").is_err()); }
    #[test] fn refuses_bad_answers() {
        assert_eq!(person().check_person(), Ok(()));
        for bad in [Plan { login: "root".into(), ..person() }, Plan { login: "live".into(), ..person() }, Plan { login: "A".into(), ..person() }, Plan { login: "a b".into(), ..person() }, Plan { name: "x:y".into(), ..person() }, Plan { password: "a\nroot:b".into(), ..person() }, Plan { password: String::new(), ..person() }, Plan { host: "a.b".into(), ..person() }, Plan { host: "-a".into(), ..person() }] { assert!(bad.check_person().is_err(), "{bad:?}") }
        assert!(Plan { locale: "en_US.UTF-8".into(), layout: "us".into(), zone: "../../etc/passwd".into(), ..person() }.check().is_err());
    }
    #[test] fn leaves_disks_in_use_alone() {
        let v = json!({"blockdevices": [
            {"name": "/dev/sda", "type": "disk", "ro": false, "size": 500u64 << 30, "model": "Big ", "pttype": "gpt", "log-sec": 512, "mountpoints": [null], "children": [{"name": "/dev/sda1", "start": 2048, "size": 1 << 29, "parttype": ESP, "label": null, "parttypename": "EFI System", "mountpoints": [null]}]},
            {"name": "/dev/sdb", "type": "disk", "ro": false, "size": 1, "mountpoints": [null], "children": [{"name": "/dev/sdb1", "mountpoints": ["/run/archiso/bootmnt"]}]},
            {"name": "/dev/sr0", "type": "rom", "ro": false, "mountpoints": []}, {"name": "/dev/sdc", "type": "disk", "ro": true, "mountpoints": []}]});
        let d = read_disks(&v);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].gap, (2048 + (1 << 20), (500 << 21) - (1 << 20) - 4096));
        assert_eq!((d[0].path.as_str(), d[0].model.as_str(), d[0].esp.as_deref(), &d[0].holds[..]), ("/dev/sda", "Big", Some("/dev/sda1"), &["EFI System (537 MB)".to_string()][..]));
    }
    #[test] fn finds_the_largest_gap() {
        let (mb, gb) = (1u64 << 20, 1u64 << 30);
        // Out of order, one of them not on a whole megabyte, and the larger gap in the middle.
        let parts = vec![(30 * gb, 5 * gb), (mb, 300 * mb + 512)];
        assert_eq!(gap(parts.clone(), 40 * gb, 512), (302 * 2048, (30 * gb - 302 * mb) / 512));
        assert_eq!(gap(parts, 40 * gb, 4096), (302 * 256, (30 * gb - 302 * mb) / 4096));
        assert_eq!(gap(vec![(mb, 10 * gb - 2 * mb)], 10 * gb, 512), (0, 0), "full");
        assert_eq!(gap(vec![], 10 * gb, 512), (2048, (10 * gb - 2 * mb) / 512));
    }
    #[test] fn knows_the_world() {
        assert!(zones().contains(&("IN".into(), "Asia/Kolkata".into())));
        assert!(layouts().iter().any(|l| l.0 == "us"));
        assert!(locales().iter().any(|l| l.0 == "en_IN" && l.1.contains("India")) || locales().iter().any(|l| l.0 == "en_IN.UTF-8"));
    }
}
