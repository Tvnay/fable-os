//! Installed apps, their icons, and the short lists the user keeps (dock, Start menu, recent).
use crate::draw::Look;
use std::{
    collections::{HashMap, HashSet},
    env, fs,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub id: String,
    pub name: String,
    pub exec: String,
    pub icon: String,
    pub wm_class: String,
    pub terminal: bool,
    pub shown: bool,
}

pub struct Apps {
    pub all: Vec<App>,
    pub dock: Vec<String>,
    pub start: Vec<String>,
    pub recent: Vec<String>,
    icons: HashMap<String, Option<(PathBuf, Look)>>,
}

pub use crate::theme::{config, data_dirs, home};

/// Reads one desktop file. `None` when it is not an app at all; apps that only hide themselves come back with `shown: false`.
pub fn parse(id: &str, text: &str, desktop: &str) -> Option<App> {
    let mut f: HashMap<&str, &str> = HashMap::new();
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == "[Desktop Entry]";
        } else if inside && let Some((k, v)) = line.split_once('=') {
            f.entry(k.trim()).or_insert(v.trim());
        }
    }
    let on = |k: &str| f.get(k) == Some(&"true");
    let lists = |k: &str| f.get(k).map(|v| v.split(';').any(|d| d == desktop));
    if f.get("Type") != Some(&"Application") {
        return None;
    }
    Some(App {
        id: id.into(),
        name: f.get("Name")?.to_string(),
        exec: f.get("Exec").copied().unwrap_or("").into(),
        icon: f.get("Icon").copied().unwrap_or("").into(),
        wm_class: f.get("StartupWMClass").copied().unwrap_or("").to_lowercase(),
        terminal: on("Terminal"),
        shown: !on("NoDisplay") && !on("Hidden") && f.contains_key("Exec") && lists("OnlyShowIn") != Some(false) && lists("NotShowIn") != Some(true),
    })
}

/// The Exec line as a shell command, without the %f, %u… placeholders.
pub fn command(exec: &str) -> String {
    let mut out = String::new();
    let mut c = exec.chars();
    while let Some(ch) = c.next() {
        match ch {
            '%' => {
                if c.next() == Some('%') {
                    out.push('%')
                }
            }
            ch => out.push(ch),
        }
    }
    out.trim().into()
}

/// Starts a shell command that outlives nothing but itself: own process group, no output, collected when done.
pub fn run(cmd: &str) {
    start(Command::new("sh").args(["-c", cmd]), cmd)
}
fn start(c: &mut Command, cmd: &str) {
    let child = c.current_dir(home()).stdin(Stdio::null()).stdout(Stdio::null()).process_group(0).spawn();
    match child {
        Ok(mut c) => drop(std::thread::spawn(move || c.wait())),
        Err(e) => eprintln!("fable-shell: {cmd}: {e}"),
    }
}

/// Opens something with a program of ours. The words are never read by a shell.
pub fn open(args: &[&str]) {
    start(Command::new(args[0]).args(&args[1..]), args[0])
}
/// Where the browser looks for these words.
pub fn web(words: &str) -> String {
    let safe: String = words.trim().bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    format!("https://search.brave.com/search?q={safe}")
}

/// An app Fable Store could install: where it comes from ("r", "f" or "a"), its name there, and how it looks.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub from: String,
    pub id: String,
    pub name: String,
    pub about: String,
    pub icon: String,
}
/// Asks Fable Store in a process of its own, because its catalogue is larger than this whole program.
pub fn offers(words: &str) -> Vec<Offer> {
    let out = Command::new("fable-store").args(["find", words]).stdin(Stdio::null()).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    read_offers(&out)
}
fn read_offers(text: &str) -> Vec<Offer> {
    text.lines()
        .filter_map(|l| {
            let mut f = l.split('\t').map(String::from);
            Some(Offer { from: f.next()?, id: f.next()?, name: f.next()?, about: f.next()?, icon: f.next()? })
        })
        .collect()
}

/// The name systemd gives an app that runs: "app-fable-ID-NUMBER.scope", where the ID may hold no "-".
fn unit(id: &str) -> String {
    let id: String = id.bytes().map(|b| if b.is_ascii_alphanumeric() || b"_.:".contains(&b) { (b as char).to_string() } else { format!("\\x{b:02x}") }).collect();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_micros());
    format!("--unit=app-fable-{id}-{now}.scope")
}

/// The size of an icon in the dock. The file can be edited by hand, so anything is possible in it.
pub fn dock_size() -> f32 {
    setting("dock-size").parse::<f32>().ok().filter(|n| n.is_finite()).unwrap_or(42.).clamp(30., 60.)
}

/// One of the small files that Fable Settings writes.
pub fn setting(name: &str) -> String {
    fs::read_to_string(config().join("fable-os").join(name)).unwrap_or_default().trim().into()
}
fn list(name: &str) -> Option<Vec<String>> {
    Some(fs::read_to_string(config().join("fable-os").join(name)).ok()?.lines().filter(|l| !l.is_empty()).map(Into::into).collect())
}
pub fn save(name: &str, ids: &[String]) {
    let dir = config().join("fable-os");
    let r = fs::create_dir_all(&dir).and_then(|_| fs::write(dir.join(name), ids.join("\n") + "\n"));
    if let Err(e) = r {
        eprintln!("fable-shell: cannot save {name}: {e}");
    }
}

/// The dock of the Plasma version of Fable OS, so moving over keeps it.
fn plasma_dock(text: &str) -> Vec<String> {
    let line = text.lines().filter_map(|l| l.strip_prefix("launchers=")).next_back().unwrap_or("");
    line.split(',')
        .filter_map(|l| match l {
            "preferred://browser" => Some("brave-browser".into()),
            "preferred://filemanager" | "applications:org.kde.dolphin.desktop" => Some("fable-files".into()),
            "applications:systemsettings.desktop" => Some("fable-settings".into()),
            l => Some(l.strip_prefix("applications:")?.strip_suffix(".desktop")?.into()),
        })
        .collect()
}

impl Apps {
    pub fn load() -> Self {
        let mut a = Apps { all: vec![], dock: vec![], start: vec![], recent: list("recent").unwrap_or_default(), icons: HashMap::new() };
        a.scan();
        let installed = |ids: &[&str]| ids.iter().filter(|i| a.get(i).is_some()).map(|i| i.to_string()).collect::<Vec<_>>();
        let dock = list("dock").unwrap_or_else(|| {
            let old = fs::read_to_string(config().join("plasma-org.kde.plasma.desktop-appletsrc")).map(|t| plasma_dock(&t)).unwrap_or_default();
            if old.is_empty() { installed(&["fable-files", "brave-browser", "trident", "fable-notes", "fable-store", "fable-settings"]) } else { old }
        });
        let start = list("start").unwrap_or_else(|| {
            let mut s = installed(&[
                "brave-browser", "com.anthropic.Claude", "fable-files", "fable-notes", "fable-stickies", "fable-store", "fable-settings", "trident", "org.kde.kate", "libreoffice-startcenter", "thunderbird",
                "org.mozilla.Thunderbird", "discord", "org.kde.gwenview", "org.kde.haruna", "vlc", "org.kde.kcalc", "org.kde.okular",
            ]);
            s.truncate(14);
            s
        });
        // Trident took over from Konsole. Pinning Konsole again still works.
        let ours = |mut l: Vec<String>| {
            if installed(&["trident"]).len() == 1 && !l.iter().any(|i| i == "trident") { l.iter_mut().filter(|i| *i == "org.kde.konsole").for_each(|i| *i = "trident".into()) }
            l
        };
        let (dock, start) = (ours(dock), ours(start));
        (a.dock, a.start) = (dock, start);
        a
    }

    pub fn scan(&mut self) {
        // "Fable:KDE" is for the wallet; KDE's own settings pages stay out of the launcher.
        let desktop = env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().split(':').next().unwrap_or_default().to_string();
        let (mut seen, mut all) = (HashSet::new(), vec![]);
        fn walk(root: &Path, dir: &Path, seen: &mut HashSet<String>, all: &mut Vec<App>, desktop: &str) {
            for e in fs::read_dir(dir).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(root, &p, seen, all, desktop);
                } else if p.extension().is_some_and(|x| x == "desktop")
                    && let Some(id) = p.strip_prefix(root).ok().and_then(|r| r.with_extension("").to_str().map(|s| s.replace('/', "-")))
                    && seen.insert(id.clone())
                    && let Ok(text) = fs::read_to_string(&p)
                {
                    all.extend(parse(&id, &text, desktop));
                }
            }
        }
        for d in data_dirs() {
            let root = d.join("applications");
            walk(&root, &root, &mut seen, &mut all, &desktop);
        }
        all.sort_by_key(|a| a.name.to_lowercase());
        if all != self.all {
            self.all = all;
            self.icons.clear();
        }
    }

    pub fn get(&self, id: &str) -> Option<&App> {
        self.all.iter().find(|a| a.id == id)
    }

    /// The app a window belongs to. Windows name themselves loosely, so try the usual spellings.
    pub fn of_window(&self, app_id: &str) -> Option<&App> {
        // Every sticky note has an id of its own, for the window manager to know its place by.
        let app_id = if app_id.starts_with("fable-stickies.") { "fable-stickies" } else { app_id };
        let low = app_id.to_lowercase();
        self.get(app_id).or_else(|| self.all.iter().find(|a| a.wm_class == low && !low.is_empty())).or_else(|| {
            let same = |a: &&App| a.id.to_lowercase() == low || a.id.rsplit('.').next().is_some_and(|l| l.to_lowercase() == low);
            self.all.iter().filter(|a| a.shown).find(same)
        })
    }

    pub fn search(&self, query: &str) -> Vec<&App> {
        let q = query.trim().to_lowercase();
        let mut hits: Vec<_> = self.all.iter().filter(|a| a.shown && a.name.to_lowercase().contains(&q)).collect();
        hits.sort_by_key(|a| !a.name.to_lowercase().starts_with(&q));
        hits
    }

    pub fn launch(&mut self, id: &str) {
        let Some(app) = self.get(id) else { return };
        let cmd = command(&app.exec);
        let cmd = if app.terminal { format!("trident -e {cmd}") } else { format!("exec {cmd}") };
        // In a place of its own the system knows whose processes these are, so a question can say which app asks.
        if std::env::var_os("XDG_RUNTIME_DIR").is_some_and(|d| Path::new(&d).join("systemd/private").exists()) {
            start(Command::new("systemd-run").args(["--user", "--scope", "--quiet", "--collect", &unit(id), "sh", "-c", &cmd]), &cmd)
        } else {
            run(&cmd)
        }
        self.recent.retain(|r| r != id);
        self.recent.insert(0, id.into());
        self.recent.truncate(12);
        save("recent", &self.recent);
    }

    pub fn toggle(&mut self, dock: bool, id: &str) {
        let (name, l) = if dock { ("dock", &mut self.dock) } else { ("start", &mut self.start) };
        match l.iter().position(|x| x == id) {
            Some(i) => drop(l.remove(i)),
            None => l.push(id.into()),
        }
        save(name, l);
    }

    pub fn icon(&mut self, name: &str) -> Option<(PathBuf, Look)> {
        if !self.icons.contains_key(name) {
            self.icons.insert(name.into(), find_icon(name));
        }
        self.icons[name].clone()
    }
}

fn find_icon(name: &str) -> Option<(PathBuf, Look)> {
    // Drawn as a tile already, or an icon the user wants untouched.
    const OWN: [&str; 4] = ["trident", "brave-browser", "brave-desktop", "echo-music"];
    let look = if name.starts_with("fable-") || OWN.contains(&name) { Look::Plain } else { Look::Tile };
    if name.starts_with('/') {
        return Path::new(name).exists().then(|| (name.into(), look));
    }
    if name.is_empty() {
        return None;
    }
    let bases = data_dirs();
    let find = |subs: &[&str]| {
        bases.iter().flat_map(|b| subs.iter().map(move |s| b.join(s))).flat_map(|d| [d.join(format!("{name}.svg")), d.join(format!("{name}.png"))]).find(|p| p.exists())
    };
    if let Some(p) = find(&["icons/FableOS/apps", "icons/FableOS/places", "icons/FableOS/mimetypes"]) {
        return Some((p, Look::Plain));
    }
    find(&[
        "icons/hicolor/scalable/apps", "icons/hicolor/512x512/apps", "icons/hicolor/256x256/apps", "icons/hicolor/192x192/apps", "icons/hicolor/128x128/apps",
        "icons/hicolor/96x96/apps", "icons/hicolor/64x64/apps", "icons/hicolor/48x48/apps", "icons/breeze-dark/apps/48", "icons/breeze/apps/48", "icons/breeze-dark/places/48",
        "icons/breeze-dark/devices/48", "icons/breeze-dark/preferences/32", "icons/breeze-dark/actions/32", "pixmaps", "icons/hicolor/32x32/apps",
    ])
    .map(|p| (p, look))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_a_running_app() {
        assert!(unit("brave-browser").starts_with("--unit=app-fable-brave\\x2dbrowser-") && unit("org.a.B").starts_with("--unit=app-fable-org.a.B-"));
    }
    #[test]
    fn words_for_the_web() {
        assert_eq!(web(" c++ & é "), "https://search.brave.com/search?q=c%2B%2B%20%26%20%C3%A9");
    }
    #[test]
    fn store_answers() {
        let o = read_offers("r\tgimp\tGIMP\tEdit images\t/x.png\nbroken line\nf\torg.x\tX\t\t\n");
        assert_eq!((o.len(), o[0].id.as_str(), o[1].icon.as_str()), (2, "gimp", ""));
    }
    #[test]
    fn desktop_files() {
        let t = "[Desktop Entry]\nType=Application\nName=Files\nName[de]=Dateien\nExec=dolphin %u\nIcon=x\nStartupWMClass=Dolphin\nOnlyShowIn=KDE;\n[Desktop Action new]\nName=New\nExec=bad\n";
        let a = parse("f", t, "Fable").unwrap();
        assert_eq!((a.name.as_str(), a.exec.as_str(), a.wm_class.as_str(), a.shown), ("Files", "dolphin %u", "dolphin", false));
        assert!(parse("f", t, "KDE").unwrap().shown);
        assert!(parse("f", "[Desktop Entry]\nType=Link\nName=x", "").is_none());
    }
    #[test]
    fn exec_lines() {
        assert_eq!(command("brave %U"), "brave");
        assert_eq!(command("sh -c \"echo 100%%\" %f"), "sh -c \"echo 100%\"");
    }
    #[test]
    fn dock_from_plasma() {
        let t = "[x]\nlaunchers=applications:old.desktop\nlaunchers=preferred://browser,applications:org.kde.konsole.desktop,file:///x\n";
        assert_eq!(plasma_dock(t), ["brave-browser", "org.kde.konsole"]);
    }
}
