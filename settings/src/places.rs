//! Languages, keyboard layouts and time zones, as this system knows them. Fable Settings and the installer both use it.
use std::{fs, path::Path};

/// Code and name of every language.
pub fn locales() -> Vec<(String, String)> {
    let mut l: Vec<(String, String)> = fs::read_to_string("/usr/share/i18n/SUPPORTED").unwrap_or_default().lines().filter_map(|l| {
        let code = l.strip_suffix(" UTF-8")?.trim();
        let base = code.trim_end_matches(".UTF-8");
        let text = fs::read(Path::new("/usr/share/i18n/locales").join(base)).ok()?;
        let text = String::from_utf8_lossy(&text);
        let find = |k: &str| text.lines().find_map(|l| l.strip_prefix(k)?.trim().strip_prefix('"')?.split('"').next().map(String::from)).filter(|s| !s.is_empty());
        let kind = base.split_once('@').map(|b| format!(", {}", b.1)).unwrap_or_default();
        Some((code.to_owned(), format!("{} ({}{kind})", find("language")?, find("territory")?)))
    }).collect();
    l.sort_by(|a, b| a.1.cmp(&b.1));
    l.dedup();
    l
}
/// Code and name of every keyboard layout.
pub fn layouts() -> Vec<(String, String)> {
    let t = fs::read_to_string("/usr/share/X11/xkb/rules/evdev.lst").unwrap_or_default();
    let mut l: Vec<(String, String)> = t.lines().skip_while(|l| *l != "! layout").skip(1).take_while(|l| !l.starts_with('!')).filter_map(|l| l.trim().split_once(' ').map(|(a, b)| (a.into(), b.trim().into()))).collect();
    l.sort_by(|a, b| a.1.cmp(&b.1));
    l
}
/// Country code and name of every time zone. A country's main zone comes first.
pub fn zones() -> Vec<(String, String)> {
    fs::read_to_string("/usr/share/zoneinfo/zone.tab").unwrap_or_default().lines().filter(|l| !l.starts_with('#')).filter_map(|l| { let mut p = l.split('\t'); Some((p.next()?.into(), p.nth(1)?.into())) }).collect()
}
