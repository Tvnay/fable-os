//! A small screen reader. Says what has the keyboard, in every app that tells the accessibility bus (AT-SPI) about itself.
//! The shell starts it while the setting is on, and says its own panels with `fable-speak say`.
//! shortcut: reads names, kinds and values, not whole documents letter by letter; Orca can be installed for that.
use std::{
    io::Write,
    process::{Child, Command, Stdio},
};
use zbus::{
    MatchRule,
    blocking::{Connection, MessageIterator, Proxy, connection::Builder},
    message::Type,
    zvariant::Structure,
};

/// espeak-ng names its voices like languages: "de", "pt-br".
fn voice(lang: &str) -> String {
    let code = lang.split(['.', '@']).next().unwrap_or("").to_lowercase().replace('_', "-");
    match code.as_str() {
        "" | "c" | "posix" => "en".into(),
        "pt-br" | "en-us" | "en-gb" | "fr-be" | "fr-ch" => code,
        _ if code.starts_with("zh") => "cmn".into(),
        _ => code.split('-').next().unwrap_or("en").into(),
    }
}
/// Ends what is being said, by this program or another one of it: the newest is the one to hear, never two at once.
fn hush() {
    let Ok(pid) = std::fs::read_to_string(note()) else { return };
    // The number may belong to something else by now.
    if let Ok(n) = pid.parse::<i32>() && std::fs::read_to_string(format!("/proc/{n}/comm")).is_ok_and(|c| c.trim() == "espeak-ng") {
        unsafe { libc::kill(n, libc::SIGTERM) };
    }
}
fn note() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or("/nowhere".into())).join("fable-speak")
}
fn say(text: &str) -> Option<Child> {
    hush();
    let speed = Some(setting("speak-speed")).filter(|s| s.parse::<u32>().is_ok()).unwrap_or("175".into());
    let mut c = Command::new("espeak-ng").args(["-v", &voice(&std::env::var("LANG").unwrap_or_default()), "-s", &speed, "--stdin"]).stdin(Stdio::piped()).stderr(Stdio::null()).spawn().inspect_err(|e| eprintln!("fable-speak: espeak-ng: {e}")).ok()?;
    let _ = std::fs::write(note(), c.id().to_string());
    let _ = c.stdin.take()?.write_all(text.as_bytes());
    Some(c)
}
fn setting(name: &str) -> String {
    let dir = std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"));
    std::fs::read_to_string(dir.join("fable-os").join(name)).unwrap_or_default().trim().into()
}

/// "Wi-Fi, switch, on". `on` is known for things that can be on or off.
fn words(name: &str, kind: &str, on: Option<bool>, value: Option<String>, more: &str) -> String {
    let plain = !matches!(kind, "" | "unknown" | "filler" | "panel" | "label" | "static" | "text" | "invalid");
    let kind = match kind { "push button" => "button", "entry" => "text field", "toggle button" => "switch", "password text" => "password field", k => k };
    let state = on.map(|o| if o { "on" } else { "off" }.to_owned());
    let all = [Some(name.trim().to_owned()), plain.then(|| kind.to_owned()), state, value, Some(more.trim().to_owned()).filter(|m| m != name)];
    all.into_iter().flatten().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", ")
}

const A: &str = "org.a11y.atspi";
fn describe(bus: &Connection, app: &str, path: &str) -> Option<String> {
    let part = |i: &str| Proxy::new(bus, app.to_owned(), path.to_owned(), format!("{A}.{i}")).ok();
    let me = part("Accessible")?;
    let name: String = me.get_property("Name").unwrap_or_default();
    let more: String = me.get_property("Description").unwrap_or_default();
    let kind: String = me.call("GetRoleName", &()).unwrap_or_default();
    // Bit 4 of the states is "checked", bit 41 "can be checked".
    let bits = me.call::<_, _, Vec<u32>>("GetState", &()).unwrap_or_default();
    let has = |b: usize| bits.get(b / 32).is_some_and(|w| w >> (b % 32) & 1 == 1);
    let on = (has(41) || kind.contains("check") || kind.contains("toggle") || kind.contains("switch")).then(|| has(4));
    let value = if kind == "slider" || kind.contains("spin") { part("Value").and_then(|v| v.get_property::<f64>("CurrentValue").ok()).map(|v| format!("{}", (v * 100.).round() / 100.)) } else { None };
    // What is typed in a password field stays there.
    let text = if kind == "entry" || kind == "text" { part("Text").and_then(|t| t.call::<_, _, String>("GetText", &(0i32, 200i32)).ok()) } else { None };
    Some(words(&name, &kind, on, value.or(text), &more)).filter(|w| !w.is_empty())
}

fn listen() -> zbus::Result<()> {
    let session = Connection::session()?;
    let address: String = Proxy::new(&session, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus")?.call("GetAddress", &())?;
    // Apps only tell about themselves when somebody asks for it.
    let status = Proxy::new(&session, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Status")?;
    for p in ["IsEnabled", "ScreenReaderEnabled"] {
        let _ = status.set_property(p, true);
    }
    let bus = Builder::address(address.as_str())?.build()?;
    let registry = Proxy::new(&bus, "org.a11y.atspi.Registry", "/org/a11y/atspi/registry", "org.a11y.atspi.Registry")?;
    let event = "object:state-changed:focused";
    if registry.call::<_, _, ()>("RegisterEvent", &(event, Vec::<String>::new(), "")).is_err() {
        registry.call::<_, _, ()>("RegisterEvent", &(event,))?;
    }
    let rule = MatchRule::builder().msg_type(Type::Signal).interface("org.a11y.atspi.Event.Object")?.member("StateChanged")?.build();
    let mut talking: Option<Child> = say("Screen reader on");
    for m in MessageIterator::for_match_rule(rule, &bus, Some(64))? {
        let m = m?;
        let (body, head) = (m.body(), m.header());
        let Ok(s) = body.deserialize::<Structure>() else { continue };
        let [what, on, ..] = s.fields() else { continue };
        if <&str>::try_from(what).ok() != Some("focused") || i32::try_from(on).ok() != Some(1) {
            continue;
        }
        let (Some(app), Some(path)) = (head.sender(), head.path()) else { continue };
        let Some(text) = describe(&bus, app.as_str(), path.as_str()) else { continue };
        if let Some(mut old) = talking.take() {
            let _ = old.kill();
            let _ = old.wait();
        }
        talking = say(&text);
    }
    Ok(())
}

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    match words.split_first() {
        Some((w, rest)) if w == "say" => drop(say(&rest.join(" ")).map(|mut c| c.wait())),
        Some((w, _)) if w == "hush" => hush(),
        _ => {
            if let Err(e) = listen() {
                eprintln!("fable-speak: {e}");
                std::process::exit(1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_words() {
        assert_eq!(words("Wi-Fi", "toggle button", Some(true), None, ""), "Wi-Fi, switch, on");
        assert_eq!(words("Volume", "slider", None, Some("40".into()), "Volume"), "Volume, slider, 40");
        assert_eq!(words("", "panel", None, None, ""), "");
        assert_eq!(["en_US.UTF-8", "de_DE.UTF-8", "pt_BR", "zh_CN.UTF-8", "C.UTF-8", ""].map(voice), ["en-us", "de", "pt-br", "cmn", "en", "en"]);
    }
}
