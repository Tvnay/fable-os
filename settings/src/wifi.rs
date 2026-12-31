//! Wi-Fi networks. Passwords go to NetworkManager over the system bus, never through a command line.
use crate::pages::{Done, run};
use std::{collections::HashMap, time::{Duration, Instant}};
use zbus::{blocking::{Connection, Proxy}, zvariant::{OwnedObjectPath, Value}};

#[derive(Debug, PartialEq)]
pub struct Net { pub active: bool, pub signal: u8, pub security: String, pub ssid: String }

fn plain(s: &str) -> String { s.replace("\\:", ":").replace("\\\\", "\\") }

/// Reads nmcli's list: one row per name, the connected and strongest first.
pub fn parse(text: &str) -> Vec<Net> {
    let mut l: Vec<Net> = text.lines().filter_map(|l| {
        let mut p = l.splitn(4, ':');
        Some(Net { active: p.next()? == "yes", signal: p.next()?.parse().ok()?, security: p.next()?.into(), ssid: plain(p.next()?) })
    }).filter(|n| !n.ssid.is_empty()).collect();
    l.sort_by_key(|n| (!n.active, std::cmp::Reverse(n.signal)));
    let mut seen = std::collections::HashSet::new();
    l.retain(|n| seen.insert(n.ssid.clone()));
    l
}
/// Id and network name of every saved Wi-Fi connection.
pub fn known() -> Vec<(String, String)> {
    let l = run(&["nmcli", "-t", "-f", "UUID,TYPE", "con", "show"]).unwrap_or_default();
    l.lines().filter_map(|l| l.strip_suffix(":802-11-wireless")).filter_map(|id| Some((id.to_owned(), plain(&run(&["nmcli", "-g", "802-11-wireless.ssid", "con", "show", id]).ok()?)))).collect()
}

const NM: &str = "org.freedesktop.NetworkManager";
fn proxy<'a>(c: &'a Connection, path: &str, part: &str) -> zbus::Result<Proxy<'a>> { Proxy::new(c, NM, path.to_owned(), if part.is_empty() { NM.to_owned() } else { format!("{NM}.{part}") }) }

/// How to join: a password alone, or a company's or school's user name with it. A hidden network does not say its name by itself.
#[derive(Default)]
pub struct Login<'a> { pub user: &'a str, pub password: &'a str, pub hidden: bool }
/// Connects to a network for the first time. A wrong password leaves nothing behind.
pub fn connect(c: &Connection, ssid: &str, l: Login) -> Done {
    if ssid.is_empty() || ssid.len() > 32 { return Err("The name of a network has 1 to 32 characters".into()) }
    let open = l.hidden && l.password.is_empty();
    if l.user.is_empty() && !open && !(8..=63).contains(&l.password.len()) { return Err("A Wi-Fi password has 8 to 63 characters".into()) }
    let say = |e: zbus::Error| e.to_string();
    let nm = proxy(c, "/org/freedesktop/NetworkManager", "").map_err(say)?;
    let mut best: Option<(u8, OwnedObjectPath, OwnedObjectPath, u32)> = None;
    let mut radio = None;
    for dev in nm.call::<_, _, Vec<OwnedObjectPath>>("GetDevices", &()).map_err(say)? {
        // 2 is Wi-Fi.
        if proxy(c, &dev, "Device").and_then(|p| p.get_property::<u32>("DeviceType")).ok() != Some(2) { continue }
        radio.get_or_insert(dev.clone());
        for ap in proxy(c, &dev, "Device.Wireless").and_then(|p| p.get_property::<Vec<OwnedObjectPath>>("AccessPoints")).unwrap_or_default() {
            let Ok(p) = proxy(c, &ap, "AccessPoint") else { continue };
            if p.get_property::<Vec<u8>>("Ssid").unwrap_or_default() != ssid.as_bytes() { continue }
            let strength = p.get_property("Strength").unwrap_or(0u8);
            if best.as_ref().is_none_or(|b| strength > b.0) { best = Some((strength, dev.clone(), ap, p.get_property::<u32>("WpaFlags").unwrap_or(0) | p.get_property::<u32>("RsnFlags").unwrap_or(0))) }
        }
    }
    // Any access point ("/") when the name is hidden; the network is then asked for by name.
    let (_, dev, ap, flags) = if l.hidden { (0, radio.ok_or("This computer has no Wi-Fi")?, OwnedObjectPath::default(), 0x100) } else { best.ok_or("This network is out of reach now")? };
    // 0x100 is WPA2 with a password. Without it only WPA3 is left.
    let kind = if !l.user.is_empty() { "wpa-eap" } else if flags & 0x100 != 0 { "wpa-psk" } else { "sae" };
    let mut settings: HashMap<&str, HashMap<&str, Value>> = HashMap::new();
    if !open { settings.insert("802-11-wireless-security", HashMap::from([("key-mgmt", kind.into())])); }
    if l.hidden { settings.insert("802-11-wireless", HashMap::from([("ssid", ssid.as_bytes().to_vec().into()), ("hidden", true.into())])); }
    if !l.user.is_empty() {
        settings.insert("802-1x", HashMap::from([("eap", vec!["peap"].into()), ("phase2-auth", "mschapv2".into()), ("identity", l.user.into()), ("password", l.password.into())]));
    } else if !open { settings.get_mut("802-11-wireless-security").unwrap().insert("psk", l.password.into()); }
    let (saved, active): (OwnedObjectPath, OwnedObjectPath) = nm.call("AddAndActivateConnection", &(settings, &dev, &ap)).map_err(say)?;
    let end = Instant::now() + Duration::from_secs(35);
    let mut state = 0;
    while Instant::now() < end {
        // It disappears when the connection fails. 2 is connected, 4 is given up.
        state = proxy(c, &active, "Connection.Active").and_then(|p| p.get_property::<u32>("State")).unwrap_or(4);
        if state == 2 { return Ok(String::new()) }
        if state == 4 { break }
        std::thread::sleep(Duration::from_millis(400));
    }
    let _ = proxy(c, &saved, "Settings.Connection").and_then(|p| p.call::<_, _, ()>("Delete", &()));
    Err(if state == 4 { "Could not connect. Is the password right?" } else { "The network did not answer in time" }.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn reads_networks() {
        let l = parse("no:40:WPA2:Home\nyes:80:WPA1 WPA2:Home\nno:90::Caf\\:e\nno:50:WPA2:\nbad");
        assert_eq!(l, [Net { active: true, signal: 80, security: "WPA1 WPA2".into(), ssid: "Home".into() }, Net { active: false, signal: 90, security: "".into(), ssid: "Caf:e".into() }]);
    }
}
