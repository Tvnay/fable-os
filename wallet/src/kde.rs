//! Copies what KDE's wallet holds. KDE's own wallet stays as it is.
use crate::store::{Attributes, Item};
use std::{collections::HashMap, time::{Duration, Instant}};
use zbus::{blocking::{Connection, Proxy}, zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value}};

/// KDE's service under the name it keeps when another program is the wallet of the desktop.
const KDE: &str = "org.kde.secretservicecompat";
const ROOT: &str = "/org/freedesktop/secrets";

pub fn there() -> bool {
    crate::data().join("kwalletd/kdewallet.kwl").exists() && std::path::Path::new("/usr/bin/kwalletd6").exists()
}

/// Everything in it, or an error: half a copy would look like a whole one.
pub fn read(patience: Duration) -> Result<Vec<Item>, String> {
    let end = Instant::now() + patience;
    let no = |e: zbus::Error| e.to_string();
    let bus = Connection::session().map_err(no)?;
    let at = |path: OwnedObjectPath, face: &'static str| Proxy::new(&bus, KDE, path, face).map_err(no);
    let service = at(ObjectPath::from_static_str_unchecked(ROOT).into(), "org.freedesktop.Secret.Service")?;
    let (_, session): (OwnedValue, OwnedObjectPath) = service.call("OpenSession", &("plain", Value::from(""))).map_err(no)?;
    let mut all = vec![];
    for c in service.get_property::<Vec<OwnedObjectPath>>("Collections").map_err(no)? {
        let col = at(c.clone(), "org.freedesktop.Secret.Collection")?;
        if col.get_property::<bool>("Locked").map_err(no)? {
            let (_, ask): (Vec<OwnedObjectPath>, OwnedObjectPath) = service.call("Unlock", &(vec![&c],)).map_err(no)?;
            if ask.as_str() != "/" {
                at(ask, "org.freedesktop.Secret.Prompt")?.call::<_, _, ()>("Prompt", &("",)).map_err(no)?;
            }
            while col.get_property::<bool>("Locked").map_err(no)? {
                if Instant::now() > end {
                    return Err("KDE's wallet did not open".into());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        for i in col.get_property::<Vec<OwnedObjectPath>>("Items").map_err(no)? {
            let item = at(i, "org.freedesktop.Secret.Item")?;
            let attributes: HashMap<String, String> = item.get_property("Attributes").map_err(no)?;
            let (_, _, secret, kind): (OwnedObjectPath, Vec<u8>, Vec<u8>, String) = item.call::<_, _, ((OwnedObjectPath, Vec<u8>, Vec<u8>, String),)>("GetSecret", &(&session,)).map(|r| r.0).or_else(|_| item.call("GetSecret", &(&session,))).map_err(no)?;
            let time = |n: &str| item.get_property::<u64>(n).unwrap_or(0);
            all.push(Item { id: 0, label: item.get_property("Label").map_err(no)?, attributes: attributes.into_iter().collect(), secret, kind, created: time("Created"), modified: time("Modified") });
        }
    }
    Ok(translate(all))
}

/// KDE files the keys of Chromium's relatives and of sandboxed apps in a way of its own; here they get the names they are looked for with.
/// Browsers ask for their name in small letters, Electron apps as it is written: the key is there under both.
fn translate(all: Vec<Item>) -> Vec<Item> {
    let mut out: Vec<Item> = vec![];
    let (mut theirs, mut plain) = (vec![], vec![]);
    for i in all {
        let word = |k: &str| i.attributes.get(k).cloned().unwrap_or_default();
        let (server, user) = (word("server"), word("user"));
        let names: Vec<Attributes> = if server == "xdg-desktop-portal" {
            vec![crate::portal(&user)]
        } else if let Some(a) = server.strip_suffix(" Keys").filter(|a| user == format!("{a} Safe Storage")) {
            [a.to_lowercase(), a.into()].map(|a| Attributes::from([("xdg:schema".into(), "chrome_libsecret_os_crypt_password_v2".into()), ("application".into(), a)])).into()
        } else {
            plain.push(i);
            continue;
        };
        theirs.extend(names.into_iter().map(|a| {
            let mut i = i.clone();
            i.attributes = a;
            i
        }));
    }
    // KDE's own come last and win: they are what the browser used until now.
    for i in plain.into_iter().chain(theirs) {
        out.retain(|o| o.attributes != i.attributes || i.attributes.is_empty());
        out.push(i);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browsers_find_the_key_they_used() {
        let item = |a: &[(&str, &str)], s: &str| Item { id: 0, label: String::new(), attributes: a.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), secret: s.into(), kind: String::new(), created: 0, modified: 0 };
        let schema = ("xdg:schema", "chrome_libsecret_os_crypt_password_v2");
        let all = translate(vec![
            item(&[("server", "Brave Keys"), ("user", "Brave Safe Storage"), ("type", "plaintext")], "real"),
            item(&[("application", "brave"), schema], "stray"),
            item(&[("service", "gh"), ("username", "me")], "token"),
            item(&[("server", "xdg-desktop-portal"), ("user", "com.anthropic.Claude")], "portal"),
            item(&[("server", "mail.example"), ("user", "me")], "mail"),
            item(&[("server", "Claude Keys"), ("user", "Claude Safe Storage"), ("type", "plaintext")], "app"),
        ]);
        let find = |a: &[(&str, &str)]| all.iter().filter(|i| i.attributes == item(a, "").attributes).map(|i| String::from_utf8_lossy(&i.secret).into_owned()).collect::<Vec<_>>();
        assert_eq!(find(&[("application", "brave"), schema]), ["real"]);
        assert_eq!(find(&[("application", "Claude"), schema]), ["app"]);
        assert_eq!((find(&[("service", "gh"), ("username", "me")]), find(&[("server", "mail.example"), ("user", "me")])), (vec!["token".into()], vec!["mail".into()]));
        assert!(all.iter().any(|i| i.attributes == crate::portal("com.anthropic.Claude")) && all.len() == 7);
    }
}
