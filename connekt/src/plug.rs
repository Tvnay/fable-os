//! What a paired device can do here, and pairing itself.
use crate::{desk, files, hub::{Link, Pair, Paired, hub}, packet::{Packet, now}};
use serde_json::{Value, json};
use std::{io::Write, process::{Command, Stdio}, sync::{Mutex, atomic::{AtomicBool, Ordering}}};

const WAIT: i64 = 30_000;

#[derive(PartialEq, Debug)]
enum Then {
    Nothing,
    Done,
    Ask,
    Failed(&'static str),
    Forget,
}

/// What a pairing message changes.
fn pairing(was: Pair, yes: bool, time: Option<i64>, now: i64) -> (Pair, Then) {
    match (yes, was) {
        (true, Pair::Asked(..)) => (Pair::Yes, Then::Done),
        (true, Pair::AsksUs(..)) => (was, Then::Nothing),
        // An answer has no time, a request has one: then the other side has forgotten this computer.
        (true, Pair::Yes) if time.is_none() => (was, Then::Nothing),
        (true, _) => match time {
            None => (Pair::No, Then::Nothing),
            Some(t) if (t - now / 1000).abs() > 1800 => (Pair::No, Then::Failed("The clocks of the two devices differ too much")),
            Some(t) => (Pair::AsksUs(t, now + WAIT), Then::Ask),
        },
        (false, Pair::No) => (Pair::No, Then::Nothing),
        (false, Pair::Yes) => (Pair::No, Then::Forget),
        (false, _) => (Pair::No, Then::Failed("The other device said no")),
    }
}

fn paired(id: &str, link: &Link) {
    let known = hub().devices().get(id).map(|d| (d.name.clone(), d.kind.clone()));
    let Some((name, kind)) = known else { return };
    if let Err(e) = hub().remember(id, Some(Paired { id: id.into(), name, kind, cert: link.cert.clone(), ip: Some(link.ip) })) {
        hub().say(id, format!("Pairing could not be saved: {e}"));
    }
    desk::pair_over(id);
    connected(id);
}

fn forget(id: &str) {
    if let Err(e) = hub().remember(id, None) {
        hub().say(id, format!("Not saved: {e}"));
    }
    let mut all = hub().devices();
    if all.get(id).is_some_and(|d| d.link.is_none()) {
        all.remove(id);
    }
}

fn pair_message(id: &str, p: &Packet, link: &Link) {
    let then = {
        let mut all = hub().devices();
        // One question at a time is enough for the screen.
        let busy = all.iter().any(|(other, d)| other != id && matches!(d.pair, Pair::AsksUs(..)));
        let Some(d) = all.get_mut(id) else { return };
        let was = d.pair;
        let (pair, then) = pairing(was, p.yes("pair"), p.number("timestamp"), now());
        if then == Then::Ask && busy {
            return;
        }
        d.pair = pair;
        d.says = if let Then::Failed(why) = then { why.into() } else { String::new() };
        (was == Pair::Yes && pair != Pair::Yes, then)
    };
    if then.0 {
        forget(id);
    }
    match then.1 {
        Then::Done => paired(id, link),
        Then::Ask => desk::ask_pair(id),
        Then::Failed(_) => desk::pair_over(id),
        Then::Nothing | Then::Forget => {}
    }
    hub().touch();
}

/// Asks to be paired, or agrees when the other side asked.
pub fn pair(id: &str, only_agree: bool) {
    let then = {
        let mut all = hub().devices();
        let Some((d, link)) = all.get_mut(id).and_then(|d| Some((d.link.clone()?, d))).map(|(l, d)| (d, l)) else { return };
        d.says.clear();
        match d.pair {
            Pair::AsksUs(..) => {
                d.pair = Pair::Yes;
                link.send("pair", json!({ "pair": true }), None);
                Some(link)
            }
            Pair::No if !only_agree => {
                let t = now();
                d.pair = Pair::Asked(t / 1000, t + WAIT);
                link.send("pair", json!({ "pair": true, "timestamp": t / 1000 }), None);
                None
            }
            _ => None,
        }
    };
    if let Some(link) = then {
        paired(id, &link);
    }
    hub().touch();
}

/// Says no, stops asking, or ends a pairing.
pub fn unpair(id: &str) {
    let was = {
        let mut all = hub().devices();
        let Some(d) = all.get_mut(id) else { return };
        if let Some(l) = &d.link {
            l.send("pair", json!({ "pair": false }), None);
        }
        d.says.clear();
        std::mem::replace(&mut d.pair, Pair::No)
    };
    if was == Pair::Yes {
        forget(id);
    }
    desk::pair_over(id);
    hub().touch();
}

fn battery() -> Option<Value> {
    let bat = std::fs::read_dir("/sys/class/power_supply").ok()?.flatten().find(|e| e.file_name().to_string_lossy().starts_with("BAT"))?.path();
    let read = |f: &str| std::fs::read_to_string(bat.join(f)).ok();
    let charge: i64 = read("capacity")?.trim().parse().ok()?;
    let status = read("status")?;
    Some(json!({ "currentCharge": charge, "isCharging": status.trim() == "Charging", "batteryQuantity": 1, "thresholdEvent": (charge <= 15 && status.trim() == "Discharging") as i32 }))
}

/// Every half minute: tells the phones when this computer's battery has changed.
pub fn tell_battery() {
    static LAST: Mutex<Value> = Mutex::new(Value::Null);
    let friends = hub().friends("battery");
    if friends.is_empty() {
        return;
    }
    let Some(b) = battery() else { return };
    let mut last = LAST.lock().unwrap();
    if *last != b {
        for (_, l) in friends {
            l.send("battery", b.clone(), None);
        }
        *last = b;
    }
}

pub fn connected(id: &str) {
    if let Some(b) = battery() {
        hub().send(id, "battery", b);
    }
    let (text, time) = CLIP.lock().unwrap().clone();
    if time > 0 {
        hub().send(id, "clipboard.connect", json!({ "content": text, "timestamp": time }));
    }
    hub().send(id, "notification.request", json!({ "request": true }));
}

/// The text last copied, here or there, and when. Time 0: from before this program started.
static CLIP: Mutex<(String, i64)> = Mutex::new((String::new(), 0));

/// Something was copied on this computer.
pub fn copied(text: String) {
    static KNOWN: AtomicBool = AtomicBool::new(false);
    let mut clip = CLIP.lock().unwrap();
    let first = !KNOWN.swap(true, Ordering::Relaxed);
    if text.is_empty() || clip.0 == text {
        return;
    }
    if first {
        *clip = (text, 0);
        return;
    }
    for (_, l) in hub().friends("clipboard") {
        l.send("clipboard", json!({ "content": text }), None);
    }
    *clip = (text, now());
}

pub fn send_clip(id: &str) {
    let text = CLIP.lock().unwrap().0.clone();
    if text.is_empty() {
        return hub().say(id, "Nothing has been copied yet");
    }
    hub().send(id, "clipboard", json!({ "content": text }));
    hub().say(id, "Clipboard sent");
}

fn set_clip(text: &str, time: i64) {
    let mut clip = CLIP.lock().unwrap();
    if text.is_empty() || clip.0 == text {
        return;
    }
    *clip = (text.into(), time);
    let text = text.to_owned();
    // In order, or an older text could win. It goes on by itself once it has the text.
    desk::later(move |_| {
        let done = Command::new("wl-copy").stdin(Stdio::piped()).stdout(Stdio::null()).spawn().and_then(|mut c| {
            c.stdin.take().map_or(Ok(()), |mut i| i.write_all(text.as_bytes()))?;
            c.wait()
        });
        if let Err(e) = done {
            eprintln!("wl-copy: {e}");
        }
    });
}

fn open(what: &str) {
    if let Ok(mut c) = Command::new("xdg-open").arg(what).stdin(Stdio::null()).spawn() {
        std::thread::spawn(move || c.wait());
    }
}

fn web(url: &str) -> bool {
    ["http://", "https://"].iter().any(|s| url.get(..s.len()).is_some_and(|u| u.eq_ignore_ascii_case(s))) && !url.contains(|c: char| c.is_control())
}

/// A message arrived. Whatever takes time happens elsewhere, so the link stays quick.
pub fn got(id: &str, p: Packet, link: &Link) {
    if p.kind == "pair" {
        return pair_message(id, &p, link);
    }
    let (name, known) = match hub().devices().get(id) {
        Some(d) => (d.name.clone(), d.pair == Pair::Yes),
        None => return,
    };
    if !known {
        // It believes it is paired; it should know better.
        if p.kind != "identity" {
            link.send("pair", json!({ "pair": false }), None);
        }
        return;
    }
    match p.kind.as_str() {
        "battery" => {
            if let Some(c) = p.number("currentCharge").filter(|c| (0..=100).contains(c)) {
                let new = Some((c, p.yes("isCharging")));
                let same = hub().devices().get_mut(id).is_none_or(|d| std::mem::replace(&mut d.battery, new) == new);
                if !same {
                    hub().touch();
                }
            }
            if p.number("thresholdEvent") == Some(1) {
                desk::tell(&name, "battery-caution", &format!("{name} is running low"), &format!("{} % left", p.number("currentCharge").unwrap_or(0)));
            }
        }
        "clipboard" => set_clip(p.text("content"), now()),
        "clipboard.connect" => {
            let time = p.number("timestamp").unwrap_or(0);
            if time > CLIP.lock().unwrap().1 && time > 0 {
                set_clip(p.text("content"), time.min(now()));
            }
        }
        "notification" => desk::phone_note(id, &name, p, link.ip),
        "ping" => desk::tell(&name, "fab-connekt", &name, Some(p.text("message")).filter(|m| !m.is_empty()).unwrap_or("Ping!")),
        "telephony" => desk::call(id, &name, &p),
        "mpris.request" => desk::player(id, p),
        "share.request" if p.load.is_some() || p.body["filename"].is_string() => files::receive(id, &name, p, link.ip),
        "share.request" if !p.text("text").is_empty() => {
            set_clip(p.text("text"), now());
            desk::tell(&name, "fab-connekt", &format!("Text from {name} copied"), &p.text("text").chars().take(200).collect::<String>());
        }
        "share.request" if web(p.text("url")) => open(p.text("url")),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_is_paired_without_a_yes_from_here() {
        let now = 1_000_000_000;
        let t = now / 1000;
        // A stranger's yes counts only as an answer to a question.
        assert_eq!(pairing(Pair::No, true, None, now), (Pair::No, Then::Nothing));
        assert_eq!(pairing(Pair::No, true, Some(t), now), (Pair::AsksUs(t, now + WAIT), Then::Ask));
        assert_eq!(pairing(Pair::AsksUs(t, 1), true, Some(t), now).0, Pair::AsksUs(t, 1));
        assert_eq!(pairing(Pair::Asked(t, 1), true, None, now), (Pair::Yes, Then::Done));
        assert_eq!(pairing(Pair::Asked(t, 1), false, None, now).0, Pair::No);
        assert_eq!(pairing(Pair::Yes, true, None, now).0, Pair::Yes);
        assert_eq!(pairing(Pair::Yes, true, Some(t), now).1, Then::Ask);
        assert_eq!(pairing(Pair::Yes, false, None, now), (Pair::No, Then::Forget));
        assert!(matches!(pairing(Pair::No, true, Some(t - 4000), now).1, Then::Failed(_)));
        assert!(matches!(pairing(Pair::No, true, Some(i64::MIN / 2), now).1, Then::Failed(_)));
    }

    #[test]
    fn opens_only_web_pages() {
        assert!(web("https://example.org") && web("HTTP://a"));
        assert!(!web("file:///etc/passwd") && !web("-x") && !web("") && !web("http:/ü"));
    }
}
