//! Shows a new person around, once. It is also an app, to see it again.
#[path = "../kit.rs"]
mod kit;
use slint::{ComponentHandle, Image, ModelRc, VecModel};
use std::{path::Path, process::Command};
window!("tour");

/// Icon, title, what it is, and the keys for it.
const PAGES: [(&str, &str, &str, &str); 7] = [
    ("trident", "Welcome to Fable OS", "A minute to see where things are. The arrow keys go back and forth.", ""),
    ("fable-apps", "The dock and your apps", "The dock is at the bottom. Its first icon opens all apps; just start typing to find one. Right-click an app to keep it in the dock.", "Super opens the apps"),
    ("fable-settings", "The bar at the top", "The sliders open Wi-Fi, sound, brightness and power. The date opens your notifications. The trident on the left has Settings, Lock and Shut Down.", "Super Esc locks the screen"),
    ("fable-notes", "The Dynamic Island", "The black shape in the middle shows music, calls, timers and news. Click it for more, or to start a timer.", ""),
    ("fable-files", "Your files", "Files keeps everything in one window. Drag, copy and paste work as you know them, and it opens and makes archives too.", "Super F opens Files"),
    ("fable-store", "More apps", "Fable Store has apps from Arch Linux, Flathub and the AUR in one list, and brings all updates.", ""),
    ("fable-view", "Make it yours", "Themes, wallpapers, the dock and the island all change in Settings. Print takes a picture of the screen.", "Super Q closes a window"),
];

fn icon(name: &str) -> Image {
    if name == "trident" { return Image::load_from_svg_data(include_bytes!("../../../installer/ui/trident.svg")).unwrap_or_default() }
    ["hicolor/scalable", "FableOS"].iter().map(|d| format!("/usr/share/icons/{d}/apps/{name}.svg")).find(|f| Path::new(f).exists()).and_then(|f| Image::load_from_path(Path::new(&f)).ok()).unwrap_or_default()
}
fn save(name: &str, text: &str) {
    let dir = kit::theme::config().join("fable-os");
    if let Err(e) = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(dir.join(name), text)) { eprintln!("fable-tour: {name}: {e}") }
}

fn main() -> Result<(), slint::PlatformError> {
    let ui = App::new()?;
    slint::set_xdg_app_id("fable-tour")?;
    colours(&ui);
    ui.set_pages(ModelRc::new(VecModel::from_iter(PAGES.map(|p| Page { icon: icon(p.0), title: p.1.into(), text: p.2.into(), keys: p.3.into() }))));
    ui.set_speaking(std::fs::read_to_string(kit::theme::config().join("fable-os/screen-reader")).is_ok_and(|t| t.trim() == "on"));
    let w = ui.as_weak();
    // The newest page is the one to hear.
    let mut old: Option<std::process::Child> = None;
    ui.on_read(move |text| {
        if let Some(mut c) = old.take() { let _ = c.kill(); let _ = c.wait(); }
        if w.upgrade().is_some_and(|ui| ui.get_speaking()) { old = Command::new("fable-shell").args(["say", &text]).spawn().ok(); }
    });
    ui.on_speak(|on| { save("screen-reader", if on { "on\n" } else { "off\n" }); let _ = Command::new("fable-shell").arg("reload").status(); });
    ui.on_done(|| { let _ = slint::quit_event_loop(); });
    // Seen or closed: it does not come back by itself.
    save("toured", "yes\n");
    ui.run()
}
