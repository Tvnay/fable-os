mod ops;
#[allow(dead_code)] // the shell uses the rest
#[path = "../../shell/src/theme.rs"]
mod theme;

use ops::{Clash, Drive, Item, Res, Sort};
use slint::{ComponentHandle, DataTransfer, Image, Model, ModelRc, SharedString, VecModel, platform::Key};
use std::{cell::RefCell, collections::{HashMap, HashSet}, io::Write, path::{Path, PathBuf}, process::{Command, Stdio}, rc::Rc, sync::{Arc, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant, SystemTime}};

slint::include_modules!();

#[derive(Default)]
struct Tab { dir: PathBuf, back: Vec<PathBuf>, forward: Vec<PathBuf> }
struct Files { tabs: Vec<Tab>, tab: usize, items: Vec<Item>, picked: Vec<bool>, at: usize, anchor: usize, sort: Sort, down: bool, filter: String, seen: Option<SystemTime>, rows: Rc<VecModel<Row>> }
impl Files {
    fn new(dir: PathBuf) -> Self { Files { tabs: vec![Tab { dir, ..Default::default() }], tab: 0, items: vec![], picked: vec![], at: 0, anchor: 0, sort: Sort::Name, down: false, filter: String::new(), seen: None, rows: Default::default() } }
    fn dir(&self) -> &Path { &self.tabs[self.tab].dir }
    fn chosen(&self) -> Vec<PathBuf> { self.items.iter().zip(&self.picked).filter(|(i, p)| **p && !i.up).map(|(i, _)| i.path.clone()).collect() }
    fn only(&mut self, i: usize) { self.picked.fill(false); if let Some(p) = self.picked.get_mut(i) { *p = true } self.at = i; self.anchor = i }
}
enum Ask { Folder, Rename(PathBuf), Put { items: Vec<PathBuf>, dir: PathBuf, moving: bool }, Delete(Vec<PathBuf>), Empty, Info }
struct State {
    panes: [Files; 2], hidden: bool, drives: Vec<Drive>, drives_seen: String, places: Vec<PathBuf>, apps: Vec<PathBuf>,
    held: (Vec<PathBuf>, bool), undo: Vec<(PathBuf, PathBuf)>, ask: Option<Ask>, typed: (String, Option<Instant>), names: HashMap<String, String>, icons: HashMap<String, Image>,
}
struct Ctx { ui: App, s: RefCell<State>, stop: Arc<AtomicBool> }
thread_local! { static CTX: RefCell<Option<Rc<Ctx>>> = const { RefCell::new(None) }; }

/// Runs on the window's thread, from any thread.
fn colours(ui: &App, t: &theme::Theme) {
    let (c, of) = (ui.global::<C>(), |rgb: u32| slint::Color::from_argb_encoded(0xff00_0000 | rgb));
    c.set_accent(of(t.accent));
    c.set_side_top(of(t.side[0]));
    c.set_side_middle(of(t.side[1]));
    c.set_side_low(of(t.side[2]));
}
fn on_ui(f: impl FnOnce(&Rc<Ctx>) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || { let ctx = CTX.with_borrow(|c| c.clone()); if let Some(c) = ctx { f(&c) } });
}
fn strings<T: Into<SharedString>>(v: impl IntoIterator<Item = T>) -> ModelRc<SharedString> { ModelRc::new(VecModel::from_iter(v.into_iter().map(Into::into))) }
fn name(p: &Path) -> String { if p == ops::trash_dir() { return "Trash".into() } p.file_name().map_or("System".into(), |n| n.to_string_lossy().into_owned()) }
fn many(n: usize) -> String { if n == 1 { "1 item".into() } else { format!("{n} items") } }
fn what(v: &[PathBuf]) -> String { if let [one] = v { name(one) } else { many(v.len()) } }

/// Starts a program and forgets it.
fn start(cmd: &mut Command) {
    let label = cmd.get_program().to_string_lossy().into_owned();
    match cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        Ok(mut child) => { std::thread::spawn(move || if !child.wait().is_ok_and(|s| s.success()) { on_ui(move |c| c.say(&format!("{label} could not do that"), true)) }); }
        Err(e) => { let e = format!("{label}: {e}"); on_ui(move |c| c.say(&e, true)) }
    }
}
fn output(cmd: &str, args: &[&str]) -> String { Command::new(cmd).env("LC_ALL", "C.UTF-8").args(args).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default() }
/// The apps that open this kind of file, the usual one first.
fn apps_for(kind: &str) -> Vec<PathBuf> {
    let dirs: Vec<PathBuf> = std::iter::once(ops::data_home()).chain(std::env::var("XDG_DATA_DIRS").unwrap_or("/usr/local/share:/usr/share".into()).split(':').map(PathBuf::from)).collect();
    let mut seen = HashSet::new();
    output("gio", &["mime", kind]).split_whitespace().filter(|w| w.ends_with(".desktop") && seen.insert(w.to_string())).filter_map(|id| dirs.iter().map(|d| d.join("applications").join(id)).find(|p| p.is_file())).collect()
}
fn kind_of(p: &Path) -> String { output("gio", &["info", "-a", "standard::content-type", &p.to_string_lossy()]).split("standard::content-type: ").nth(1).unwrap_or("").trim().into() }
fn user_dir(key: &str) -> PathBuf {
    let conf = std::env::var_os("XDG_CONFIG_HOME").map_or(ops::home().join(".config"), PathBuf::from).join("user-dirs.dirs");
    std::fs::read_to_string(conf).unwrap_or_default().lines().find_map(|l| l.strip_prefix(&format!("XDG_{}_DIR=\"", key.to_uppercase()))?.strip_suffix('"').map(|v| v.strip_prefix("$HOME").map_or(PathBuf::from(v), |r| ops::home().join(r.trim_start_matches('/')))))
        .unwrap_or_else(|| ops::home().join(key))
}
fn clip(kind: &str, text: &str) -> bool {
    let child = Command::new("wl-copy").args(["-t", kind]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    child.is_ok_and(|mut c| c.stdin.take().is_some_and(|mut i| i.write_all(text.as_bytes()).is_ok()) && c.wait().is_ok_and(|s| s.success()))
}

impl State {
    /// `names` holds candidates from best to worst.
    fn icon(&mut self, names: &str) -> Image {
        if let Some(i) = self.icons.get(names) { return i.clone() }
        let dirs = [ops::data_home().join("icons/FableOS"), "/usr/share/icons/FableOS".into()];
        let found = names.split_whitespace().flat_map(|n| dirs.iter().flat_map(move |d| ["places", "mimetypes"].map(|k| d.join(k).join(format!("{n}.svg"))))).find(|p| p.is_file());
        let i = found.and_then(|p| Image::load_from_path(&p).ok()).unwrap_or_default();
        self.icons.insert(names.into(), i.clone());
        i
    }
    fn row(&mut self, i: &Item, picked: bool) -> Row {
        let names = if i.dir {
            let special = [("Desktop", "user-desktop"), ("Documents", "folder-documents"), ("Downloads", "folder-downloads"), ("Music", "folder-music"), ("Pictures", "folder-pictures"), ("Videos", "folder-videos"), ("Public", "folder-publicshare"), ("Templates", "folder-templates")];
            format!("{} folder", special.iter().find(|s| i.name == s.0 && i.path.parent() == Some(&ops::home())).map_or("folder", |s| s.1))
        } else {
            // "a.tar.gz" is looked up as tar.gz first, then as gz.
            let low = i.name.to_lowercase();
            let hit = low.match_indices('.').find_map(|(k, _)| self.names.get(&low[k + 1..]).cloned());
            format!("{} text-x-generic unknown", hit.unwrap_or_default())
        };
        let (stem, ending) = i.split();
        Row {
            icon: self.icon(&names), name: i.name.as_str().into(), stem: stem.into(), ending: ending.into(), dir: i.dir, picked, label: i.label as i32,
            size: if i.dir { "<DIR>".into() } else { ops::bytes(i.size).into() }, date: i.time.map(ops::date).unwrap_or_default().into(),
            faded: i.name.starts_with('.') && !i.up || self.held.1 && self.held.0.contains(&i.path),
        }
    }
}

impl Ctx {
    fn here(&self) -> usize { self.ui.get_active() as usize }
    fn dir(&self) -> PathBuf { self.s.borrow().panes[self.here()].dir().into() }
    fn chosen(&self) -> Vec<PathBuf> { self.s.borrow().panes[self.here()].chosen() }
    fn say(&self, text: &str, failed: bool) { self.ui.set_failed(failed); self.ui.set_status(text.into()) }
    fn side(&self, p: usize) -> Side { if p == 0 { self.ui.get_left() } else { self.ui.get_right() } }
    fn set_side(&self, p: usize, s: Side) { if p == 0 { self.ui.set_left(s) } else { self.ui.set_right(s) } }

    /// Reads the folder again. The selection stays with the files, or goes to `find`.
    fn load(&self, p: usize, find: Option<&Path>) {
        let mut s = self.s.borrow_mut();
        let hidden = s.hidden;
        let f = &mut s.panes[p];
        while !f.dir().is_dir() && f.tabs[f.tab].dir.pop() {}
        f.seen = f.dir().metadata().and_then(|m| m.modified()).ok();
        let (items, empty) = match ops::list(f.dir(), hidden, &f.filter, f.sort, f.down) {
            Ok(v) if v.iter().all(|i| i.up) => (v, if f.filter.is_empty() { "This folder is empty" } else { "Nothing here has that in its name" }.to_string()),
            Ok(v) => (v, String::new()),
            Err(e) => (f.dir().parent().map(|d| Item { path: d.into(), name: "..".into(), dir: true, up: true, ..Default::default() }).into_iter().collect(), format!("This folder cannot be read: {e}")),
        };
        let old: HashSet<PathBuf> = match find { Some(x) => [x.to_path_buf()].into(), None => f.chosen().into_iter().collect() };
        let at = find.map(Path::to_path_buf).or_else(|| f.items.get(f.at).map(|i| i.path.clone()));
        f.picked = items.iter().map(|i| !i.up && old.contains(&i.path)).collect();
        f.at = at.and_then(|a| items.iter().position(|i| i.path == a)).unwrap_or(f.at.min(items.len().saturating_sub(1)));
        f.anchor = f.at;
        f.items = items;
        let (at, dir) = (f.at, f.dir().to_path_buf());
        let tabs = strings(f.tabs.iter().map(|t| name(&t.dir)));
        let crumbs: Vec<String> = dir.ancestors().map(name).collect();
        let crumbs = strings(crumbs.into_iter().take(4).collect::<Vec<_>>().into_iter().rev());
        let (rows, tab, sort, down) = (f.rows.clone(), f.tab as i32, f.sort as i32, f.down);
        drop(s);
        self.set_side(p, Side { rows: ModelRc::from(rows), tabs, tab, crumbs, sort, down, foot: "".into(), empty: empty.into() });
        self.paint(p);
        if find.is_some() { self.ui.invoke_reveal(p as i32, at as i32) }
        if p == self.here() { self.around() }
    }
    /// Shows the rows as they are now; only rows that changed are drawn again.
    fn paint(&self, p: usize) {
        let mut s = self.s.borrow_mut();
        let (items, picked) = (std::mem::take(&mut s.panes[p].items), std::mem::take(&mut s.panes[p].picked));
        let new: Vec<Row> = items.iter().zip(&picked).map(|(i, k)| s.row(i, *k)).collect();
        let real = items.iter().filter(|i| !i.up);
        let (dirs, files) = (real.clone().filter(|i| i.dir).count(), real.clone().filter(|i| !i.dir).count());
        let on: Vec<&Item> = items.iter().zip(&picked).filter(|(i, k)| **k && !i.up).map(|x| x.0).collect();
        let sum = |v: &mut dyn Iterator<Item = &Item>| ops::bytes(v.filter(|i| !i.dir).map(|i| i.size).sum());
        let foot = format!("{files} file{}, {dirs} folder{}, {}", if files == 1 { "" } else { "s" }, if dirs == 1 { "" } else { "s" }, sum(&mut real.clone()));
        let foot = if on.is_empty() { foot } else { format!("{} selected, {}  ·  {foot}", many(on.len()), sum(&mut on.iter().copied())) };
        let (count, zip) = (on.len() as i32, matches!(on[..], [i] if !i.dir && ops::is_archive(&i.name)));
        let f = &mut s.panes[p];
        (f.items, f.picked) = (items, picked);
        let (rows, at) = (f.rows.clone(), f.at as i32);
        drop(s);
        if rows.row_count() == new.len() { for (i, r) in new.into_iter().enumerate() { if rows.row_data(i).as_ref() != Some(&r) { rows.set_row_data(i, r) } } } else { rows.set_vec(new) }
        if p == 0 { self.ui.set_left_current(at) } else { self.ui.set_right_current(at) }
        let mut side = self.side(p);
        side.foot = foot.into();
        self.set_side(p, side);
        if p == self.here() {
            self.ui.set_count(count);
            self.ui.set_archive(zip);
        }
    }
    /// What depends on the folder of the pane in use.
    fn around(&self) {
        let s = self.s.borrow();
        let f = &s.panes[self.here()];
        let (free, all) = ops::space(f.dir());
        self.ui.set_free(format!("Free {} / {}", ops::bytes(free), ops::bytes(all)).into());
        self.ui.set_used(if all == 0 { 0. } else { 1. - free as f32 / all as f32 });
        self.ui.set_path(f.dir().to_string_lossy().as_ref().into());
        self.ui.set_trash(f.dir() == ops::trash_dir());
        self.ui.set_can_back(!f.tabs[f.tab].back.is_empty());
        self.ui.set_can_forward(!f.tabs[f.tab].forward.is_empty());
        self.ui.set_can_undo(!s.undo.is_empty());
        let dir = f.dir().to_path_buf();
        drop(s);
        let v = self.ui.get_places();
        for (i, p) in self.s.borrow().places.iter().enumerate() { if let Some(mut r) = v.row_data(i) { let here = *p == dir; if r.here != here { r.here = here; v.set_row_data(i, r) } } }
    }
    fn places(&self) {
        let mut s = self.s.borrow_mut();
        let mut all: Vec<(String, &str, PathBuf)> = vec![("Home".into(), "user-home", ops::home())];
        for (key, icon) in [("Desktop", "user-desktop"), ("Documents", "folder-documents"), ("Download", "folder-downloads"), ("Music", "folder-music"), ("Pictures", "folder-pictures"), ("Videos", "folder-videos")] {
            let mut d = user_dir(key);
            if key == "Download" && !d.is_dir() { d = ops::home().join("Downloads") }
            if d.is_dir() && d != ops::home() { all.push((name(&d), icon, d)) }
        }
        all.push(("Trash".into(), "user-trash", ops::trash_dir()));
        let mut rows: Vec<Place> = all.iter().map(|(n, i, _)| Place { name: n.into(), icon: s.icon(i), mounted: true, ..Default::default() }).collect();
        s.places = all.into_iter().map(|a| a.2).collect();
        let icon = drive_icon();
        for d in s.drives.clone() {
            let root = d.mount.as_deref() == Some(Path::new("/"));
            rows.push(Place { name: d.name.into(), icon: icon.clone(), drive: true, mounted: d.mount.is_some(), eject: d.mount.is_some() && !root, here: false });
            s.places.push(d.mount.unwrap_or_default());
        }
        drop(s);
        self.ui.set_places(ModelRc::new(VecModel::from(rows)));
        self.around();
    }

    fn go(&self, p: usize, to: PathBuf, find: Option<&Path>) {
        if let Err(e) = std::fs::read_dir(&to) { return self.say(&format!("{} cannot be opened: {e}", name(&to)), true) }
        {
            let mut s = self.s.borrow_mut();
            let f = &mut s.panes[p];
            let t = &mut f.tabs[f.tab];
            if t.dir != to { let old = std::mem::replace(&mut t.dir, to); t.back.push(old); t.forward.clear() }
        }
        self.arrive(p, find);
    }
    fn arrive(&self, p: usize, find: Option<&Path>) {
        { let mut s = self.s.borrow_mut(); let f = &mut s.panes[p]; f.filter.clear(); f.picked.fill(false); f.at = 0 }
        self.ui.invoke_clear_filter();
        self.say("", false);
        self.load(p, find);
        if find.is_none() { self.ui.invoke_reveal(p as i32, 0) }
    }
    fn step(&self, back: bool) {
        let p = self.here();
        let from = {
            let mut s = self.s.borrow_mut();
            let f = &mut s.panes[p];
            let t = &mut f.tabs[f.tab];
            let Some(to) = (if back { &mut t.back } else { &mut t.forward }).pop() else { return };
            let old = std::mem::replace(&mut t.dir, to);
            (if back { &mut t.forward } else { &mut t.back }).push(old.clone());
            old
        };
        self.arrive(p, Some(&from));
    }
    fn up(&self, p: usize) { let d = self.s.borrow().panes[p].dir().to_path_buf(); if let Some(u) = d.parent() { self.go(p, u.into(), Some(&d)) } }
    fn focus(&self, p: usize) { if p != self.here() { self.ui.set_active(p as i32); self.ui.invoke_clear_filter(); self.paint(p); self.around() } }
    fn open(&self, p: usize, i: usize) {
        let Some(item) = self.s.borrow().panes[p].items.get(i).cloned() else { return };
        if item.up { self.up(p) } else if item.dir { self.go(p, item.path, None) } else { self.launch(&[item.path]) }
    }
    fn launch(&self, files: &[PathBuf]) { self.say(&format!("Opening {}…", what(files)), false); start(Command::new("gio").arg("open").args(files)) }

    /// Runs slow work beside the window, one piece at a time. The work returns what to say at the end.
    fn job(&self, work: impl FnOnce(&AtomicBool, &dyn Fn(String)) -> Res<String> + Send + 'static, then: impl FnOnce(&Rc<Ctx>) + Send + 'static) {
        if self.ui.get_busy() { return self.say("Still working. Wait for it, or cancel it first.", true) }
        self.stop.store(false, Ordering::Relaxed);
        self.ui.set_busy(true);
        let stop = self.stop.clone();
        std::thread::spawn(move || {
            let end = work(&stop, &|t| on_ui(move |c| if c.ui.get_busy() { c.say(&t, false) }));
            on_ui(move |c| {
                c.ui.set_busy(false);
                for p in 0..2 { c.load(p, None) }
                let ok = end.is_ok();
                then(c);
                match end { Ok(t) => c.say(&t, false), Err(e) => c.say(&e, true) }
                debug_assert!(ok || c.ui.get_failed());
            });
        });
    }
    /// Copies or moves into a folder, after asking what to do about names that are taken.
    fn put(&self, items: Vec<PathBuf>, dir: PathBuf, moving: bool) {
        if items.is_empty() { return }
        if self.ui.get_busy() { return self.say("Still working. Wait for it, or cancel it first.", true) }
        if dir == ops::trash_dir() { return if moving { self.trash(items) } else { self.say("Copies do not go to the trash", true) } }
        let taken = items.iter().filter(|p| p.parent() != Some(&dir) && dir.join(p.file_name().unwrap_or_default()).symlink_metadata().is_ok()).count();
        if taken == 0 { return self.put_now(items, dir, moving, Clash::Skip) }
        let title = if items.len() == 1 { format!("{} already exists in {}", name(&items[0]), name(&dir)) } else { format!("{taken} of {} already exist in {}", many(items.len()), name(&dir)) };
        self.ask(Ask::Put { items, dir, moving }, &title, "Replace moves the ones already there to the trash.", None, &["Keep Both", "Replace", "Skip"]);
    }
    fn put_now(&self, items: Vec<PathBuf>, dir: PathBuf, moving: bool, clash: Clash) {
        let done = Arc::new(std::sync::Mutex::new(vec![]));
        let moved = done.clone();
        self.job(move |stop, tell| {
            let (doing, did) = if moving { ("Moving", "Moved") } else { ("Copying", "Copied") };
            let (mut n, mut errors) = (0, vec![]);
            for (i, p) in items.iter().enumerate() {
                let size = p.symlink_metadata().map_or(0, |m| if m.is_file() { m.len() } else { 0 });
                let count = if items.len() > 1 { format!(" ({} of {})", i + 1, items.len()) } else { String::new() };
                tell(format!("{doing} {}{count}…", name(p)));
                let mut last = 0;
                let r = ops::place(p, &dir, moving, clash, stop, |so_far| { let pc = (so_far * 100).checked_div(size).unwrap_or(0); if pc != last { last = pc; tell(format!("{doing} {}{count}, {pc}%", name(p))) } });
                match r { Ok(Some(to)) => { n += 1; if moving { moved.lock().unwrap().push((to, p.clone())) } } Ok(None) => {} Err(e) => errors.push(e) }
                if stop.load(Ordering::Relaxed) { return Err(format!("Cancelled. {did} {} before that.", many(n))) }
            }
            match errors.len() { 0 => Ok(format!("{did} {} to {}", many(n), name(&dir))), 1 => Err(errors.remove(0)), k => Err(format!("{} (and {} more problems)", errors[0], k - 1)) }
        }, move |c| { let d = std::mem::take(&mut *done.lock().unwrap()); if !d.is_empty() { c.s.borrow_mut().undo = d; } c.around() });
    }
    fn trash(&self, items: Vec<PathBuf>) {
        if items.is_empty() { return }
        let gone = items.clone();
        self.job(move |_, _| ops::trash(&items).map(|_| format!("{} moved to the trash", what(&items))), move |c| { c.s.borrow_mut().undo = gone.into_iter().filter(|p| p.symlink_metadata().is_err()).filter_map(|p| Some((ops::in_trash(&p)?, p))).collect(); c.around() });
    }
    fn undo(&self) {
        let list = std::mem::take(&mut self.s.borrow_mut().undo);
        if list.is_empty() { return }
        self.job(move |stop, _| { for (now, before) in list.iter().rev() { if now.parent() == Some(&ops::trash_dir()) { ops::put_back(now)? } else { ops::put(now, before, true, stop, |_| ())? } } Ok(format!("{} back where it was", many(list.len()))) }, |c| c.around());
    }

    fn ask(&self, a: Ask, title: &str, text: &str, field: Option<&str>, buttons: &[&str]) {
        self.s.borrow_mut().ask = Some(a);
        self.ui.set_ask_text(text.into());
        self.ui.set_ask_field(field.is_some());
        self.ui.set_ask_buttons(strings(buttons.iter().copied()));
        self.ui.set_ask(title.into());
        self.ui.invoke_ask_focus(field.unwrap_or("").into());
    }
    fn answer(&self, i: i32, text: &str) {
        let Some(a) = self.s.borrow_mut().ask.take() else { return };
        self.ui.set_ask("".into());
        self.ui.set_ask_field(false);
        self.ui.invoke_focus_list();
        let (p, dir) = (self.here(), self.dir());
        if i < 0 { return }
        match a {
            Ask::Folder => {
                if text.trim().is_empty() || text == "." || text == ".." || text.contains('/') { return self.say("A name cannot be empty or contain /", true) }
                match std::fs::create_dir(dir.join(text)) { Ok(()) => self.load(p, Some(&dir.join(text))), Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => self.say(&format!("{text} already exists"), true), Err(e) => self.say(&format!("Could not make the folder: {e}"), true) }
            }
            Ask::Rename(from) => match ops::rename(&from, text) { Ok(to) => { if to != from { self.s.borrow_mut().undo = vec![(to.clone(), from)] } self.load(p, Some(&to)) } Err(e) => self.say(&e, true) },
            Ask::Put { items, dir, moving } => self.put_now(items, dir, moving, [Clash::KeepBoth, Clash::Replace, Clash::Skip][i as usize]),
            Ask::Delete(items) => self.job(move |_, tell| { tell("Deleting…".into()); for i in &items { ops::delete(i)? } Ok(format!("{} deleted", what(&items))) }, |_| ()),
            Ask::Empty => self.job(|_, tell| {
                tell("Emptying the trash…".into());
                for e in std::fs::read_dir(ops::trash_dir()).into_iter().flatten().flatten() { ops::delete(&e.path())? }
                Ok("The trash is empty".into())
            }, |_| ()),
            Ask::Info => {}
        }
    }
    fn info(&self) {
        let items = self.chosen();
        if items.is_empty() { return }
        let mut text = format!("Folder: {}", self.dir().display());
        if let [one] = &items[..] {
            text += &format!("\nKind: {}", if one.is_dir() { "Folder".into() } else { kind_of(one) });
            if let Ok(m) = one.symlink_metadata() {
                use std::os::unix::fs::PermissionsExt;
                if let Ok(t) = m.modified() { text += &format!("\nModified: {}", ops::date(t)) }
                let bits = m.permissions().mode();
                let may = |s: u32| ["nothing", "run", "write", "write, run", "read", "read, run", "read, write", "read, write, run"][(bits >> s & 7) as usize];
                text += &format!("\nOwner may: {}\nEveryone else may: {}", may(6), may(0));
            }
            if let Ok(to) = std::fs::read_link(one) { text += &format!("\nLink to: {}", to.display()) }
        }
        self.ask(Ask::Info, &what(&items), &format!("{text}\nSize: counting…"), None, &[]);
        self.ui.set_ask_buttons(strings(["Close"]));
        std::thread::spawn(move || {
            let out = Command::new("du").args(["-scB1", "--apparent-size", "--"]).args(&items).stderr(Stdio::null()).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
            let n = out.lines().last().and_then(|l| l.split_whitespace().next()?.parse().ok()).unwrap_or(0);
            on_ui(move |c| if matches!(c.s.borrow().ask, Some(Ask::Info)) { c.ui.set_ask_text(format!("{text}\nSize: {}", ops::bytes(n)).into()) });
        });
    }
    fn hold(&self, cut: bool) {
        let items = self.chosen();
        if items.is_empty() { return }
        clip("text/uri-list", &items.iter().map(|p| format!("file://{}\r\n", ops::encode(p))).collect::<String>());
        self.say(&format!("{} ready to paste", what(&items)), false);
        self.s.borrow_mut().held = (items, cut);
        for p in 0..2 { self.paint(p) }
    }
    fn paste(&self) {
        let held = self.s.borrow().held.clone();
        let out = Command::new("wl-paste").args(["-n", "-t", "text/uri-list"]).stderr(Stdio::null()).output().ok().filter(|o| o.status.success());
        let files: Vec<PathBuf> = out.map_or(held.0.clone(), |o| String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.trim().strip_prefix("file://")).map(|l| ops::decode(&l[l.find('/').unwrap_or(0)..])).collect());
        if files.is_empty() { return self.say("There are no files to paste", true) }
        let cut = held.1 && files == held.0;
        if cut { self.s.borrow_mut().held = Default::default() }
        self.put(files, self.dir(), cut);
    }
    fn run(&self, text: &str) {
        let (text, dir) = (text.trim(), self.dir());
        if text.is_empty() { return }
        let to = match text.strip_prefix('~') { Some(r) if r.is_empty() || r.starts_with('/') => ops::home().join(r.trim_start_matches('/')), _ => dir.join(text) };
        if let Ok(to) = to.canonicalize() && to.is_dir() { return self.go(self.here(), to, None) }
        let shell = std::env::var("SHELL").unwrap_or("/bin/sh".into());
        start(Command::new("konsole").arg("--workdir").arg(dir).args(["--hold", "-e", &shell, "-c", text]));
    }

    fn act(&self, what_to_do: &str) {
        let (p, items) = (self.here(), self.chosen());
        match what_to_do {
            "back" => self.step(true),
            "forward" => self.step(false),
            "reload" => { self.places(); for p in 0..2 { self.load(p, None) } }
            "hidden" => { let h = !self.ui.get_hidden(); self.ui.set_hidden(h); self.s.borrow_mut().hidden = h; for p in 0..2 { self.load(p, None) } }
            "two" => { let two = !self.ui.get_two(); self.ui.set_two(two); if !two { self.focus(0) } }
            "terminal" => start(Command::new("konsole").arg("--workdir").arg(self.dir())),
            "open" => { let s = self.s.borrow(); let f = &s.panes[p]; let one = f.picked.iter().position(|x| *x); drop(s); if items.len() == 1 { self.open(p, one.unwrap()) } else if !items.is_empty() { self.launch(&items) } }
            "edit" => {
                let files: Vec<_> = items.into_iter().filter(|f| f.is_file()).collect();
                match apps_for("text/plain").first() { _ if files.is_empty() => self.say("Only files can be edited", true), Some(a) => start(Command::new("gio").arg("launch").arg(a).args(&files)), None => self.say("There is no text editor. Fable Store has some.", true) }
            }
            "copy-over" | "move-over" => { let to = self.s.borrow().panes[1 - p].dir().to_path_buf(); if self.ui.get_two() { if to == self.dir() { self.say("Both panes show the same folder. Open the target in the other pane.", true) } else { self.put(items, to, what_to_do == "move-over") } } }
            "mkdir" => self.ask(Ask::Folder, "New folder", "", Some("New Folder"), &["Create"]),
            "rename" => if let [one] = &items[..] { self.ask(Ask::Rename(one.clone()), &format!("Rename {}", name(one)), "", Some(&name(one)), &["Rename"]) },
            "trash" => self.trash(items),
            "delete" => if !items.is_empty() { let t = format!("Delete {} forever?", what(&items)); self.ask(Ask::Delete(items), &t, "This cannot be undone.", None, &["Delete"]) },
            "empty" => self.ask(Ask::Empty, "Empty the trash?", "Everything in it is deleted forever. This cannot be undone.", None, &["Empty Trash"]),
            "put-back" => self.job(move |_, _| { for i in &items { ops::put_back(i)? } Ok(format!("{} back where it was", many(items.len()))) }, |_| ()),
            "compress" => { let dir = self.dir(); if !items.is_empty() { self.job(move |stop, tell| { tell(format!("Compressing {}…", what(&items))); ops::compress(&items, &dir, stop).map(|z| format!("Made {}", name(&z))) }, |_| ()) } }
            "extract" => { let dir = self.dir(); if let [one] = &items[..] { let one = one.clone(); self.job(move |stop, tell| { tell(format!("Extracting {}…", name(&one))); ops::extract(&one, &dir, stop).map(|d| format!("Extracted to {}", name(&d))) }, |_| ()) } }
            "cut" | "copy" => self.hold(what_to_do == "cut"),
            "paste" => self.paste(),
            "paths" | "names" => { let t = items.iter().map(|i| if what_to_do == "names" { name(i) } else { i.to_string_lossy().into_owned() }).collect::<Vec<_>>().join("\n"); if clip("text/plain", &t) { self.say(&format!("Copied the {} of {}", if what_to_do == "names" { "name" } else { "path" }, many(items.len())), false) } }
            "info" => self.info(),
            "undo" => self.undo(),
            "cancel" => self.stop.store(true, Ordering::Relaxed),
            _ => if self.ui.get_busy() { self.say("Still working. Wait for it, or cancel it first.", true) } else { let _ = slint::quit_event_loop(); },
        }
    }
    fn tab(&self, p: usize, i: i32) {
        { let mut s = self.s.borrow_mut(); let f = &mut s.panes[p]; if i < 0 { let dir = f.dir().to_path_buf(); f.tabs.push(Tab { dir, ..Default::default() }); f.tab = f.tabs.len() - 1 } else { f.tab = (i as usize).min(f.tabs.len() - 1) } }
        self.focus(p);
        self.arrive(p, None);
    }
    fn close_tab(&self, p: usize, i: usize) {
        { let mut s = self.s.borrow_mut(); let f = &mut s.panes[p]; if f.tabs.len() < 2 { return } f.tabs.remove(i); if f.tab > i || f.tab == f.tabs.len() { f.tab -= 1 } }
        self.arrive(p, None);
    }
    fn press(&self, p: usize, i: i32, ctrl: bool, shift: bool) {
        self.focus(p);
        {
            let mut s = self.s.borrow_mut();
            let f = &mut s.panes[p];
            if i < 0 { if !ctrl && !shift { f.picked.fill(false) } } else {
                let i = i as usize;
                if i >= f.items.len() { return }
                if shift { let (a, b) = (f.anchor.min(i), f.anchor.max(i)); for (k, x) in f.picked.iter_mut().enumerate() { *x = (a..=b).contains(&k) } f.at = i }
                else if ctrl { f.picked[i] ^= true; f.at = i; f.anchor = i }
                else if !f.picked[i] || f.items[i].up { f.only(i) }
            }
        }
        self.paint(p);
        let one = self.chosen();
        let apps = if let [one] = &one[..] && one.is_file() { apps_for(&kind_of(one)) } else { vec![] };
        self.ui.set_apps(strings(apps.iter().map(|a| std::fs::read_to_string(a).ok().and_then(|t| t.lines().find_map(|l| l.strip_prefix("Name=")).map(String::from)).unwrap_or(name(a)))));
        self.s.borrow_mut().apps = apps;
    }
    /// After a press without dragging: a plain click on one of several selected items selects only that one.
    fn click(&self, p: usize, i: usize, ctrl: bool, shift: bool) {
        if ctrl || shift || self.chosen().len() < 2 { return }
        self.s.borrow_mut().panes[p].only(i);
        self.paint(p);
    }
    fn key(&self, text: &str, ctrl: bool, shift: bool) -> bool {
        let is = |k: Key| SharedString::from(k) == text;
        if self.ui.get_ask() != "" {
            // Enter never deletes: that takes a click on the button.
            let safe = matches!(self.s.borrow().ask, Some(Ask::Put { .. } | Ask::Info));
            if is(Key::Escape) { self.answer(-1, "") } else if is(Key::Return) && safe { self.answer(0, "") }
            return true;
        }
        let p = self.here();
        if ctrl {
            let a = match text.to_lowercase().as_str() {
                "c" if shift => "paths", "c" => "copy", "x" => "cut", "v" => "paste", "z" => "undo", "h" => "hidden", "r" => "reload", "i" => "info", "q" => "close", "n" if shift => "mkdir",
                "t" => { self.tab(p, -1); return true }
                "w" => { let (n, t) = { let s = self.s.borrow(); (s.panes[p].tabs.len(), s.panes[p].tab) }; if n > 1 { self.close_tab(p, t) } else { self.act("close") } return true }
                "f" => { self.ui.invoke_focus_filter(); return true }
                "l" => { self.ui.invoke_focus_command(); return true }
                "a" => { { let mut s = self.s.borrow_mut(); let f = &mut s.panes[p]; f.picked = f.items.iter().map(|i| !i.up).collect(); } self.paint(p); return true }
                _ => return false,
            };
            self.act(a);
            return true;
        }
        let cols = if p == 0 { self.ui.get_left_cols() } else { self.ui.get_right_cols() } as isize;
        let by = if is(Key::UpArrow) { -cols } else if is(Key::DownArrow) { cols } else if is(Key::PageUp) { -12 * cols } else if is(Key::PageDown) { 12 * cols } else if is(Key::Home) { -1 << 40 } else if is(Key::End) { 1 << 40 }
            else if cols > 1 && is(Key::LeftArrow) { -1 } else if cols > 1 && is(Key::RightArrow) { 1 } else { 0 };
        if by != 0 { let (at, n) = { let s = self.s.borrow(); (s.panes[p].at as isize, s.panes[p].items.len() as isize) }; if n > 0 { self.to(p, (at + by).clamp(0, n - 1) as usize, shift) } return true }
        if is(Key::Tab) || is(Key::Backtab) { if self.ui.get_two() { self.focus(1 - p) } }
        else if is(Key::Return) { let at = self.s.borrow().panes[p].at; if self.chosen().len() > 1 { self.act("open") } else { self.open(p, at) } }
        else if is(Key::Backspace) { self.up(p) }
        else if is(Key::F2) { self.act("rename") } else if is(Key::F3) { self.act("open") } else if is(Key::F4) { self.act("edit") } else if is(Key::F5) { self.act("copy-over") } else if is(Key::F6) { self.act("move-over") } else if is(Key::F7) { self.act("mkdir") }
        else if is(Key::F8) || is(Key::Delete) { self.act(if shift || self.ui.get_trash() { "delete" } else { "trash" }) }
        else if is(Key::Escape) { self.press(p, -1, false, false); self.say("", false) }
        else if text == " " && self.s.borrow().typed.1.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) { let at = self.s.borrow().panes[p].at; self.press(p, at as i32, true, false) }
        else if text.chars().all(|c| !c.is_control() && !('\u{e000}'..='\u{f8ff}').contains(&c)) && !text.is_empty() {
            // Typing goes to the next name that starts that way.
            let hit = {
                let mut s = self.s.borrow_mut();
                if s.typed.1.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) { s.typed.0.clear() }
                s.typed.0 += &text.to_lowercase();
                s.typed.1 = Some(Instant::now());
                let (want, f) = (&s.typed.0, &s.panes[p]);
                let from = f.at + (want.chars().count() == 1) as usize;
                (0..f.items.len()).map(|k| (from + k) % f.items.len()).find(|k| !f.items[*k].up && f.items[*k].name.to_lowercase().starts_with(want.as_str()))
            };
            if let Some(i) = hit { self.to(p, i, false) }
        } else { return false }
        true
    }
    fn to(&self, p: usize, i: usize, shift: bool) {
        if shift { self.press(p, i as i32, false, true) } else { self.s.borrow_mut().panes[p].only(i); self.paint(p) }
        self.ui.invoke_reveal(p as i32, i as i32);
    }
    fn take(&self, p: usize, i: i32, copy: bool) {
        let items = self.chosen();
        let to = { let s = self.s.borrow(); let f = &s.panes[p]; if i < 0 { f.dir().to_path_buf() } else { let Some(x) = f.items.get(i as usize) else { return }; x.path.clone() } };
        if items.contains(&to) || (!copy && items.iter().all(|x| x.parent() == Some(&to))) { return }
        self.put(items, to, !copy);
    }
    fn place(&self, i: usize) {
        let p = self.here();
        let (to, node) = { let s = self.s.borrow(); let first = s.places.len() - s.drives.len(); (s.places[i].clone(), i.checked_sub(first).map(|k| s.drives[k].node.clone())) };
        if to == ops::trash_dir() { let _ = std::fs::create_dir_all(&to); }
        if !to.as_os_str().is_empty() { return self.go(p, to, None) }
        let Some(node) = node else { return };
        let n = node.clone();
        self.job(move |_, tell| { tell("Connecting the drive…".into()); drive("mount", &n) }, move |c| { c.find_drives(); let m = c.s.borrow().drives.iter().find(|d| d.node == node).and_then(|d| d.mount.clone()); if let Some(m) = m { c.go(p, m, None) } });
    }
    fn eject(&self, i: usize) {
        let (node, mount) = { let s = self.s.borrow(); let d = &s.drives[i - (s.places.len() - s.drives.len())]; (d.node.clone(), d.mount.clone().unwrap_or_default()) };
        // A pane that shows the drive would keep it busy.
        for p in 0..2 { if self.s.borrow().panes[p].dir().starts_with(&mount) { self.go(p, ops::home(), None) } }
        self.job(move |_, tell| { tell("Finishing the last writes…".into()); drive("unmount", &node) }, |c| c.find_drives());
    }
    fn find_drives(&self) { let d = ops::drives(); self.s.borrow_mut().drives = d; self.places() }
    /// Once a second: has a folder on screen or the list of drives changed?
    fn tick(&self) {
        for p in 0..2 {
            let old = { let s = self.s.borrow(); let f = &s.panes[p]; f.dir().metadata().and_then(|m| m.modified()).ok() != f.seen };
            if old { self.load(p, None) }
        }
        let now = ["/proc/self/mounts", "/proc/partitions"].map(|f| std::fs::read_to_string(f).unwrap_or_default()).concat();
        if now != self.s.borrow().drives_seen { self.s.borrow_mut().drives_seen = now; self.find_drives() }
    }
}
fn drive(what: &str, node: &str) -> Res<String> {
    let o = Command::new("udisksctl").args([what, "-b", node]).stdin(Stdio::null()).output().map_err(|e| format!("udisksctl: {e}"))?;
    if o.status.success() { Ok(if what == "mount" { String::new() } else { "You can take the drive out now".into() }) } else { Err(String::from_utf8_lossy(&o.stderr).rsplit(": ").next().unwrap_or("").trim().into()) }
}
fn svg(s: &str) -> Image { Image::load_from_svg_data(format!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'>{s}</svg>").as_bytes()).unwrap_or_default() }
fn drive_icon() -> Image { svg("<rect x='2' y='5' width='20' height='14' rx='3' fill='#d5d7de'/><rect x='2' y='13' width='20' height='6' rx='3' fill='#9a9da8'/><circle cx='18' cy='16' r='1.300' fill='#32d74b'/>") }

fn main() -> Result<(), slint::PlatformError> {
    let mut args = std::env::args_os().skip(1).map(|a| { let s = a.to_string_lossy(); let p = s.strip_prefix("file://").map_or(PathBuf::from(&a), |u| ops::decode(&u[u.find('/').unwrap_or(0)..])); p.canonicalize().unwrap_or(p) });
    let first = args.next().unwrap_or_else(ops::home);
    // "Show in folder" hands over a file: open its folder with the file selected.
    let (left, find) = if first.is_dir() { (first, None) } else { (first.parent().filter(|d| d.is_dir()).map_or_else(ops::home, Path::to_path_buf), Some(first)) };
    let right = args.next().filter(|d| d.is_dir()).unwrap_or_else(|| user_dir("Desktop"));
    let right = if right.is_dir() { right } else { ops::home() };

    let ui = App::new()?;
    slint::set_xdg_app_id("fable-files")?;
    colours(&ui, theme::current());
    theme::watch(|t| on_ui(move |c| colours(&c.ui, t)));
    ui.set_dots(ModelRc::new(VecModel::from_iter(["none", "#ff5f57", "#ff9f0a", "#ffd60a", "#32d74b", "#0a84ff", "#bf5af2", "#98989d"].map(|c| svg(&format!("<circle cx='12' cy='12' r='8' fill='{c}'/>"))))));
    // A drag needs something to carry before the press; what is dropped is the selection.
    let mut d = DataTransfer::default();
    d.set_user_data(Rc::new(()));
    ui.set_data(d);
    let s = State { panes: [Files::new(left), Files::new(right)], hidden: false, drives: vec![], drives_seen: String::new(), places: vec![], apps: vec![], held: Default::default(), undo: vec![], ask: None, typed: Default::default(), names: ops::icon_names(), icons: HashMap::new() };
    let ctx = Rc::new(Ctx { ui, s: RefCell::new(s), stop: Default::default() });
    CTX.set(Some(ctx.clone()));
    let ui = &ctx.ui;
    macro_rules! on { ($set:ident, |$c:ident $(, $a:ident)*| $body:expr) => {{ let w = Rc::downgrade(&ctx); ui.$set(move |$($a),*| if let Some($c) = w.upgrade() { $body } else { Default::default() }) }} }
    on!(on_act, |c, a| c.act(&a));
    on!(on_key, |c, t, ctrl, shift| c.key(&t, ctrl, shift));
    on!(on_tab, |c, p, i| c.tab(p as usize, i));
    on!(on_close_tab, |c, p, i| c.close_tab(p as usize, i as usize));
    on!(on_crumb, |c, p, i| { let to = { let s = c.s.borrow(); let d = s.panes[p as usize].dir(); let n = d.ancestors().count().min(4); d.ancestors().nth(n - 1 - i as usize).map(Path::to_path_buf) }; c.focus(p as usize); if let Some(to) = to { c.go(p as usize, to, None) } });
    on!(on_sort, |c, p, k| { { let mut s = c.s.borrow_mut(); let f = &mut s.panes[p as usize]; let k = [Sort::Name, Sort::Ending, Sort::Size, Sort::Date][k as usize]; f.down = f.sort == k && !f.down; f.sort = k; } c.load(p as usize, None) });
    on!(on_press, |c, p, i, ctrl, shift| c.press(p as usize, i, ctrl, shift));
    on!(on_click, |c, p, i, ctrl, shift| c.click(p as usize, i as usize, ctrl, shift));
    on!(on_open, |c, p, i| c.open(p as usize, i as usize));
    on!(on_take, |c, p, i, copy| c.take(p as usize, i, copy));
    on!(on_place, |c, i| c.place(i as usize));
    on!(on_eject, |c, i| c.eject(i as usize));
    on!(on_filter, |c, t| { let p = c.here(); c.s.borrow_mut().panes[p].filter = t.into(); c.load(p, None) });
    on!(on_run, |c, t| c.run(&t));
    on!(on_open_with, |c, i| { let a = c.s.borrow().apps.get(i as usize).cloned(); if let Some(a) = a { start(Command::new("gio").arg("launch").arg(a).args(c.chosen())) } });
    on!(on_label, |c, l| { let r: Res = c.chosen().iter().try_for_each(|p| ops::set_label(p, l as usize)); c.load(c.here(), None); if let Err(e) = r { c.say(&e, true) } });
    on!(on_answer, |c, i, t| c.answer(i, &t));
    let w = Rc::downgrade(&ctx);
    ui.window().on_close_requested(move || match w.upgrade() {
        Some(c) if c.ui.get_busy() => { c.act("close"); slint::CloseRequestResponse::KeepWindowShown }
        _ => slint::CloseRequestResponse::HideWindow,
    });
    ctx.load(1, None);
    ctx.load(0, find.as_deref());
    ctx.tick();
    let (timer, w) = (slint::Timer::default(), Rc::downgrade(&ctx));
    timer.start(slint::TimerMode::Repeated, Duration::from_secs(1), move || if let Some(c) = w.upgrade() { c.tick() });
    ui.invoke_focus_list();
    ui.run()?;
    CTX.set(None);
    Ok(())
}
