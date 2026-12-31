//! Pairing. BlueZ asks an "agent" whenever a device wants a code: typed, compared or read out.
use crate::{hide_question, pages::{Ask, Done, run}, question, show_words};
use std::collections::HashMap;
use zbus::{blocking::{Connection, Proxy}, fdo, zvariant::{ObjectPath, OwnedObjectPath, OwnedValue}};

struct Agent { name: String }
impl Agent {
    fn ask(&self, text: String, button: &str, field: bool) -> fdo::Result<String> {
        question(Ask { title: self.name.clone(), text, button: button.into(), field: field.then(String::new), ..Default::default() }).ok_or_else(|| fdo::Error::AccessDenied("Cancelled".into()))
    }
    fn show(&self, code: &str) { show_words(Ask { title: self.name.clone(), text: format!("Type {code} on the device, then press Enter there."), button: "OK".into(), ..Default::default() }) }
}
#[zbus::interface(name = "org.bluez.Agent1")]
impl Agent {
    fn release(&self) {}
    fn cancel(&self) { hide_question() }
    fn request_pin_code(&self, _device: OwnedObjectPath) -> fdo::Result<String> { self.ask("Type the code of the device. It is often in its manual, and often 0000 or 1234.".into(), "Pair", true) }
    fn request_passkey(&self, _device: OwnedObjectPath) -> fdo::Result<u32> { read_code(&self.ask("Type the number that the device shows.".into(), "Pair", true)?).ok_or_else(|| fdo::Error::InvalidArgs("Not a number of six digits".into())) }
    fn display_pin_code(&self, _device: OwnedObjectPath, code: String) { self.show(&code) }
    fn display_passkey(&self, _device: OwnedObjectPath, code: u32, typed: u16) { if typed == 0 { self.show(&format!("{code:06}")) } }
    fn request_confirmation(&self, _device: OwnedObjectPath, code: u32) -> fdo::Result<()> { self.ask(format!("Does the device show {code:06} too?"), "Yes, pair", false).map(|_| ()) }
    /// The person has just pressed Pair, for exactly this device.
    fn request_authorization(&self, _device: OwnedObjectPath) {}
    fn authorize_service(&self, _device: OwnedObjectPath, _service: String) {}
}
fn read_code(t: &str) -> Option<u32> { let t = t.replace(' ', ""); (t.len() <= 6).then(|| t.parse().ok())? }

pub fn pair(mac: &str) -> Done {
    let say = |e: zbus::Error| e.to_string();
    // A connection of its own: BlueZ asks the agent of whoever wants to pair.
    let c = Connection::system().map_err(say)?;
    let all: HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>> = Proxy::new(&c, "org.bluez", "/", "org.freedesktop.DBus.ObjectManager").and_then(|p| p.call("GetManagedObjects", &())).map_err(say)?;
    let end = format!("/dev_{}", mac.replace(':', "_"));
    let (path, device) = all.iter().find(|(p, _)| p.ends_with(&end)).ok_or("The device is gone. Search again.")?;
    let name = device.get("org.bluez.Device1").and_then(|d| <&str>::try_from(d.get("Alias")?).ok()).unwrap_or(mac).to_owned();
    let own = ObjectPath::from_static_str_unchecked("/fable/agent");
    c.object_server().at(&own, Agent { name }).map_err(say)?;
    let agents = Proxy::new(&c, "org.bluez", "/org/bluez", "org.bluez.AgentManager1").map_err(say)?;
    agents.call::<_, _, ()>("RegisterAgent", &(&own, "KeyboardDisplay")).map_err(say)?;
    let done = Proxy::new(&c, "org.bluez", path.as_str(), "org.bluez.Device1").and_then(|p| p.call::<_, _, ()>("Pair", &()));
    hide_question();
    done.map_err(|e| if e.to_string().contains("Authentication") { "The codes did not match, or it was cancelled." } else { "Pairing did not work. Put the device in pairing mode and try again." })?;
    let _ = run(&["bluetoothctl", "trust", mac]);
    run(&["bluetoothctl", "connect", mac]).map(|_| String::new())
}

#[cfg(test)]
mod tests {
    #[test] fn reads_codes() { assert_eq!(["012 345", "7", "1234567", "x", ""].map(super::read_code), [Some(12345), Some(7), None, None, None]) }
}
