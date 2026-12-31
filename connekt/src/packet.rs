//! One line of JSON for everything the devices tell each other.
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

pub const VERSION: i64 = 8;

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

pub struct Packet {
    pub kind: String,
    pub body: Value,
    /// Port and size of what comes along.
    pub load: Option<(u16, u64)>,
}

impl Packet {
    pub fn read(line: &[u8]) -> Option<Self> {
        // Only an object: indexing anything else would end the program.
        let mut v = Some(serde_json::from_slice::<Value>(line).ok()?).filter(Value::is_object)?;
        let body = v["body"].take();
        let port = v["payloadTransferInfo"]["port"].as_u64().and_then(|p| u16::try_from(p).ok());
        let load = port.zip(v["payloadSize"].as_u64());
        Some(Self { kind: v["type"].as_str()?.strip_prefix("kdeconnect.")?.into(), body: body.is_object().then_some(body)?, load })
    }
    pub fn text(&self, key: &str) -> &str {
        self.body[key].as_str().unwrap_or("")
    }
    pub fn yes(&self, key: &str) -> bool {
        self.body[key].as_bool().unwrap_or(false)
    }
    /// Some phones write numbers as text.
    pub fn number(&self, key: &str) -> Option<i64> {
        self.body[key].as_i64().or_else(|| self.body[key].as_str()?.parse().ok())
    }
}

pub fn write(kind: &str, body: Value, load: Option<(u16, u64)>) -> Vec<u8> {
    let mut v = json!({ "id": now(), "type": format!("kdeconnect.{kind}"), "body": body });
    if let Some((port, size)) = load {
        v["payloadSize"] = size.into();
        v["payloadTransferInfo"] = json!({ "port": port });
    }
    let mut b = v.to_string().into_bytes();
    b.push(b'\n');
    b
}

pub fn valid_id(id: &str) -> bool {
    (32..=38).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Names come from strangers and end up on the screen.
pub fn clean_name(name: &str) -> String {
    name.chars().filter(|c| !c.is_control() && !"\"',;:.!?()[]<>".contains(*c)).take(32).collect::<String>().trim().into()
}

/// The last part of a name for a file, never a way out of the folder.
pub fn file_name(name: &str) -> String {
    let name: String = name.rsplit(['/', '\\']).next().unwrap_or("").chars().filter(|c| !c.is_control()).collect();
    // A file system takes 255 bytes; " (12)" and ".part" still have to fit.
    let mut end = name.len().min(230);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    match name[..end].trim() {
        "" | "." | ".." => "File".into(),
        n => match n.trim_start_matches('.') { "" => "File".into(), n => n.into() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_it_writes_and_refuses_the_rest() {
        let p = Packet::read(&write("share.request", json!({ "filename": "a.txt", "n": "7" }), Some((1740, 5)))).unwrap();
        assert_eq!((p.kind.as_str(), p.text("filename"), p.number("n"), p.load), ("share.request", "a.txt", Some(7), Some((1740, 5))));
        for bad in ["", "{}", "[1]", r#"{"type":"other","body":{}}"#, r#"{"type":"kdeconnect.ping","body":3}"#] {
            assert!(Packet::read(bad.as_bytes()).is_none(), "{bad}");
        }
        assert_eq!(Packet::read(br#"{"type":"kdeconnect.x","body":{},"payloadSize":-1,"payloadTransferInfo":{"port":99999}}"#).unwrap().load, None);
    }

    #[test]
    fn names_stay_in_the_folder() {
        for (from, to) in [("../../.bashrc", "bashrc"), ("..", "File"), ("a/b.txt", "b.txt"), ("", "File"), ("c\\d\n.jpg", "d.jpg"), ("...", "File")] {
            assert_eq!(file_name(from), to);
        }
        assert!(file_name(&"ü".repeat(300)).len() <= 230);
        assert_eq!(clean_name("My <b>Phone</b>\n"), "My bPhone/b");
        assert!(valid_id(&"a".repeat(32)) && !valid_id("../x") && !valid_id(&"é".repeat(16)));
    }
}
