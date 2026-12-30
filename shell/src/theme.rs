//! The themes of Fable OS. The shell and Fable's apps all include this file, so they always agree.
use std::{env, fs, os::unix::ffi::OsStrExt, path::PathBuf};

pub struct Theme {
    pub id: &'static str,
    pub name: &'static str,
    /// Switches, sliders and what is selected. White text has to stay readable on it.
    pub accent: u32,
    /// The sidebar of a window, from top to bottom.
    pub side: [u32; 3],
}

pub const THEMES: [Theme; 6] = [
    Theme { id: "fable", name: "Fable", accent: 0xa04ba6, side: [0x63333d, 0x46263f, 0x34213a] },
    Theme { id: "ocean", name: "Ocean", accent: 0x1a74d2, side: [0x1f4f6d, 0x1c3855, 0x1a2744] },
    Theme { id: "forest", name: "Forest", accent: 0x2b8550, side: [0x2f5845, 0x23423a, 0x1b2f30] },
    Theme { id: "sunset", name: "Sunset", accent: 0xc04e1c, side: [0x733a2c, 0x5a2a3a, 0x3b2142] },
    Theme { id: "rose", name: "Rose", accent: 0xc93a6d, side: [0x6d304c, 0x52294a, 0x362342] },
    Theme { id: "graphite", name: "Graphite", accent: 0x687082, side: [0x41454f, 0x32353d, 0x26282e] },
];

pub fn home() -> PathBuf {
    env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}
pub fn config() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".config"))
}
pub fn data_dirs() -> Vec<PathBuf> {
    let own = env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local/share"));
    let dirs = env::var("XDG_DATA_DIRS").ok().filter(|s| !s.is_empty()).unwrap_or("/usr/local/share:/usr/share".into());
    std::iter::once(own).chain(dirs.split(':').map(PathBuf::from)).collect()
}

fn text(name: &str) -> String {
    fs::read_to_string(config().join("fable-os").join(name)).unwrap_or_default().trim().into()
}

/// The theme in use; Fable's own when nobody chose one.
pub fn current() -> &'static Theme {
    let id = text("theme");
    THEMES.iter().find(|t| t.id == id).unwrap_or(&THEMES[0])
}

/// The picture that belongs to a theme.
pub fn picture(t: &Theme) -> Option<PathBuf> {
    let file = if t.id == "fable" { "contents/images/2560x1440.png".into() } else { format!("themes/{}.jpg", t.id) };
    data_dirs().into_iter().map(|d| d.join("wallpapers/FableOS").join(&file)).find(|p| p.is_file())
}

/// The wallpaper in use.
pub fn wallpaper() -> Option<PathBuf> {
    Some(PathBuf::from(text("wallpaper"))).filter(|p| p.is_file()).or_else(|| picture(current()))
}

/// Calls `f` each time another theme is chosen. It sleeps in between.
pub fn watch(f: impl Fn(&'static Theme) + Send + 'static) {
    std::thread::spawn(move || {
        let dir = config().join("fable-os");
        let _ = fs::create_dir_all(&dir);
        let Ok(dir) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { return };
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
        if fd < 0 || unsafe { libc::inotify_add_watch(fd, dir.as_ptr(), libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO) } < 0 {
            return;
        }
        let (mut last, mut b) = (current().id, [0u8; 4096]);
        // What changed does not matter, only whether the theme is another one now.
        while unsafe { libc::read(fd, b.as_mut_ptr().cast(), b.len()) } > 0 {
            let t = current();
            if t.id != last {
                last = t.id;
                f(t);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn white_reads_on_every_accent() {
        for t in &THEMES {
            let part = |shift: u32| {
                let c = (t.accent >> shift & 255) as f32 / 255.;
                if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
            };
            let contrast = 1.05 / (0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0) + 0.05);
            assert!(contrast >= 4.5, "{}: {contrast}", t.name);
        }
    }
}
