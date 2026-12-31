//! Asks what an app may see. `fable-portal` starts it with the app's name, and sends one line for each thing: name, what it
//! belongs to and an icon, with tabs between. The numbers of the chosen lines are the answer.
#[path = "../kit.rs"]
#[macro_use]
mod kit;
window!("share");
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel};
use std::{io::Read, path::Path, rc::Rc};

fn thing(line: &str) -> Thing {
    let mut p = line.split('\t');
    let mut next = || p.next().unwrap_or_default();
    let (name, of, icon) = (next(), next(), next());
    let icon = if icon.is_empty() { None } else { Image::load_from_path(Path::new(icon)).ok() };
    Thing { name: name.into(), of: of.into(), own: icon.is_some(), icon: icon.unwrap_or_default(), on: false }
}

fn main() -> Result<(), slint::PlatformError> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let mut lines = String::new();
    let _ = std::io::stdin().read_to_string(&mut lines);
    let ui = App::new()?;
    slint::set_xdg_app_id("fable-share")?;
    colours(&ui);
    let many = words.iter().any(|w| w == "--many");
    ui.set_app(words.first().map_or("An app", String::as_str).into());
    ui.set_many(many);
    let list = Rc::new(VecModel::from_iter(lines.lines().map(thing)));
    ui.set_things(ModelRc::from(list.clone()));
    let (w, l) = (ui.as_weak(), list.clone());
    ui.on_pick(move |i| {
        for (n, mut t) in l.iter().enumerate().collect::<Vec<_>>() {
            let on = if n == i as usize { !t.on } else { t.on && many };
            if on != t.on { t.on = on; l.set_row_data(n, t) }
        }
        if let Some(ui) = w.upgrade() { ui.set_any(l.iter().any(|t| t.on)) }
    });
    // Closing the window is a no.
    ui.on_answer(move |yes| {
        if yes { for (i, _) in list.iter().enumerate().filter(|t| t.1.on) { println!("{i}") } }
        std::process::exit(!yes as i32)
    });
    ui.run()?;
    std::process::exit(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_lines() {
        let t = thing("A film\tFable Player\t/nowhere.svg");
        assert_eq!((t.name.as_str(), t.of.as_str(), t.own), ("A film", "Fable Player", false));
        assert_eq!(thing("").name.as_str(), "");
    }
}
