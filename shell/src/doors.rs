//! Fable Firewall: what ufw lets in, and which of your own programs wait for visitors. Fable Settings compiles this file too.
use crate::radio::{Done, run_for};
use std::{collections::HashSet, fs};

/// One thing that other devices may reach.
#[derive(Clone, Debug, PartialEq)]
pub struct Door {
    /// As ufw writes it: "22", "8080/tcp" or "1716:1764/udp".
    pub ports: String,
    pub name: String,
    /// Made for some addresses only, so it is shown but not changed here.
    pub special: bool,
}

/// Ports everybody knows by another name.
const NAMES: [(&str, &str); 4] = [("1716:1764", "Fab Connekt"), ("22", "Remote login (SSH)"), ("445", "Shared folders (Samba)"), ("631", "Shared printers")];
pub const CONNEKT: &str = "1716:1764/tcp,1716:1764/udp";

pub fn on() -> bool {
    fs::read_to_string("/etc/ufw/ufw.conf").unwrap_or_default().lines().any(|l| l.trim() == "ENABLED=yes")
}
pub fn doors() -> Vec<Door> {
    read(&fs::read_to_string("/etc/ufw/user.rules").unwrap_or_default())
}
/// ufw notes every rule in its file: "### tuple ### allow tcp 8080 0.0.0.0/0 any 0.0.0.0/0 in comment=4d79".
fn read(rules: &str) -> Vec<Door> {
    let mut all: Vec<Door> = vec![];
    for l in rules.lines().filter_map(|l| l.strip_prefix("### tuple ### allow ")) {
        let w: Vec<&str> = l.split(' ').collect();
        let [proto, port, to, from_port, from, way, ..] = w[..] else { continue };
        if !way.starts_with("in") || port == "any" && from == "0.0.0.0/0" {
            continue;
        }
        let special = [to, from] != ["0.0.0.0/0"; 2] || from_port != "any" || way != "in";
        let said = w.iter().find_map(|w| w.strip_prefix("comment=")).map(|h| h.as_bytes().chunks(2).filter_map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect::<Vec<u8>>());
        let name = said.map(|n| String::from_utf8_lossy(&n).into_owned()).or_else(|| NAMES.iter().find(|n| n.0 == port).map(|n| n.1.into())).unwrap_or_default();
        all.push(Door { ports: if proto == "any" { port.into() } else { format!("{port}/{proto}") }, name: if special { format!("{name} from {from}").trim().into() } else { name }, special });
    }
    all
}
fn lets(door: &str, port: u16) -> bool {
    let (ports, proto) = door.split_once('/').unwrap_or((door, "tcp"));
    proto == "tcp" && ports.split(',').any(|p| {
        let (a, b) = p.split_once(':').unwrap_or((p, p));
        matches!((a.parse::<u16>(), b.parse::<u16>()), (Ok(a), Ok(b)) if (a..=b).contains(&port))
    })
}

/// Programs of this person that wait for other devices while the firewall keeps those away, with the ports to open for them.
pub fn kept_out() -> Vec<(String, String)> {
    let (me, doors) = (unsafe { libc::getuid() }, doors());
    let mut ports: Vec<(u16, String)> = ["/proc/net/tcp", "/proc/net/tcp6"].iter().flat_map(|f| waiting(&fs::read_to_string(f).unwrap_or_default(), me)).collect();
    // Higher ones are picked by chance and differ the next time.
    ports.retain(|p| p.0 < 32768 && !doors.iter().any(|d| !d.special && lets(&d.ports, p.0)));
    if ports.is_empty() {
        return vec![];
    }
    let mut seen = HashSet::new();
    let mut out = vec![];
    for dir in fs::read_dir("/proc").into_iter().flatten().flatten().map(|e| e.path()) {
        for f in fs::read_dir(dir.join("fd")).into_iter().flatten().flatten() {
            let Ok(to) = fs::read_link(f.path()) else { continue };
            let Some((port, _)) = ports.iter().find(|p| to.to_str() == Some(&p.1)) else { continue };
            if seen.insert(*port) {
                let name = || fs::read_to_string(dir.join("comm")).unwrap_or_default().trim().to_owned();
                out.push(if (1716..=1764).contains(port) { ("Fab Connekt".into(), CONNEKT.into()) } else { (name(), format!("{port}/tcp")) });
            }
        }
    }
    out.sort();
    out.dedup();
    out
}
/// Ports that listen on more than this computer itself, with the name of their socket.
fn waiting(table: &str, me: u32) -> Vec<(u16, String)> {
    let line = |l: &str| {
        let w: Vec<&str> = l.split_whitespace().collect();
        let (address, port) = w.get(1)?.split_once(':')?;
        // 0A is listening. The bytes of 127.0.0.1 and ::1 come in groups that are turned round.
        let own = address.ends_with("7F") || address == "00000000000000000000000001000000";
        (*w.get(3)? == "0A" && !own && w.get(7)?.parse() == Ok(me)).then(|| Some((u16::from_str_radix(port, 16).ok()?, format!("socket:[{}]", w.get(9)?))))?
    };
    table.lines().filter_map(line).collect()
}

/// `ports` may be several, with commas between them.
pub fn open(ports: &str, name: &str) -> Done {
    for p in checked(ports)? {
        run_ufw(&["allow", p, "comment", name])?;
    }
    Ok(String::new())
}
pub fn close(ports: &str) -> Done {
    for p in checked(ports)? {
        run_ufw(&["delete", "allow", p])?;
    }
    Ok(String::new())
}
pub fn switch(on: bool) -> Done {
    run_ufw(&["--force", if on { "enable" } else { "disable" }])
}
/// Asks for the password once; polkit then remembers it for a few minutes.
fn run_ufw(args: &[&str]) -> Done {
    let all: Vec<&str> = ["pkexec", "/usr/bin/ufw"].iter().chain(args).copied().collect();
    run_for(300, &all)
}
fn checked(ports: &str) -> Result<Vec<&str>, String> {
    let fine = |p: &str| {
        let (n, proto) = p.split_once('/').unwrap_or((p, "tcp"));
        ["tcp", "udp"].contains(&proto) && n.split(':').count() <= 2 && n.split(':').all(|n| n.parse::<u16>().is_ok_and(|n| n > 0)) && (!n.contains(':') || p.contains('/'))
    };
    let all: Vec<&str> = ports.split(',').map(str::trim).collect();
    if all.iter().all(|p| fine(p)) { Ok(all) } else { Err("Write a port like 8080, 8080/udp or 5000:5010/tcp".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_rules() {
        let t = "*filter\n### tuple ### allow udp 1716:1764 0.0.0.0/0 any 0.0.0.0/0 in\n-A x\n### tuple ### allow any 9000 0.0.0.0/0 any 0.0.0.0/0 in comment=4d7920617070\n### tuple ### allow tcp 22 0.0.0.0/0 any 192.168.1.0/24 in\n### tuple ### deny tcp 23 0.0.0.0/0 any 0.0.0.0/0 in\n";
        let door = |ports: &str, name: &str, special| Door { ports: ports.into(), name: name.into(), special };
        assert_eq!(read(t), [door("1716:1764/udp", "Fab Connekt", false), door("9000", "My app", false), door("22/tcp", "Remote login (SSH) from 192.168.1.0/24", true)]);
        assert_eq!([lets("1716:1764/tcp", 1716), lets("1716:1764/udp", 1716), lets("9000", 9000), lets("80/tcp", 8080)], [true, false, true, false]);
    }
    #[test]
    fn finds_who_waits() {
        let l = |address: &str, state: &str, uid: u32| format!("  0: {address} 00000000:0000 {state} 00000000:00000000 00:00000000 00000000  {uid}        0 4242 1 0\n");
        let t = l("00000000:1F90", "0A", 1000) + &l("0100007F:1F91", "0A", 1000) + &l("00000000:1F92", "01", 1000) + &l("00000000:0016", "0A", 0) + &l("00000000000000000000000001000000:1F93", "0A", 1000) + &l("00000000000000000000000000000000:06B4", "0A", 1000);
        assert_eq!(waiting(&t, 1000), [(8080, "socket:[4242]".into()), (1716, "socket:[4242]".into())]);
    }
    #[test]
    fn takes_only_ports() {
        for p in ["8080", "8080/udp", "5000:5010/tcp", CONNEKT] {
            assert!(checked(p).is_ok(), "{p}");
        }
        for p in ["", "0", "70000", "ssh", "--force", "80/x", "1:2:3/tcp", "5000:5010", "80; reboot"] {
            assert!(checked(p).is_err(), "{p}");
        }
    }
}
