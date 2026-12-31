//! What every app here needs.
#[allow(dead_code)] // the shell uses the rest
#[path = "../../shell/src/theme.rs"]
pub mod theme;

/// Includes an app's window and keeps its colours those of the chosen theme.
#[macro_export]
macro_rules! window {
    ($name:literal) => {
        #[allow(clippy::all)]
        mod ui { include!(concat!(env!("OUT_DIR"), "/", $name, ".rs")); }
        use ui::*;
        fn colours(ui: &App) {
            let paint = |ui: &App, t: &kit::theme::Theme| {
                let of = |c: u32| slint::Color::from_argb_encoded(0xff00_0000 | c);
                let c = ui.global::<C>();
                c.set_accent(of(t.accent));
                c.set_side_top(of(t.side[0]));
                c.set_side_low(of(t.side[2]));
            };
            paint(ui, kit::theme::current());
            let w = ui.as_weak();
            kit::theme::watch(move |t| { let _ = w.upgrade_in_event_loop(move |ui| paint(&ui, t)); });
        }
    };
}
/// "3.4 MB"
#[allow(dead_code)]
pub fn size(b: u64) -> String {
    let b = b as f64;
    if b < 1000. { format!("{b:.0} B") } else if b < 1e6 { format!("{:.0} kB", b / 1e3) } else if b < 1e9 { format!("{:.1} MB", b / 1e6) } else { format!("{:.1} GB", b / 1e9) }
}
/// Asks for files with Fable Files. Empty when nothing was chosen.
#[allow(dead_code)]
pub fn choose(args: &[&str]) -> Vec<std::path::PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let out = std::process::Command::new("fable-files").arg("--pick").args(args).output().map(|o| o.stdout).unwrap_or_default();
    out.split(|b| *b == 0).filter(|p| !p.is_empty()).map(|p| std::ffi::OsString::from_vec(p.to_vec()).into()).collect()
}
