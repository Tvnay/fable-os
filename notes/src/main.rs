mod store;
#[allow(dead_code)] // the shell uses the rest
#[path = "../../shell/src/theme.rs"]
mod theme;

use slint::{CloseRequestResponse, ComponentHandle, ModelRc, PlatformError, Timer, TimerMode, VecModel};
use std::{cell::{Cell, RefCell}, fs, os::unix::net::{UnixListener, UnixStream}, path::PathBuf, rc::Rc, time::Duration};
use slint::winit_030::winit::platform::wayland::WindowAttributesExtWayland;
use store::Note;

slint::include_modules!();

const PAUSE: Duration = Duration::from_millis(500);

fn when(time: u64, form: &std::ffi::CStr) -> String {
    let (mut t, mut b) = (unsafe { std::mem::zeroed::<libc::tm>() }, [0u8; 64]);
    let n = unsafe { libc::localtime_r(&(time as libc::time_t), &mut t); libc::strftime(b.as_mut_ptr().cast(), b.len(), form.as_ptr(), &t) };
    String::from_utf8_lossy(&b[..n]).trim().into()
}

/// One program per kind keeps two windows from writing the same note. A second start asks the first one for `f`.
fn alone(kind: &str, f: fn()) -> bool {
    let Some(at) = std::env::var_os("XDG_RUNTIME_DIR").map(|d| PathBuf::from(d).join(format!("fable-{kind}.sock"))) else { return true };
    if UnixStream::connect(&at).is_ok() { return false }
    let _ = fs::remove_file(&at);
    if let Ok(l) = UnixListener::bind(&at) { std::thread::spawn(move || for _ in l.incoming().flatten() { let _ = slint::invoke_from_event_loop(f); }); }
    true
}

struct Notes { ui: App, all: RefCell<Vec<Note>>, shown: RefCell<Vec<PathBuf>>, now: RefCell<Option<PathBuf>>, changed: Cell<bool>, timer: Timer }
thread_local! {
    static NOTES: RefCell<Option<Rc<Notes>>> = const { RefCell::new(None) };
    static ID: RefCell<String> = const { RefCell::new(String::new()) };
    static STICKIES: RefCell<Vec<Rc<Paper>>> = const { RefCell::new(vec![]) };
}
fn notes(f: impl FnOnce(&Notes)) { let n = NOTES.with_borrow(|n| n.clone()); if let Some(n) = n { f(&n) } }

impl Notes {
    fn list(&self) {
        let query = self.ui.get_query();
        let all = self.all.borrow();
        let found: Vec<&Note> = all.iter().filter(|n| store::finds(&n.text, &query)).collect();
        let today = when(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()), c"%F");
        self.ui.set_rows(ModelRc::new(VecModel::from_iter(found.iter().map(|n| {
            let (title, body) = store::split(&n.text);
            let line = body.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
            let date = if when(n.time, c"%F") == today { when(n.time, c"%l:%M %p") } else { when(n.time, c"%e %b %Y") };
            Row { title: if title.trim().is_empty() { "Untitled" } else { title.trim() }.into(), date: date.into(), line: line.chars().take(80).collect::<String>().trim().into() }
        }))));
        let now = self.now.borrow();
        self.ui.set_current(found.iter().position(|n| Some(&n.path) == now.as_ref()).map_or(-1, |i| i as i32));
        self.ui.set_total(all.len() as i32);
        *self.shown.borrow_mut() = found.iter().map(|n| n.path.clone()).collect();
    }
    /// Whether what is on screen is safe on the disk.
    fn save(&self) -> bool {
        self.timer.stop();
        if !self.changed.get() { return true }
        let (title, body) = (self.ui.get_heading(), self.ui.get_body());
        let empty = title.is_empty() && body.trim().is_empty();
        if self.now.borrow().is_none() {
            if empty { self.changed.set(false); return true }
            *self.now.borrow_mut() = Some(store::fresh(&store::dir("notes"), ""));
        }
        let path = self.now.borrow().clone().unwrap();
        let text = format!("{title}\n{body}");
        if let Err(e) = store::save(&path, &text) { self.ui.set_status(format!("Not saved: {e}").into()); return false }
        self.changed.set(false);
        self.ui.set_status("".into());
        let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        { let mut all = self.all.borrow_mut(); all.retain(|n| n.path != path); all.insert(0, Note { path, time, text }); }
        self.list();
        true
    }
    fn show(&self, path: Option<PathBuf>) {
        if !self.save() { return }
        let (title, body, info) = self.all.borrow().iter().find(|n| Some(&n.path) == path.as_ref()).map_or_else(Default::default, |n| { let (t, b) = store::split(&n.text); (t.to_owned(), b.to_owned(), when(n.time, c"%A %e %B %Y, %l:%M %p")) });
        self.ui.set_heading(title.into());
        self.ui.set_body(body.into());
        self.ui.set_info(info.into());
        *self.now.borrow_mut() = path;
        self.ui.invoke_top();
        self.list();
    }
    fn delete(&self) {
        // What was typed last goes to the trash with it.
        if !self.save() { return }
        let Some(path) = self.now.borrow().clone() else { return };
        if let Err(e) = store::trash(&path) { return self.ui.set_status(format!("Not deleted: {e}").into()) }
        let at = self.ui.get_current().max(0) as usize;
        self.all.borrow_mut().retain(|n| n.path != path);
        *self.now.borrow_mut() = None;
        self.list();
        let next = { let s = self.shown.borrow(); s.get(at).or(s.last()).cloned() };
        self.show(next);
        self.ui.set_status("Moved to the trash. Fable Files can put it back.".into());
    }
}

fn run_notes() -> Result<(), PlatformError> {
    // Shown again, the window comes to the front.
    if !alone("notes", || notes(|n| { let _ = n.ui.hide(); let _ = n.ui.show(); })) { return Ok(()) }
    let ui = App::new()?;
    slint::set_xdg_app_id("fable-notes")?;
    let colours = |t: &'static theme::Theme| notes(|n| {
        let (c, of) = (n.ui.global::<C>(), |rgb: u32| slint::Color::from_argb_encoded(0xff00_0000 | rgb));
        c.set_accent(of(t.accent)); c.set_side_top(of(t.side[0])); c.set_side_middle(of(t.side[1])); c.set_side_low(of(t.side[2]));
    });
    let n = Rc::new(Notes { ui, all: RefCell::new(store::list(&store::dir("notes"))), shown: Default::default(), now: Default::default(), changed: Default::default(), timer: Timer::default() });
    NOTES.set(Some(n.clone()));
    colours(theme::current());
    theme::watch(move |t| { let _ = slint::invoke_from_event_loop(move || colours(t)); });
    n.ui.on_search(|| notes(Notes::list));
    n.ui.on_pick(|i| notes(|n| { let p = n.shown.borrow().get(i as usize).cloned(); if p.is_some() && p != *n.now.borrow() { n.show(p) } }));
    n.ui.on_create(|| notes(|n| { n.ui.set_query("".into()); n.show(None); n.ui.invoke_write() }));
    n.ui.on_delete(|| notes(Notes::delete));
    n.ui.on_edited(|| notes(|n| { n.changed.set(true); n.timer.start(TimerMode::SingleShot, PAUSE, || notes(|n| { n.save(); })) }));
    n.ui.window().on_close_requested(|| {
        let mut ok = true;
        notes(|n| ok = n.save());
        if ok { let _ = slint::quit_event_loop(); CloseRequestResponse::HideWindow } else { CloseRequestResponse::KeepWindowShown }
    });
    let first = n.all.borrow().first().map(|n| n.path.clone());
    let blank = first.is_none();
    n.show(first);
    n.ui.show()?;
    if blank { n.ui.invoke_write() }
    slint::run_event_loop_until_quit()
}

/// Where the window manager keeps a note's place: x, y, width and height.
fn place(path: &std::path::Path) -> PathBuf { theme::config().join("fable-os/sticky-places").join(store::id(path)) }
struct Paper { ui: Sticky, path: RefCell<PathBuf>, changed: Cell<bool>, timer: Timer }
impl Paper {
    fn save(&self) -> bool {
        self.timer.stop();
        if !self.changed.get() { return true }
        let (path, text) = (self.path.borrow(), self.ui.get_body());
        // An emptied note is gone; a new one that stayed empty never was a file.
        let r = if text.trim().is_empty() { match fs::remove_file(&*path) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e), _ => Ok(()) } } else { store::save(&path, &text) };
        self.changed.set(r.is_err());
        self.ui.set_status(r.as_ref().map_or_else(|e| format!("Not saved: {e}"), |_| String::new()).into());
        r.is_ok()
    }
    fn close(self: &Rc<Self>) {
        let _ = self.ui.hide();
        // The window manager keeps the place of each note; a note that is gone needs none.
        let path = self.path.borrow();
        if !path.exists() { let _ = fs::remove_file(place(&path)); }
        let me = self.clone();
        // Later, because this runs inside a call from the window that goes away.
        Timer::single_shot(Duration::ZERO, move || STICKIES.with_borrow_mut(|s| { s.retain(|p| !Rc::ptr_eq(p, &me)); if s.is_empty() { let _ = slint::quit_event_loop(); } }));
    }
}
fn paper(path: PathBuf, text: &str) -> Result<(), PlatformError> {
    ID.set(format!("fable-stickies.{}", store::id(&path)));
    let p = Rc::new(Paper { ui: Sticky::new()?, path: RefCell::new(path), changed: Default::default(), timer: Timer::default() });
    p.ui.set_colour(store::colour(&p.path.borrow()) as i32);
    p.ui.set_body(text.into());
    macro_rules! on { ($set:ident, |$p:ident $(, $a:ident)*| $body:expr) => {{ let w = Rc::downgrade(&p); p.ui.$set(move |$($a),*| if let Some($p) = w.upgrade() { $body }) }} }
    on!(on_edited, |p| { p.changed.set(true); let w = Rc::downgrade(&p); p.timer.start(TimerMode::SingleShot, PAUSE, move || if let Some(p) = w.upgrade() { p.save(); }) });
    on!(on_create, |p| { let c = store::COLOURS[p.ui.get_colour() as usize]; new_paper(c) });
    on!(on_paint, |p, c| {
        let to = store::recoloured(&p.path.borrow(), c as usize);
        let from = p.path.borrow().clone();
        match fs::rename(&from, &to) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => p.ui.set_status(format!("Not changed: {e}").into()),
            _ => { *p.path.borrow_mut() = to; p.ui.set_colour(c) }
        }
    });
    on!(on_delete, |p| if p.save() {
        let path = p.path.borrow().clone();
        match if path.exists() { store::trash(&path) } else { Ok(()) } { Ok(()) => p.close(), Err(e) => p.ui.set_status(format!("Not deleted: {e}").into()) }
    });
    let w = Rc::downgrade(&p);
    p.ui.window().on_close_requested(move || match w.upgrade() { Some(p) if !p.save() => CloseRequestResponse::KeepWindowShown, Some(p) => { p.close(); CloseRequestResponse::HideWindow } _ => CloseRequestResponse::HideWindow });
    let at: Vec<f32> = fs::read_to_string(place(&p.path.borrow())).unwrap_or_default().split_whitespace().filter_map(|n| n.parse().ok()).collect();
    if let [_, _, w, h] = at[..] { p.ui.window().set_size(slint::LogicalSize::new(w.clamp(210., 4000.), h.clamp(140., 4000.))) }
    p.ui.show()?;
    p.ui.invoke_write();
    STICKIES.with_borrow_mut(|s| s.push(p));
    Ok(())
}
fn new_paper(colour: &str) { if let Err(e) = paper(store::fresh(&store::dir("stickies"), &format!("-{colour}")), "") { eprintln!("fable-notes: {e}") } }

fn run_stickies() -> Result<(), PlatformError> {
    if !alone("stickies", || new_paper(store::COLOURS[0])) { return Ok(()) }
    // The window manager knows a note by this id and puts it back where it was. Not `set_xdg_app_id`:
    // Slint reads that later, when all windows are waiting, so every note would get the last one.
    slint::BackendSelector::new().with_winit_window_attributes_hook(|a| a.with_name(ID.with_borrow(String::clone), "")).select()?;
    let all = store::list(&store::dir("stickies"));
    for n in &all { paper(n.path.clone(), &n.text)? }
    if all.is_empty() { new_paper(store::COLOURS[0]) }
    slint::run_event_loop_until_quit()
}

fn main() -> Result<(), PlatformError> {
    if std::env::args().nth(1).as_deref() == Some("--stickies") { run_stickies() } else { run_notes() }
}
