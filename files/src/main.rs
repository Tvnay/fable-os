#[allow(dead_code)] // the shell uses the rest
#[path = "../../shell/src/dnd.rs"]
mod dnd;
mod convert;
mod ops;
#[allow(dead_code)] // the shell uses the rest
#[path = "../../shell/src/theme.rs"]
mod theme;

use dnd::{Dnd, Drag};
use i_slint_core::{input::BackendDragEvent, items::{AllowedDragActions, DragAction, DropEvent}, window::WindowInner};
use ops::{Clash, Drive, Item, Res, Sort};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use slint::{ComponentHandle, DataTransfer, Image, Model, ModelRc, SharedString, VecModel, platform::Key};
use std::{cell::RefCell, collections::{HashMap, HashSet}, io::Write, os::unix::ffi::OsStrExt, path::{Path, PathBuf}, process::{Command, Stdio}, rc::Rc, sync::{Arc, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant, SystemTime}};
use wayland_client::{Connection, Proxy, backend::{Backend, ObjectId}, protocol::wl_surface::WlSurface};

slint::include_modules!();

#[derive(Default)]
struct Tab { dir: PathBuf, back: Vec<PathBuf>, forward: Vec<PathBuf> }
struct Files { tabs: Vec<Tab>, tab: usize, items: Vec<Item>, picked: Vec<bool>, before: Vec<bool>, at: usize, anchor: usize, sort: Sort, down: bool, filter: String, seen: Option<SystemTime>, rows: Rc<VecModel<Row>> }
impl Files {
    fn new(dir: PathBuf) -> Self { Files { tabs: vec![Tab { dir, ..Default::default() }], tab: 0, items: vec![], picked: vec![], before: vec![], at: 0, anchor: 0, sort: Sort::Name, down: false, filter: String::new(), seen: None, rows: Default::default() } }
    fn dir(&self) -> &Path { &self.tabs[self.tab].dir }
    fn chosen(&self) -> Vec<PathBuf> { self.items.iter().zip(&self.picked).filter(|(i, p)| **p && !i.up).map(|(i, _)| i.path.clone()).collect() }
    fn only(&mut self, i: usize) { self.picked.fill(false); if let Some(p) = self.picked.get_mut(i) { *p = true } self.at = i; self.anchor = i }
}
enum Ask { Folder, Rename(PathBuf), Put { items: Vec<PathBuf>, dir: PathBuf, moving: bool }, Delete(Vec<PathBuf>), Empty, Info, Over(PathBuf) }
/// Another program asks for files: the window only chooses them.
#[derive(Clone, Copy, PartialEq)]
enum Pick { Open, Many, Folder, Save }
struct State {
    pick: Option<Pick>, suit: Vec<String>, picks: Vec<PathBuf>,
    pane: Files, hidden: bool, drives: Vec<Drive>, drives_seen: String, places: Vec<PathBuf>, apps: Vec<PathBuf>, formats: Vec<&'static str>,
    held: (Vec<PathBuf>, bool), undo: Vec<(PathBuf, PathBuf)>, ask: Option<Ask>, typed: (String, Option<Instant>), names: HashMap<String, String>, icons: HashMap<String, Image>,
}
struct Ctx { ui: App, s: RefCell<State>, stop: Arc<AtomicBool>, dnd: RefCell<Option<(Dnd, WlSurface)>>, dropped: RefCell<Option<Vec<PathBuf>>> }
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
        let names = ops::icons_of(i, &self.names);
        let (stem, ending) = i.split();
        Row {
            icon: self.icon(&names), name: i.name.as_str().into(), stem: stem.into(), ending: ending.into(), dir: i.dir, picked, label: i.label as i32,
            size: if i.dir { "<DIR>".into() } else { ops::bytes(i.size).into() }, date: i.time.map(ops::date).unwrap_or_default().into(),
            faded: i.name.starts_with('.') && !i.up || self.held.1 && self.held.0.contains(&i.path),
        }
    }
}

impl Ctx {
    fn dir(&self) -> PathBuf { self.s.borrow().pane.dir().into() }
    fn chosen(&self) -> Vec<PathBuf> { self.s.borrow().pane.chosen() }
    fn say(&self, text: &str, failed: bool) { self.ui.set_failed(failed); self.ui.set_status(text.into()) }

    /// Reads the folder again. The selection stays with the files, or goes to `find`.
    fn load(&self, find: Option<&Path>) {
        let mut s = self.s.borrow_mut();
        let hidden = s.hidden;
        let (suit, names) = (s.suit.clone(), if s.suit.is_empty() { HashMap::new() } else { s.names.clone() });
        let only_dirs = s.pick == Some(Pick::Folder);
        let f = &mut s.pane;
        while !f.dir().is_dir() && f.tabs[f.tab].dir.pop() {}
        f.seen = f.dir().metadata().and_then(|m| m.modified()).ok();
        let (items, empty) = match ops::list(f.dir(), hidden, &f.filter, f.sort, f.down).map(|mut v| { v.retain(|i| i.dir || !only_dirs && ops::fits(&i.name, &suit, &names)); v }) {
            Ok(v) if v.iter().all(|i| i.up) => (v, if f.filter.is_empty() { if only_dirs { "No folders in here" } else if suit.is_empty() { "This folder is empty" } else { "Nothing here to choose" } } else { "Nothing here has that in its name" }.to_string()),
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
        self.ui.set_side(Side { rows: ModelRc::from(rows), tabs, tab, crumbs, sort, down, foot: "".into(), empty: empty.into() });
        self.paint();
        if find.is_some() { self.ui.invoke_reveal(at as i32) }
        self.around();
    }
    /// Shows the rows as they are now; only rows that changed are drawn again.
    fn paint(&self) {
        let mut s = self.s.borrow_mut();
        let (items, picked) = (std::mem::take(&mut s.pane.items), std::mem::take(&mut s.pane.picked));
        let new: Vec<Row> = items.iter().zip(&picked).map(|(i, k)| s.row(i, *k)).collect();
        let real = items.iter().filter(|i| !i.up);
        let (dirs, files) = (real.clone().filter(|i| i.dir).count(), real.clone().filter(|i| !i.dir).count());
        let on: Vec<&Item> = items.iter().zip(&picked).filter(|(i, k)| **k && !i.up).map(|x| x.0).collect();
        let sum = |v: &mut dyn Iterator<Item = &Item>| ops::bytes(v.filter(|i| !i.dir).map(|i| i.size).sum());
        let foot = format!("{files} file{}, {dirs} folder{}, {}", if files == 1 { "" } else { "s" }, if dirs == 1 { "" } else { "s" }, sum(&mut real.clone()));
        let foot = if on.is_empty() { foot } else { format!("{} selected, {}  ·  {foot}", many(on.len()), sum(&mut on.iter().copied())) };
        let (count, zip) = (on.len() as i32, matches!(on[..], [i] if !i.dir && ops::is_archive(&i.name)));
        let f = &mut s.pane;
        (f.items, f.picked) = (items, picked);
        let (rows, at) = (f.rows.clone(), f.at as i32);
        drop(s);
        if rows.row_count() == new.len() { for (i, r) in new.into_iter().enumerate() { if rows.row_data(i).as_ref() != Some(&r) { rows.set_row_data(i, r) } } } else { rows.set_vec(new) }
        self.ui.set_current(at);
        let mut side = self.ui.get_side();
        side.foot = foot.into();
        self.ui.set_side(side);
        self.ui.set_count(count);
        self.ui.set_archive(zip);
    }
    /// What depends on the folder of the pane in use.
    fn around(&self) {
        let s = self.s.borrow();
        let f = &s.pane;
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
            let mut d = ops::user_dir(key);
            if key == "Download" && !d.is_dir() { d = ops::home().join("Downloads") }
            if d.is_dir() && d != ops::home() { all.push((name(&d), icon, d)) }
        }
        all.push(("Trash".into(), "user-trash", ops::trash_dir()));
        let mut rows: Vec<Place> = all.iter().map(|(n, i, _)| Place { name: n.into(), icon: s.icon(i), mounted: true, ..Default::default() }).collect();
        s.places = all.into_iter().map(|a| a.2).collect();
        let icon = drive_icon();
        for d in s.drives.clone() {
            let root = d.mount.as_deref() == Some(Path::new("/"));
            let icon = if d.node.starts_with(ops::PHONE) { phone_icon() } else { icon.clone() };
            rows.push(Place { name: d.name.into(), icon, drive: true, mounted: d.mount.is_some(), eject: d.mount.is_some() && !root, here: false });
            s.places.push(d.mount.unwrap_or_default());
        }
        drop(s);
        self.ui.set_places(ModelRc::new(VecModel::from(rows)));
        self.around();
    }

    fn go(&self, to: PathBuf, find: Option<&Path>) {
        if let Err(e) = std::fs::read_dir(&to) { return self.say(&format!("{} cannot be opened: {e}", name(&to)), true) }
        {
            let mut s = self.s.borrow_mut();
            let f = &mut s.pane;
            let t = &mut f.tabs[f.tab];
            if t.dir != to { let old = std::mem::replace(&mut t.dir, to); t.back.push(old); t.forward.clear() }
        }
        self.arrive(find);
    }
    fn arrive(&self, find: Option<&Path>) {
        { let mut s = self.s.borrow_mut(); let f = &mut s.pane; f.filter.clear(); f.picked.fill(false); f.at = 0 }
        self.ui.invoke_clear_filter();
        self.say("", false);
        self.load(find);
        if find.is_none() { self.ui.invoke_reveal(0) }
    }
    fn step(&self, back: bool) {
        let from = {
            let mut s = self.s.borrow_mut();
            let f = &mut s.pane;
            let t = &mut f.tabs[f.tab];
            let Some(to) = (if back { &mut t.back } else { &mut t.forward }).pop() else { return };
            let old = std::mem::replace(&mut t.dir, to);
            (if back { &mut t.forward } else { &mut t.back }).push(old.clone());
            old
        };
        self.arrive(Some(&from));
    }
    fn up(&self) { let d = self.s.borrow().pane.dir().to_path_buf(); if let Some(u) = d.parent() { self.go(u.into(), Some(&d)) } }
    fn open(&self, i: usize) {
        let Some(item) = self.s.borrow().pane.items.get(i).cloned() else { return };
        if item.up { self.up() } else if item.dir { self.go(item.path, None) } else if self.s.borrow().pick.is_some() { self.choose(&item.name) }
        // Without an app for archives, opening one unpacks it into a folder next to it.
        else if ops::is_archive(&item.name) && apps_for("application/zip").is_empty() { self.act("extract") } else { self.launch(&[item.path]) }
    }
    /// The button at the bottom of a window that chooses files for another program. `name` is for saving.
    fn choose(&self, name: &str) {
        let Some(pick) = self.s.borrow().pick else { return };
        let (dir, items) = (self.dir(), self.chosen());
        match pick {
            Pick::Save => {
                if name.trim().is_empty() || name == "." || name == ".." || name.contains('/') { return self.say("A name cannot be empty or contain /", true) }
                let to = dir.join(name);
                if to.is_dir() { return self.go(to, None) }
                if to.symlink_metadata().is_ok() { return self.ask(Ask::Over(to), &format!("{name} already exists"), "Replace it with the new one?", None, &["Replace"]) }
                self.finish(vec![to])
            }
            Pick::Folder => match &items[..] { [] => self.finish(vec![dir]), [one] => self.finish(vec![one.clone()]), _ => self.say("Choose one folder", true) },
            _ if items.is_empty() => self.say("Choose a file first", true),
            _ if items.len() == 1 && items[0].is_dir() => self.go(items[0].clone(), None),
            _ if items.iter().any(|i| i.is_dir()) => self.say("Folders cannot be chosen here", true),
            _ => self.finish(items),
        }
    }
    fn finish(&self, picks: Vec<PathBuf>) { self.s.borrow_mut().picks = picks; let _ = slint::quit_event_loop(); }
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
                c.load(None);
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
        let text = if ops::on_phone(&dir) { "Replace deletes the ones already there forever, because phones have no trash." } else { "Replace moves the ones already there to the trash." };
        self.ask(Ask::Put { items, dir, moving }, &title, text, None, &["Keep Both", "Replace", "Skip"]);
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
        if items.iter().any(|p| ops::on_phone(p)) { return self.delete(items) }
        let gone = items.clone();
        self.job(move |_, _| ops::trash(&items).map(|_| format!("{} moved to the trash", what(&items))), move |c| { c.s.borrow_mut().undo = gone.into_iter().filter(|p| p.symlink_metadata().is_err()).filter_map(|p| Some((ops::in_trash(&p)?, p))).collect(); c.around() });
    }
    fn delete(&self, items: Vec<PathBuf>) {
        let t = format!("Delete {} forever?", what(&items));
        self.ask(Ask::Delete(items), &t, "This cannot be undone.", None, &["Delete"])
    }
    /// Makes the selected files again as another kind, each beside the old one.
    fn convert(&self, i: usize) {
        let Some(to) = self.s.borrow().formats.get(i).copied() else { return };
        let files: Vec<PathBuf> = self.chosen().into_iter().filter(|f| !convert::is(f, to)).collect();
        let last = Arc::new(std::sync::Mutex::new(None));
        let made = last.clone();
        self.job(move |stop, tell| {
            let mut errors = vec![];
            for f in &files {
                let doing = format!("Making {} from {}…", to.to_uppercase(), name(f));
                tell(doing.clone());
                let mut before = 0;
                match convert::convert(f, to, stop, |n| if n / 1_000_000 > before { before = n / 1_000_000; tell(format!("{doing} {}", ops::bytes(n))) }) { Ok(p) => *made.lock().unwrap() = Some(p), Err(e) => errors.push(e) }
                if stop.load(Ordering::Relaxed) { return Err("Cancelled".into()) }
            }
            match (errors.len(), &*made.lock().unwrap()) { (0, Some(p)) if files.len() == 1 => Ok(format!("Made {}", name(p))), (0, _) => Ok(format!("Made {} as {}", many(files.len()), to.to_uppercase())), (1, _) => Err(errors.remove(0)), (k, _) => Err(format!("{} (and {} more problems)", errors[0], k - 1)) }
        }, move |c| if let Some(p) = &*last.lock().unwrap() { c.load(Some(p)) });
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
        let dir = self.dir();
        if i < 0 { return }
        match a {
            Ask::Folder => {
                if text.trim().is_empty() || text == "." || text == ".." || text.contains('/') { return self.say("A name cannot be empty or contain /", true) }
                match std::fs::create_dir(dir.join(text)) { Ok(()) => self.load(Some(&dir.join(text))), Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => self.say(&format!("{text} already exists"), true), Err(e) => self.say(&format!("Could not make the folder: {e}"), true) }
            }
            Ask::Rename(from) => match ops::rename(&from, text) { Ok(to) => { if to != from { self.s.borrow_mut().undo = vec![(to.clone(), from)] } self.load(Some(&to)) } Err(e) => self.say(&e, true) },
            Ask::Put { items, dir, moving } => self.put_now(items, dir, moving, [Clash::KeepBoth, Clash::Replace, Clash::Skip][i as usize]),
            Ask::Delete(items) => self.job(move |_, tell| { tell("Deleting…".into()); for i in &items { ops::delete(i)? } Ok(format!("{} deleted", what(&items))) }, |_| ()),
            Ask::Empty => self.job(|_, tell| {
                tell("Emptying the trash…".into());
                for e in std::fs::read_dir(ops::trash_dir()).into_iter().flatten().flatten() { ops::delete(&e.path())? }
                Ok("The trash is empty".into())
            }, |_| ()),
            Ask::Info => {}
            Ask::Over(to) => self.finish(vec![to]),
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
        self.paint();
    }
    fn paste(&self) {
        let held = self.s.borrow().held.clone();
        let out = Command::new("wl-paste").args(["-n", "-t", "text/uri-list"]).stderr(Stdio::null()).output().ok().filter(|o| o.status.success());
        let files: Vec<PathBuf> = out.map_or(held.0.clone(), |o| dnd::files(&String::from_utf8_lossy(&o.stdout)));
        if files.is_empty() { return self.say("There are no files to paste", true) }
        let cut = held.1 && files == held.0;
        if cut { self.s.borrow_mut().held = Default::default() }
        self.put(files, self.dir(), cut);
    }
    fn run(&self, text: &str) {
        let (text, dir) = (text.trim(), self.dir());
        if text.is_empty() { return }
        let to = match text.strip_prefix('~') { Some(r) if r.is_empty() || r.starts_with('/') => ops::home().join(r.trim_start_matches('/')), _ => dir.join(text) };
        if let Ok(to) = to.canonicalize() && to.is_dir() { return self.go(to, None) }
        let shell = std::env::var("SHELL").unwrap_or("/bin/sh".into());
        start(Command::new("trident").arg("--workdir").arg(dir).args(["--hold", "-e", &shell, "-c", text]));
    }

    fn act(&self, what_to_do: &str) {
        let items = self.chosen();
        if self.s.borrow().pick.is_some() && !["back", "forward", "reload", "hidden", "mkdir", "info", "open", "close"].contains(&what_to_do) { return }
        match what_to_do {
            "back" => self.step(true),
            "forward" => self.step(false),
            "reload" => { self.places(); self.load(None) }
            "hidden" => { let h = !self.ui.get_hidden(); self.ui.set_hidden(h); self.s.borrow_mut().hidden = h; self.load(None) }
            "phone" => start(Command::new("fab-connekt").args(&items)),
            "terminal" => start(Command::new("trident").arg("--workdir").arg(self.dir())),
            "open" if self.s.borrow().pick.is_some() => self.choose(&self.ui.get_pick_name()),
            "open" => { let s = self.s.borrow(); let f = &s.pane; let one = f.picked.iter().position(|x| *x); drop(s); if items.len() == 1 { self.open(one.unwrap()) } else if !items.is_empty() { self.launch(&items) } }
            "edit" => {
                let files: Vec<_> = items.into_iter().filter(|f| f.is_file()).collect();
                match apps_for("text/plain").first() { _ if files.is_empty() => self.say("Only files can be edited", true), Some(a) => start(Command::new("gio").arg("launch").arg(a).args(&files)), None => self.say("There is no text editor. Fable Store has some.", true) }
            }
            "mkdir" => self.ask(Ask::Folder, "New folder", "", Some("New Folder"), &["Create"]),
            "rename" => if let [one] = &items[..] { self.ask(Ask::Rename(one.clone()), &format!("Rename {}", name(one)), "", Some(&name(one)), &["Rename"]) },
            "trash" => self.trash(items),
            "delete" => if !items.is_empty() { self.delete(items) },
            "empty" => self.ask(Ask::Empty, "Empty the trash?", "Everything in it is deleted forever. This cannot be undone.", None, &["Empty Trash"]),
            "put-back" => self.job(move |_, _| { for i in &items { ops::put_back(i)? } Ok(format!("{} back where it was", many(items.len()))) }, |_| ()),
            "compress" => { let dir = self.dir(); if !items.is_empty() { self.job(move |stop, tell| { tell(format!("Compressing {}…", what(&items))); ops::compress(&items, &dir, stop).map(|z| format!("Made {}", name(&z))) }, |_| ()) } }
            "extract" => { let dir = self.dir(); if let [one] = &items[..] { let one = one.clone(); self.job(move |stop, tell| { tell(format!("Extracting {}…", name(&one))); ops::extract(&one, &dir, stop).map(|d| format!("Extracted to {}", name(&d))) }, |_| ()) } }
            "move-to" => if !items.is_empty() {
                let (dir, title) = (self.dir(), format!("Move {} to…", what(&items)));
                std::thread::spawn(move || {
                    let out = std::env::current_exe().and_then(|me| Command::new(me).args(["--pick", "folder", "--button", "Move Here", "--title", &title]).arg(dir).stderr(Stdio::null()).output());
                    match out {
                        Ok(o) => if let Some(to) = o.stdout.strip_suffix(&[0]) { let to = PathBuf::from(std::ffi::OsStr::from_bytes(to)); on_ui(move |c| c.put(items, to, true)) },
                        Err(e) => on_ui(move |c| c.say(&format!("Could not ask for a folder: {e}"), true)),
                    }
                });
            },
            "cut" | "copy" => self.hold(what_to_do == "cut"),
            "paste" => self.paste(),
            "paths" | "names" => { let t = items.iter().map(|i| if what_to_do == "names" { name(i) } else { i.to_string_lossy().into_owned() }).collect::<Vec<_>>().join("\n"); if clip("text/plain", &t) { self.say(&format!("Copied the {} of {}", if what_to_do == "names" { "name" } else { "path" }, many(items.len())), false) } }
            "info" => self.info(),
            "undo" => self.undo(),
            "cancel" => self.stop.store(true, Ordering::Relaxed),
            _ => if self.ui.get_busy() { self.say("Still working. Wait for it, or cancel it first.", true) } else { let _ = slint::quit_event_loop(); },
        }
    }
    fn tab(&self, i: i32) {
        { let mut s = self.s.borrow_mut(); let f = &mut s.pane; if i < 0 { let dir = f.dir().to_path_buf(); f.tabs.push(Tab { dir, ..Default::default() }); f.tab = f.tabs.len() - 1 } else { f.tab = (i as usize).min(f.tabs.len() - 1) } }
        self.arrive(None);
    }
    fn close_tab(&self, i: usize) {
        { let mut s = self.s.borrow_mut(); let f = &mut s.pane; if f.tabs.len() < 2 { return } f.tabs.remove(i); if f.tab > i || f.tab == f.tabs.len() { f.tab -= 1 } }
        self.arrive(None);
    }
    fn press(&self, i: i32, ctrl: bool, shift: bool) {
        let many = matches!(self.s.borrow().pick, None | Some(Pick::Many));
        let (ctrl, shift) = (ctrl && many, shift && many);
        {
            let mut s = self.s.borrow_mut();
            let f = &mut s.pane;
            f.before = f.picked.clone();
            if i < 0 { if !ctrl && !shift { f.picked.fill(false) } } else {
                let i = i as usize;
                if i >= f.items.len() { return }
                if shift { let (a, b) = (f.anchor.min(i), f.anchor.max(i)); for (k, x) in f.picked.iter_mut().enumerate() { *x = (a..=b).contains(&k) } f.at = i }
                else if ctrl { f.picked[i] ^= true; f.at = i; f.anchor = i }
                else if !f.picked[i] || f.items[i].up { f.only(i) }
            }
        }
        self.paint();
        let one = self.chosen();
        if self.s.borrow().pick.is_some() { if let [f] = &one[..] && f.is_file() { self.ui.set_pick_name(name(f).into()) } return }
        let apps = if let [one] = &one[..] && one.is_file() { apps_for(&kind_of(one)) } else { vec![] };
        self.ui.set_apps(strings(apps.iter().map(|a| std::fs::read_to_string(a).ok().and_then(|t| t.lines().find_map(|l| l.strip_prefix("Name=")).map(String::from)).unwrap_or(name(a)))));
        let formats = if self.ui.get_trash() { vec![] } else { convert::formats(&one) };
        let slices = formats.iter().enumerate().map(|(i, f)| { let (path, (x, y)) = convert::part(i, formats.len()); Slice { name: f.to_uppercase().into(), path: path.into(), x, y } });
        self.ui.set_slices(ModelRc::new(VecModel::from_iter(slices)));
        let mut s = self.s.borrow_mut();
        (s.apps, s.formats) = (apps, formats);
    }
    /// After a press without dragging: a plain click on one of several selected items selects only that one.
    fn click(&self, i: usize, ctrl: bool, shift: bool) {
        if ctrl || shift || self.chosen().len() < 2 { return }
        self.s.borrow_mut().pane.only(i);
        self.paint();
    }
    fn key(&self, text: &str, ctrl: bool, shift: bool) -> bool {
        let is = |k: Key| SharedString::from(k) == text;
        if self.ui.get_ask() != "" {
            // Enter never deletes: that takes a click on the button.
            let safe = matches!(self.s.borrow().ask, Some(Ask::Put { .. } | Ask::Info));
            if is(Key::Escape) { self.answer(-1, "") } else if is(Key::Return) && safe { self.answer(0, "") }
            return true;
        }
        if ctrl {
            let a = match text.to_lowercase().as_str() {
                "c" if shift => "paths", "c" => "copy", "x" => "cut", "v" => "paste", "z" => "undo", "h" => "hidden", "r" => "reload", "i" => "info", "q" => "close", "n" if shift => "mkdir",
                "t" => { self.tab(-1); return true }
                "w" => { let (n, t) = { let s = self.s.borrow(); (s.pane.tabs.len(), s.pane.tab) }; if n > 1 { self.close_tab(t) } else { self.act("close") } return true }
                "f" => { self.ui.invoke_focus_filter(); return true }
                "l" => { self.ui.invoke_focus_command(); return true }
                "a" if self.s.borrow().pick.is_some_and(|p| p != Pick::Many) => return true,
                "a" => { { let mut s = self.s.borrow_mut(); let f = &mut s.pane; f.picked = f.items.iter().map(|i| !i.up).collect(); } self.paint(); return true }
                _ => return false,
            };
            self.act(a);
            return true;
        }
        let cols = self.ui.get_cols() as isize;
        let by = if is(Key::UpArrow) { -cols } else if is(Key::DownArrow) { cols } else if is(Key::PageUp) { -12 * cols } else if is(Key::PageDown) { 12 * cols } else if is(Key::Home) { -1 << 40 } else if is(Key::End) { 1 << 40 }
            else if cols > 1 && is(Key::LeftArrow) { -1 } else if cols > 1 && is(Key::RightArrow) { 1 } else { 0 };
        if by != 0 { let (at, n) = { let s = self.s.borrow(); (s.pane.at as isize, s.pane.items.len() as isize) }; if n > 0 { self.to((at + by).clamp(0, n - 1) as usize, shift) } return true }
        if is(Key::Return) { let at = self.s.borrow().pane.at; if self.chosen().len() > 1 { self.act("open") } else { self.open(at) } }
        else if is(Key::Backspace) { self.up() }
        else if is(Key::F2) { self.act("rename") } else if is(Key::F3) { self.act("open") } else if is(Key::F4) { self.act("edit") } else if is(Key::F5) { self.act("reload") } else if is(Key::F7) { self.act("mkdir") }
        else if is(Key::F8) || is(Key::Delete) { self.act(if shift || self.ui.get_trash() { "delete" } else { "trash" }) }
        else if is(Key::Escape) && self.s.borrow().pick.is_some() { self.act("close") }
        else if is(Key::Escape) { self.press(-1, false, false); self.say("", false) }
        else if text == " " && self.s.borrow().typed.1.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) { let at = self.s.borrow().pane.at; self.press(at as i32, true, false) }
        else if text.chars().all(|c| !c.is_control() && !('\u{e000}'..='\u{f8ff}').contains(&c)) && !text.is_empty() {
            // Typing goes to the next name that starts that way.
            let hit = {
                let mut s = self.s.borrow_mut();
                if s.typed.1.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) { s.typed.0.clear() }
                s.typed.0 += &text.to_lowercase();
                s.typed.1 = Some(Instant::now());
                let (want, f) = (&s.typed.0, &s.pane);
                let from = f.at + (want.chars().count() == 1) as usize;
                (0..f.items.len()).map(|k| (from + k) % f.items.len()).find(|k| !f.items[*k].up && f.items[*k].name.to_lowercase().starts_with(want.as_str()))
            };
            if let Some(i) = hit { self.to(i, false) }
        } else { return false }
        true
    }
    fn to(&self, i: usize, shift: bool) {
        if shift { self.press(i as i32, false, true) } else { self.s.borrow_mut().pane.only(i); self.paint() }
        self.ui.invoke_reveal(i as i32);
    }
    /// Selects what a rectangle drawn with the mouse touches; `more` keeps what was selected before it.
    fn band(&self, lines: (i32, i32), cols: (i32, i32), more: bool) {
        if !matches!(self.s.borrow().pick, None | Some(Pick::Many)) { return }
        let wide = self.ui.get_cols();
        {
            let mut s = self.s.borrow_mut();
            let f = &mut s.pane;
            let new: Vec<bool> = f.items.iter().enumerate().map(|(i, x)| !x.up && (more && f.before.get(i) == Some(&true) || ops::touched(i as i32, lines, cols, wide))).collect();
            if new == f.picked { return }
            f.picked = new;
        }
        self.paint();
    }
    fn take(&self, i: i32, copy: bool) {
        let to = { let s = self.s.borrow(); let f = &s.pane; if i < 0 { f.dir().to_path_buf() } else { let Some(x) = f.items.get(i as usize) else { return }; x.path.clone() } };
        self.drop_in(to, copy)
    }
    fn drop_in(&self, to: PathBuf, copy: bool) {
        let items = self.dropped.take().unwrap_or_else(|| self.chosen());
        if items.contains(&to) || (!copy && items.iter().all(|x| x.parent() == Some(&to))) { return }
        self.put(items, to, !copy);
    }
    /// Listens on the window's own connection for drags from and to other windows. On X11 they stay inside this one.
    fn listen(&self) -> Option<(Dnd, WlSurface)> {
        let h = self.ui.window().window_handle();
        let (RawDisplayHandle::Wayland(d), RawWindowHandle::Wayland(w)) = (h.display_handle().ok()?.as_raw(), h.window_handle().ok()?.as_raw()) else { return None };
        // The window has both until the program ends, and this connection has a queue of its own.
        let conn = Connection::from_backend(unsafe { Backend::from_foreign_display(d.display.as_ptr().cast()) });
        let surface = WlSurface::from_id(&conn, unsafe { ObjectId::from_ptr(WlSurface::interface(), w.surface.as_ptr().cast()) }.ok()?).ok()?;
        let (dnd, ears) = Dnd::new(conn, |d| on_ui(move |c| c.drag(d)))?;
        ears.listen();
        Some((dnd, surface))
    }
    /// A drag began here: the window manager takes it over, so that it can go anywhere.
    fn carry(&self) {
        let (dnd, items) = (self.dnd.borrow(), self.chosen());
        let Some((dnd, from)) = dnd.as_ref().filter(|_| !items.is_empty()) else { return };
        let picture = { let s = self.s.borrow(); s.pane.rows.iter().find(|r| r.picked).and_then(|r| r.icon.to_rgba8_premultiplied()) };
        dnd.start(from, &items, picture.map(|p| (p.width() as i32, p.as_slice().iter().flat_map(|p| [p.b, p.g, p.r, p.a]).collect())));
        // The toolkit will not see the button go up.
        self.ui.window().dispatch_event(slint::platform::WindowEvent::PointerExited);
    }
    fn drag(&self, d: Drag) {
        let w = WindowInner::from_pub(self.ui.window());
        let (allowed, event) = (AllowedDragActions { copy: true, move_: true, link: false }, |at: (f32, f32), copy| {
            let mut e = DropEvent::default();
            (e.data, e.position, e.proposed_action) = (self.ui.get_data(), slint::LogicalPosition::new(at.0, at.1), if copy { DragAction::Copy } else { DragAction::Move });
            e
        });
        match d {
            Drag::Over(_, at, copy) => {
                let yes = w.process_drag_event(BackendDragEvent::Move { event: event(at, copy), allowed }).is_some_and(|a| a != DragAction::None);
                if let Some((dnd, _)) = &*self.dnd.borrow() { dnd.take(yes) }
            }
            Drag::Gone => { w.process_drag_event(BackendDragEvent::Leave); }
            Drag::Drop(_, at, copy, files) => {
                self.dropped.replace(Some(files));
                w.process_drag_event(BackendDragEvent::Drop { event: event(at, copy), allowed });
                self.dropped.take();
            }
        }
    }
    fn place(&self, i: usize) {
        let (to, d) = { let s = self.s.borrow(); let first = s.places.len() - s.drives.len(); (s.places[i].clone(), i.checked_sub(first).map(|k| s.drives[k].clone())) };
        if to == ops::trash_dir() { let _ = std::fs::create_dir_all(&to); }
        if !to.as_os_str().is_empty() { return self.go(to, None) }
        let Some(d) = d else { return };
        let node = d.node.clone();
        self.job(move |_, tell| { tell(format!("Connecting {}…", d.name)); if d.node.starts_with(ops::PHONE) { ops::open_phone(&d).map(|_| String::new()) } else { drive("mount", &d.node) } }, move |c| { c.find_drives(); let m = c.s.borrow().drives.iter().find(|d| d.node == node).and_then(|d| d.mount.clone()); if let Some(m) = m { c.go(m, None) } });
    }
    fn eject(&self, i: usize) {
        let d = { let s = self.s.borrow(); s.drives[i - (s.places.len() - s.drives.len())].clone() };
        let mount = d.mount.clone().unwrap_or_default();
        // A pane that shows the drive would keep it busy.
        if self.s.borrow().pane.dir().starts_with(&mount) { self.go(ops::home(), None) }
        self.job(move |_, tell| { tell("Finishing the last writes…".into()); if d.node.starts_with(ops::PHONE) { ops::close_phone(&d).map(|_| "You can take the cable out now".into()) } else { drive("unmount", &d.node) } }, |c| c.find_drives());
    }
    fn find_drives(&self) { let d = ops::drives(); self.s.borrow_mut().drives = d; self.places() }
    /// Once a second: has a folder on screen or the list of drives changed?
    fn tick(&self) {
        let old = { let s = self.s.borrow(); let f = &s.pane; f.dir().metadata().and_then(|m| m.modified()).ok() != f.seen };
        if old { self.load(None) }
        let mut now = ["/proc/self/mounts", "/proc/partitions"].map(|f| std::fs::read_to_string(f).unwrap_or_default()).concat();
        for p in ops::phones(Path::new("/sys/bus/usb/devices")) { now += &p.node }
        if now != self.s.borrow().drives_seen { self.s.borrow_mut().drives_seen = now; self.find_drives() }
        if self.dnd.borrow().is_none() { let d = self.listen(); self.dnd.replace(d); }
    }
}
fn drive(what: &str, node: &str) -> Res<String> {
    let o = Command::new("udisksctl").args([what, "-b", node]).stdin(Stdio::null()).output().map_err(|e| format!("udisksctl: {e}"))?;
    if o.status.success() { Ok(if what == "mount" { String::new() } else { "You can take the drive out now".into() }) } else { Err(String::from_utf8_lossy(&o.stderr).rsplit(": ").next().unwrap_or("").trim().into()) }
}
fn svg(s: &str) -> Image { Image::load_from_svg_data(format!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'>{s}</svg>").as_bytes()).unwrap_or_default() }
fn phone_icon() -> Image { svg("<rect x='6' y='2' width='12' height='20' rx='3' fill='#d5d7de'/><rect x='7.500' y='4.500' width='9' height='13' rx='1' fill='#3b82f6'/><circle cx='12' cy='19.700' r='1' fill='#6b6e78'/>") }
fn drive_icon() -> Image { svg("<rect x='2' y='5' width='20' height='14' rx='3' fill='#d5d7de'/><rect x='2' y='13' width='20' height='6' rx='3' fill='#9a9da8'/><circle cx='18' cy='16' r='1.300' fill='#32d74b'/>") }

/// `fable-files --pick open|many|folder|save [--title …] [--button …] [--name …] [--suit "*.png image/jpeg"] [folder]` prints what was
/// chosen, each path followed by a zero byte. Without a choice it prints nothing and ends with 1.
fn main() -> Result<(), slint::PlatformError> {
    let (mut said, mut rest) = (HashMap::new(), vec![]);
    let mut words = std::env::args_os().skip(1);
    while let Some(w) = words.next() {
        match w.to_str().and_then(|w| w.strip_prefix("--")).filter(|k| ["pick", "title", "button", "name", "suit"].contains(k)) {
            Some(k) => { said.insert(k.to_string(), words.next().unwrap_or_default().to_string_lossy().into_owned()); }
            None => rest.push(w),
        }
    }
    let pick = said.get("pick").map(|m| match m.as_str() { "many" => Pick::Many, "folder" => Pick::Folder, "save" => Pick::Save, _ => Pick::Open });
    let mut args = rest.into_iter().map(|a| { let s = a.to_string_lossy(); let p = s.strip_prefix("file://").map_or(PathBuf::from(&a), |u| ops::decode(&u[u.find('/').unwrap_or(0)..])); p.canonicalize().unwrap_or(p) });
    let first = args.next().unwrap_or_else(ops::home);
    // "Show in folder" hands over a file: open its folder with the file selected.
    let (dir, find) = if first.is_dir() { (first, None) } else { (first.parent().filter(|d| d.is_dir()).map_or_else(ops::home, Path::to_path_buf), Some(first)) };

    let ui = App::new()?;
    slint::set_xdg_app_id("fable-files")?;
    colours(&ui, theme::current());
    theme::watch(|t| on_ui(move |c| colours(&c.ui, t)));
    ui.set_dots(ModelRc::new(VecModel::from_iter(["none", "#ff5f57", "#ff9f0a", "#ffd60a", "#32d74b", "#0a84ff", "#bf5af2", "#98989d"].map(|c| svg(&format!("<circle cx='12' cy='12' r='8' fill='{c}'/>"))))));
    // A drag needs something to carry before the press; what is dropped is the selection.
    let mut d = DataTransfer::default();
    d.set_user_data(Rc::new(()));
    ui.set_data(d);
    let suit = said.get("suit").map(|s| s.split_whitespace().map(String::from).collect()).unwrap_or_default();
    let s = State { pick, suit, picks: vec![], pane: Files::new(dir), hidden: false, drives: vec![], drives_seen: String::new(), places: vec![], apps: vec![], formats: vec![], held: Default::default(), undo: vec![], ask: None, typed: Default::default(), names: ops::icon_names(), icons: HashMap::new() };
    let ctx = Rc::new(Ctx { ui, s: RefCell::new(s), stop: Default::default(), dnd: Default::default(), dropped: Default::default() });
    CTX.set(Some(ctx.clone()));
    let ui = &ctx.ui;
    if let Some(pick) = pick {
        let word = |k: &str, or: &str| SharedString::from(said.get(k).filter(|s| !s.is_empty()).map_or(or, |s| s));
        ui.set_pick(word("button", match pick { Pick::Save => "Save", Pick::Folder => "Choose", _ => "Open" }));
        ui.set_pick_title(word("title", match pick { Pick::Save => "Save", Pick::Folder => "Choose a folder", Pick::Many => "Choose files", _ => "Choose a file" }));
        ui.set_pick_save(pick == Pick::Save);
        ui.set_pick_name(word("name", ""));
    }
    macro_rules! on { ($set:ident, |$c:ident $(, $a:ident)*| $body:expr) => {{ let w = Rc::downgrade(&ctx); ui.$set(move |$($a),*| if let Some($c) = w.upgrade() { $body } else { Default::default() }) }} }
    on!(on_act, |c, a| c.act(&a));
    on!(on_key, |c, t, ctrl, shift| c.key(&t, ctrl, shift));
    on!(on_tab, |c, i| c.tab(i));
    on!(on_close_tab, |c, i| c.close_tab(i as usize));
    on!(on_crumb, |c, i| { let to = { let s = c.s.borrow(); let d = s.pane.dir(); let n = d.ancestors().count().min(4); d.ancestors().nth(n - 1 - i as usize).map(Path::to_path_buf) }; if let Some(to) = to { c.go(to, None) } });
    on!(on_sort, |c, k| { { let mut s = c.s.borrow_mut(); let f = &mut s.pane; let k = [Sort::Name, Sort::Ending, Sort::Size, Sort::Date][k as usize]; f.down = f.sort == k && !f.down; f.sort = k; } c.load(None) });
    on!(on_press, |c, i, ctrl, shift| c.press(i, ctrl, shift));
    on!(on_click, |c, i, ctrl, shift| c.click(i as usize, ctrl, shift));
    on!(on_open, |c, i| c.open(i as usize));
    // Not from inside the callback, where the toolkit does not let its own drag end.
    on!(on_carry, |_c| on_ui(|c| c.carry()));
    on!(on_take, |c, i, copy| c.take(i, copy));
    on!(on_take_place, |c, i, copy| { let to = c.s.borrow().places[i as usize].clone(); c.drop_in(to, copy) });
    on!(on_band, |c, a, b, x, y, more| c.band((a, b), (x, y), more));
    on!(on_place, |c, i| c.place(i as usize));
    on!(on_eject, |c, i| c.eject(i as usize));
    on!(on_filter, |c, t| { c.s.borrow_mut().pane.filter = t.into(); c.load(None) });
    on!(on_choose, |c, n| c.choose(&n));
    on!(on_run, |c, t| c.run(&t));
    on!(on_convert, |c, i| c.convert(i as usize));
    on!(on_over, |c, x, y| match convert::over((x, y), c.s.borrow().formats.len()) { convert::Over::Middle => -1, convert::Over::Part(i) => i as i32, convert::Over::Outside => -2 });
    on!(on_open_with, |c, i| { let a = c.s.borrow().apps.get(i as usize).cloned(); if let Some(a) = a { start(Command::new("gio").arg("launch").arg(a).args(c.chosen())) } });
    on!(on_label, |c, l| { let r: Res = c.chosen().iter().try_for_each(|p| ops::set_label(p, l as usize)); c.load(None); if let Err(e) = r { c.say(&e, true) } });
    on!(on_answer, |c, i, t| c.answer(i, &t));
    let w = Rc::downgrade(&ctx);
    ui.window().on_close_requested(move || match w.upgrade() {
        Some(c) if c.ui.get_busy() => { c.act("close"); slint::CloseRequestResponse::KeepWindowShown }
        _ => slint::CloseRequestResponse::HideWindow,
    });
    ctx.load(find.as_deref());
    ctx.tick();
    let (timer, w) = (slint::Timer::default(), Rc::downgrade(&ctx));
    timer.start(slint::TimerMode::Repeated, Duration::from_secs(1), move || if let Some(c) = w.upgrade() { c.tick() });
    ui.invoke_focus_list();
    ui.run()?;
    CTX.set(None);
    let mut code = 0;
    if pick.is_some() {
        let picks = std::mem::take(&mut ctx.s.borrow_mut().picks);
        let mut out = std::io::stdout().lock();
        for p in &picks { let _ = out.write_all(p.as_os_str().as_bytes()).and_then(|_| out.write_all(&[0])); }
        let _ = out.flush();
        code = picks.is_empty() as i32;
    }
    // At once: the thread for drags still listens on the connection that a slower end would close.
    unsafe { libc::_exit(code) }
}
