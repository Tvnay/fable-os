//! Settings files: Fable's own in `~/.config/fable-os`, and the window manager's.
use std::{fs, path::PathBuf};

pub fn home() -> PathBuf { std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default() }
fn config() -> PathBuf { std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home().join(".config"), PathBuf::from) }
pub fn dir() -> PathBuf { config().join("fable-os") }

pub fn text(name: &str) -> String { fs::read_to_string(dir().join(name)).unwrap_or_default().trim().into() }
pub fn flag(name: &str, usual: bool) -> bool { match text(name).as_str() { "on" => true, "off" => false, _ => usual } }
pub fn save(name: &str, text: &str) -> Result<(), String> { write(dir(), name, &format!("{text}\n")) }

/// Writes next to the file first, so nobody ever reads half of it.
fn write(dir: PathBuf, name: &str, text: &str) -> Result<(), String> {
    let part = dir.join(format!(".{name}.new"));
    fs::create_dir_all(&dir).and_then(|_| fs::write(&part, text)).and_then(|_| fs::rename(&part, dir.join(name))).map_err(|e| format!("Cannot save {name}: {e}"))
}

fn wm() -> PathBuf { config().join("cosmic/com.system76.CosmicComp/v1") }
/// The value of `key: value` in one of the window manager's files, without `Some(…)` and quotes.
fn field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let at = text.match_indices(key).find(|(i, _)| !text[..*i].ends_with(|c: char| c.is_alphanumeric() || c == '_') && text[i + key.len()..].starts_with(':'))?.0;
    let v = text[at + key.len() + 1..].trim_start();
    let v = v.strip_prefix("Some(").unwrap_or(v);
    let v = if let Some(s) = v.strip_prefix('"') { s.split('"').next()? } else { v.split([',', ')', '\n']).next()?.trim() };
    (v != "None").then_some(v)
}
fn quote(s: &str) -> String { format!("{s:?}") }

#[derive(Debug, PartialEq)]
pub struct Keyboard { pub layout: String, pub delay: u32, pub rate: u32, model: String, variant: String, options: String }
impl Keyboard {
    pub fn load() -> Self { Self::parse(&fs::read_to_string(wm().join("xkb_config")).unwrap_or_default()) }
    fn parse(t: &str) -> Self {
        let s = |k| field(t, k).unwrap_or("").to_owned();
        let n = |k, usual| field(t, k).and_then(|v| v.parse().ok()).unwrap_or(usual);
        Keyboard { layout: Some(s("layout")).filter(|l| !l.is_empty()).unwrap_or("us".into()), delay: n("repeat_delay", 600), rate: n("repeat_rate", 25), model: s("model"), variant: s("variant"), options: s("options") }
    }
    fn print(&self) -> String {
        // A variant belongs to its layout; `save` is only called with the layout it was read with, or a new one.
        let options = if self.options.is_empty() { "None".into() } else { format!("Some({})", quote(&self.options)) };
        format!("(\n    rules: \"\",\n    model: {},\n    layout: {},\n    variant: {},\n    options: {options},\n    repeat_delay: {},\n    repeat_rate: {},\n)\n", quote(&self.model), quote(&self.layout), quote(&self.variant), self.delay, self.rate)
    }
    pub fn save(mut self) -> Result<String, String> {
        if self.layout != Self::load().layout { self.variant.clear() }
        write(wm(), "xkb_config", &self.print()).map(|_| String::new())
    }
}

#[derive(Debug, PartialEq)]
pub struct Pointer { pub natural: bool, pub tap: bool, pub typing: bool, pub left: bool, pub speed: f64 }
pub enum Field { Natural(bool), Tap(bool), Typing(bool), Left(bool), Speed(f64) }
impl Pointer {
    pub fn load(pad: bool) -> Self { Self::parse(&fs::read_to_string(wm().join(name(pad))).unwrap_or_default()) }
    fn parse(t: &str) -> Self {
        let on = |t: &str, k, usual| field(t, k).map_or(usual, |v| v == "true");
        Pointer { natural: on(t, "natural_scroll", false), tap: on(t.split_once("tap_config").map_or("", |x| x.1), "enabled", true), typing: on(t, "disable_while_typing", true), left: on(t, "left_handed", false), speed: field(t, "speed").and_then(|v| v.parse().ok()).unwrap_or(0.) }
    }
    fn print(&self, pad: bool) -> String {
        let own = if pad { format!("\n    click_method: Some(Clickfinger),\n    disable_while_typing: Some({}),\n    tap_config: Some((\n        enabled: {},\n        button_map: Some(LeftRightMiddle),\n        drag: true,\n        drag_lock: false,\n    )),", self.typing, self.tap) } else { String::new() };
        let scroll = if pad { "Some(TwoFinger)" } else { "None" };
        format!("(\n    state: Enabled,\n    acceleration: Some((\n        profile: Some(Adaptive),\n        speed: {:?},\n    )),{own}\n    left_handed: Some({}),\n    scroll_config: Some((\n        method: {scroll},\n        natural_scroll: Some({}),\n        scroll_button: None,\n        scroll_factor: None,\n    )),\n)\n", self.speed.clamp(-1., 1.), self.left, self.natural)
    }
}
fn name(pad: bool) -> &'static str { if pad { "input_touchpad" } else { "input_default" } }
pub fn set_pointer(pad: bool, f: Field) -> Result<String, String> {
    let mut p = Pointer::load(pad);
    match f { Field::Natural(v) => p.natural = v, Field::Tap(v) => p.tap = v, Field::Typing(v) => p.typing = v, Field::Left(v) => p.left = v, Field::Speed(v) => p.speed = v }
    write(wm(), name(pad), &p.print(pad)).map(|_| String::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn pointer_survives_a_round_trip() {
        for pad in [true, false] {
            let p = Pointer { natural: true, tap: !pad, typing: !pad, left: true, speed: -0.25 };
            assert_eq!(Pointer::parse(&p.print(pad)), p);
        }
        assert_eq!(Pointer::parse(""), Pointer { natural: false, tap: true, typing: true, left: false, speed: 0. });
    }
    #[test] fn keyboard_survives_a_round_trip() {
        let k = Keyboard { layout: "in".into(), delay: 300, rate: 40, model: "pc104".into(), variant: "eng".into(), options: "caps:escape".into() };
        assert_eq!(Keyboard::parse(&k.print()), k);
        assert_eq!(Keyboard::parse("").layout, "us");
    }
}
