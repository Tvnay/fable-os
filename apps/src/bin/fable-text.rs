#[path = "../doc.rs"]
mod doc;
#[path = "../kit.rs"]
#[macro_use]
mod kit;
window!("text");
use slint::{CloseRequestResponse, ComponentHandle, ModelRc, VecModel};
use std::{cell::RefCell, path::PathBuf, rc::Rc, time::SystemTime};

/// What to go on with once the question about unsaved words is answered.
#[derive(Clone, PartialEq)]
enum Then { Nothing, Close, New, Open }
#[derive(Clone, PartialEq)]
enum Asked { Unsaved(Then), Newer(Then) }
struct Text { ui: App, path: RefCell<Option<PathBuf>>, form: RefCell<doc::Form>, saved: RefCell<String>, time: RefCell<Option<SystemTime>>, asked: RefCell<Option<Asked>>, at: RefCell<(usize, usize)> }
thread_local! { static ME: RefCell<Option<Rc<Text>>> = const { RefCell::new(None) }; }
fn later(f: impl FnOnce(&Rc<Text>) + Send + 'static) { let _ = slint::invoke_from_event_loop(move || { let t = ME.with_borrow(|t| t.clone()); if let Some(t) = t { f(&t) } }); }

impl Text {
    fn ask(&self, a: Asked, title: String, text: &str, answers: [&str; 3]) {
        *self.asked.borrow_mut() = Some(a);
        self.ui.set_ask_text(text.into());
        self.ui.set_ask_answers(ModelRc::new(VecModel::from_iter(answers.map(Into::into))));
        self.ui.set_ask_title(title.into());
    }
    fn load(&self, p: PathBuf) {
        match doc::read(&p) {
            // A name given on the command line may be a new file.
            Err(_) if !p.exists() && p.parent().is_none_or(|d| d.as_os_str().is_empty() || d.is_dir()) => self.put(Some(p), String::new(), doc::Form::default(), None),
            Err(e) => self.ui.set_said(format!("{}: {e}", p.display()).into()),
            Ok((t, form, time)) => self.put(Some(p), t, form, time),
        }
    }
    fn put(&self, p: Option<PathBuf>, text: String, form: doc::Form, time: Option<SystemTime>) {
        let code = p.as_ref().and_then(|p| p.extension()).is_some_and(|e| !["txt", "md", "text"].contains(&e.to_string_lossy().to_lowercase().as_str()));
        self.ui.set_mono(code);
        self.ui.set_body(text.as_str().into());
        (*self.path.borrow_mut(), *self.form.borrow_mut(), *self.saved.borrow_mut(), *self.time.borrow_mut(), *self.at.borrow_mut()) = (p, form, text, time, (0, 0));
        self.ui.set_said("".into());
        self.ui.invoke_select(0, 0);
        self.named();
    }
    fn named(&self) {
        let p = self.path.borrow();
        self.ui.set_name(p.as_ref().and_then(|p| p.file_name()).map_or("Untitled".into(), |n| n.to_string_lossy().as_ref().into()));
        self.ui.set_place(p.as_ref().map_or(String::new(), |p| p.display().to_string()).into());
        self.look();
    }
    fn look(&self) {
        let t = self.ui.get_body();
        self.ui.set_changed_text(t.as_str() != self.saved.borrow().as_str());
        let (w, l) = (t.split_whitespace().count(), t.matches('\n').count() + 1);
        self.ui.set_count(format!("{w} word{}, {l} line{}", if w == 1 { "" } else { "s" }, if l == 1 { "" } else { "s" }).into());
    }
    /// Saves, then goes on. Asks for a place first when there is none.
    fn save(&self, then: Then, elsewhere: bool, sure: bool) {
        let Some(p) = self.path.borrow().clone().filter(|_| !elsewhere) else {
            let name = self.path.borrow().as_ref().map_or("Untitled.txt".into(), |p| p.to_string_lossy().into_owned());
            std::thread::spawn(move || {
                let (dir, name) = name.rsplit_once('/').map_or((String::new(), name.clone()), |(d, n)| (d.into(), n.into()));
                let mut a = vec!["save", "--title", "Save the text", "--name", &name];
                if !dir.is_empty() { a.push(&dir) }
                // Files asks itself before it lets one replace something.
                if let Some(p) = kit::choose(&a).into_iter().next() { later(move |t| { *t.path.borrow_mut() = Some(p); *t.time.borrow_mut() = None; t.save(then, false, true) }) }
            });
            return;
        };
        if !sure && doc::changed(&p) != *self.time.borrow() && p.exists() {
            return self.ask(Asked::Newer(then), "Another program changed this file".into(), "“Replace” writes your text over what the other program saved. “Open it” loads that and forgets your changes.", ["Cancel", "Open it", "Replace"]);
        }
        let text = self.ui.get_body();
        match doc::write(&p, &text, &self.form.borrow()) {
            Ok(time) => {
                (*self.time.borrow_mut(), *self.saved.borrow_mut()) = (time, text.into());
                self.ui.set_said("".into());
                self.named();
                self.go(then);
            }
            Err(e) => self.ui.set_said(e.into()),
        }
    }
    /// Does something that would lose unsaved words, or asks about them first.
    fn leave(&self, then: Then) {
        if self.ui.get_body().as_str() == self.saved.borrow().as_str() { return self.go(then) }
        self.ask(Asked::Unsaved(then), format!("Save “{}”?", self.ui.get_name()), "Your changes are lost if you do not save them.", ["Cancel", "Don’t save", "Save"]);
    }
    fn go(&self, then: Then) {
        match then {
            Then::Nothing => {}
            Then::Close => { let _ = slint::quit_event_loop(); }
            Then::New => self.put(None, String::new(), doc::Form::default(), None),
            Then::Open => {
                let dir = self.path.borrow().as_ref().and_then(|p| p.parent()).map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
                std::thread::spawn(move || { let mut a = vec!["open", "--title", "Open a text"]; if !dir.is_empty() { a.push(&dir) } if let Some(p) = kit::choose(&a).into_iter().next() { later(move |t| t.load(p)) } });
            }
        }
    }
    fn answer(&self, i: i32) {
        self.ui.set_ask_title("".into());
        self.ui.invoke_focus_text();
        let Some(a) = self.asked.take() else { return };
        match (a, i) {
            (Asked::Unsaved(then), 1) => self.go(then),
            (Asked::Unsaved(then), 2) => self.save(then, false, false),
            (Asked::Newer(_), 1) => { let p = self.path.borrow().clone(); if let Some(p) = p { self.load(p) } }
            (Asked::Newer(then), 2) => self.save(then, false, true),
            _ => {}
        }
    }
    fn find(&self, back: bool) {
        let (text, at) = (self.ui.get_body(), *self.at.borrow());
        match doc::find(&text, &self.ui.get_query(), if back { at.0 } else { at.1 }, back) {
            Some(m) => { *self.at.borrow_mut() = m; self.ui.invoke_select(m.0 as i32, m.1 as i32); self.ui.set_said("".into()) }
            None => self.ui.set_said("Not found".into()),
        }
    }
    fn replace(&self, all: bool) {
        let (text, what, with) = (self.ui.get_body().to_string(), self.ui.get_query(), self.ui.get_other());
        let found = doc::matches(&text, &what);
        let now = *self.at.borrow();
        let these: Vec<_> = if all { found } else { found.into_iter().filter(|m| *m == now).collect() };
        if these.is_empty() { return self.find(false) }
        let (mut out, mut from) = (String::new(), 0);
        for m in &these { out += &text[from..m.0]; out += &with; from = m.1 }
        let end = out.len();
        out += &text[from..];
        self.ui.set_body(out.into());
        *self.at.borrow_mut() = (end, end);
        self.look();
        if all { self.ui.set_said(format!("{} replaced", these.len()).into()) } else { self.find(false) }
    }
}

fn main() -> Result<(), slint::PlatformError> {
    let ui = App::new()?;
    slint::set_xdg_app_id("fable-text")?;
    colours(&ui);
    let t = Rc::new(Text { ui, path: Default::default(), form: Default::default(), saved: Default::default(), time: Default::default(), asked: Default::default(), at: Default::default() });
    ME.set(Some(t.clone()));
    t.named();
    let mut files = std::env::args_os().skip(1).map(PathBuf::from);
    if let Some(p) = files.next() { t.load(std::path::absolute(&p).unwrap_or(p)) }
    // Each further file gets a window of its own.
    for p in files { let _ = std::process::Command::new("fable-text").arg(p).spawn(); }
    let ui = &t.ui;
    macro_rules! on { ($set:ident, |$t:ident $(, $a:ident)*| $body:expr) => {{ let w = Rc::downgrade(&t); ui.$set(move |$($a),*| if let Some($t) = w.upgrade() { $body }) }} }
    on!(on_do, |t, what| match what.as_str() { "save" => t.save(Then::Nothing, false, false), "save-as" => t.save(Then::Nothing, true, true), "open" => t.leave(Then::Open), "new" => t.leave(Then::New), _ => t.leave(Then::Close) });
    on!(on_edited, |t| t.look());
    on!(on_answer, |t, i| t.answer(i));
    on!(on_find, |t, way| t.find(way < 0));
    on!(on_replace, |t, all| t.replace(all));
    let w = Rc::downgrade(&t);
    ui.window().on_close_requested(move || {
        let Some(t) = w.upgrade() else { return CloseRequestResponse::HideWindow };
        t.leave(Then::Close);
        CloseRequestResponse::KeepWindowShown
    });
    ui.run()?;
    ME.set(None);
    Ok(())
}
