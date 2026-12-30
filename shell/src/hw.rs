//! Power mode, battery and brightness. Fable Settings compiles this file too.
use std::{collections::HashMap, fs, process::Command};
use zbus::{blocking::Connection, zvariant::OwnedValue};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mode {
    Saver,
    #[default]
    Balanced,
    Ultra,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Saver, Mode::Balanced, Mode::Ultra];
    pub fn name(self) -> &'static str {
        ["Power saver", "Balanced", "Plus Ultra"][self as usize]
    }
    /// What power-profiles-daemon calls it.
    fn profile(self) -> &'static str {
        ["power-saver", "balanced", "performance"][self as usize]
    }
}

const PROFILES: (&str, &str) = ("org.freedesktop.UPower.PowerProfiles", "/org/freedesktop/UPower/PowerProfiles");

fn profiles(c: &Connection) -> Option<zbus::blocking::Proxy<'_>> {
    zbus::blocking::Proxy::new(c, PROFILES.0, PROFILES.1, PROFILES.0).ok()
}

/// Whether power-profiles-daemon really controls this processor. Without a driver it offers no performance mode.
fn managed(p: &zbus::blocking::Proxy) -> bool {
    let list: Vec<HashMap<String, OwnedValue>> = p.get_property("Profiles").unwrap_or_default();
    list.iter().any(|m| m.get("Profile").is_some_and(|v| <&str>::try_from(v) == Ok("performance")))
}

pub fn mode(system: Option<&Connection>) -> Mode {
    if let Some(p) = system.and_then(profiles).filter(managed) {
        let now: String = p.get_property("ActiveProfile").unwrap_or_default();
        return Mode::ALL.into_iter().find(|m| m.profile() == now).unwrap_or_default();
    }
    let read = |f: &str| fs::read_to_string(format!("/sys/devices/system/cpu/{f}")).unwrap_or_default();
    match (read("cpu0/cpufreq/scaling_governor").trim(), read("cpufreq/boost").trim()) {
        ("performance", _) => Mode::Ultra,
        (_, "0") | ("conservative", _) => Mode::Saver,
        _ => Mode::Balanced,
    }
}

pub fn set_mode(system: Option<&Connection>, m: Mode) {
    if let Some(p) = system.and_then(profiles).filter(managed) {
        if let Err(e) = p.set_property("ActiveProfile", m.profile()) {
            eprintln!("cannot change the power mode: {e}");
        }
        return;
    }
    out(&format!("pkexec /usr/lib/fable-os/fable-power {}", ["saver", "balanced", "ultra"][m as usize]));
}

pub fn out(cmd: &str) -> String {
    let o = Command::new("timeout").args(["3", "sh", "-c", cmd]).env("LC_ALL", "C").output();
    o.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned()).unwrap_or_default()
}

pub fn backlight() -> Option<(String, f32, f32)> {
    let dir = fs::read_dir("/sys/class/backlight").ok()?.flatten().next()?.path();
    let num = |f: &str| fs::read_to_string(dir.join(f)).ok()?.trim().parse::<f32>().ok();
    Some((dir.file_name()?.to_str()?.into(), num("brightness")?, num("max_brightness")?.max(1.)))
}

/// `v` is 0..1. The session may do this without a password.
pub fn set_bright(c: &Connection, v: f32) {
    let Some((name, _, max)) = backlight() else { return };
    let _ = c.call_method(
        Some("org.freedesktop.login1"),
        "/org/freedesktop/login1/session/auto",
        Some("org.freedesktop.login1.Session"),
        "SetBrightness",
        &("backlight", name, (v * max).max(1.) as u32),
    );
}

/// Percent and whether it is charging; `None` on computers without a battery.
pub fn battery() -> Option<(u8, bool)> {
    let dir = fs::read_dir("/sys/class/power_supply").ok()?.flatten().map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("BAT")))?;
    let read = |f: &str| fs::read_to_string(dir.join(f)).ok();
    Some((read("capacity")?.trim().parse().ok()?, matches!(read("status")?.trim(), "Charging" | "Full" | "Not charging")))
}
