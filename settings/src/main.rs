mod bluetooth;
mod conf;
#[path = "../../shell/src/doors.rs"]
mod doors;
mod drivers;
#[path = "../../kit/frame.rs"]
mod frame;
#[path = "../../shell/src/hw.rs"]
mod hw;
mod mic;
mod pages;
mod places;
#[path = "../../shell/src/radio.rs"]
mod radio;
#[allow(dead_code)] // the shell uses the rest
#[path = "../../shell/src/theme.rs"]
mod theme;

use pages::{Ask, Done, Kind, PAGES, Row, Sys};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedPixelBuffer, SharedString, Timer, TimerMode, VecModel};
use std::{cell::{Cell, RefCell}, rc::Rc, sync::mpsc, time::{Duration, Instant}};

slint::include_modules!();

/// Page and, if something was changed, what and to which value.
struct Job { page: usize, act: Option<(String, String)> }
struct Ctx {
    ui: App, to: mpsc::Sender<Job>, rows: RefCell<Vec<Row>>, model: Rc<VecModel<Item>>,
    /// What the open question is about: the button's id, or how to undo a change to the screen.
    asked: RefCell<Option<Asked>>, slid: Cell<Option<Instant>>, waiting: Cell<bool>, countdown: Timer,
    /// The pages seen so far, and which of them is open.
    past: RefCell<(Vec<usize>, usize)>,
}
enum Asked { Button(String), Screen(String, String), Reply(mpsc::Sender<Option<String>>), Words }
thread_local! { static CTX: RefCell<Option<Rc<Ctx>>> = const { RefCell::new(None) }; }
fn on_ui(f: impl FnOnce(&Rc<Ctx>) + Send + 'static) { let _ = slint::invoke_from_event_loop(move || { let ctx = CTX.with_borrow(|c| c.clone()); if let Some(c) = ctx { f(&c) } }); }

/// Asks from another thread and waits for the answer. BlueZ gives up after a minute, and so does this.
pub fn question(a: Ask) -> Option<String> {
    let (tx, rx) = mpsc::channel();
    on_ui(move |c| c.ask(&a, "Cancel", Asked::Reply(tx)));
    let said = rx.recv_timeout(Duration::from_secs(55)).ok().flatten();
    hide_question();
    said
}
/// Shows something that needs no answer.
pub fn show_words(a: Ask) { on_ui(move |c| c.ask(&a, "Close", Asked::Words)) }
pub fn hide_question() { on_ui(|c| { let ours = matches!(&*c.asked.borrow(), Some(Asked::Reply(_) | Asked::Words)); if ours { c.answer(false, "") } }) }

fn worker(rx: mpsc::Receiver<Job>) {
    let mut sys = Sys::new();
    let mut next: Vec<Job> = vec![];
    loop {
        if next.is_empty() { match rx.recv() { Ok(j) => next.push(j), Err(_) => return } }
        next.extend(rx.try_iter());
        let job = next.remove(0);
        // Of a slider's many values, and of several looks at pages, only the last one counts.
        let later = |f: &dyn Fn(&Job) -> bool| next.iter().any(f);
        let skip = match &job.act { Some((id, _)) => later(&|j| j.act.as_ref().is_some_and(|a| a.0 == *id)), None => later(&|_| true) };
        if skip { continue }
        let result = job.act.map(|(id, v)| (sys.act(&id, &v), id));
        // What comes after this shows the page anyway.
        let rows = next.is_empty().then(|| sys.read(job.page));
        on_ui(move |c| c.arrived(job.page, rows, result));
    }
}

impl Ctx {
    fn page(&self) -> usize { self.ui.get_page() as usize }
    fn look(&self) { self.waiting.set(true); let _ = self.to.send(Job { page: self.page(), act: None }); }
    fn send(&self, id: String, v: String) {
        // Slow ones block their buttons until they are done.
        self.ui.set_busy(self.rows.borrow().iter().any(|r| r.kind == Kind::Button && r.id == id) || id.contains("forget"));
        self.ui.set_status("".into());
        let _ = self.to.send(Job { page: self.page(), act: Some((id, v)) });
    }
    fn arrived(&self, page: usize, rows: Option<Vec<Row>>, result: Option<(Done, String)>) {
        let failed = matches!(&result, Some((Err(_), _)));
        if let Some((r, _)) = &result {
            self.ui.set_busy(false);
            let text = match r { Ok(t) | Err(t) => t };
            self.ui.set_failed(failed);
            self.ui.set_status(text.as_str().into());
        }
        let Some(rows) = rows else { return };
        self.waiting.set(false);
        if page != self.page() { return }
        // Offer the way back before the new state replaces the old one.
        if let Some((Ok(_), id)) = &result && ["mode|", "scale|", "turn|"].iter().any(|k| id.starts_with(k)) {
            let old = self.rows.borrow().iter().find(|r| r.id == *id).map(|r| r.pick);
            let new = rows.iter().find(|r| r.id == *id).map(|r| r.pick);
            if let Some(old) = old && Some(old) != new && self.asked.borrow().is_none() { self.keep_screen(id.clone(), old.to_string()) }
        }
        if result.as_ref().is_some_and(|(_, id)| id.starts_with("picture") || id.starts_with("theme")) { self.pictures() }
        self.paint(rows, failed);
    }
    /// After a failure everything is drawn new, because the controls already moved.
    fn paint(&self, rows: Vec<Row>, new: bool) {
        let sliding = self.slid.get().is_some_and(|t| t.elapsed() < Duration::from_secs(2));
        let items: Vec<Item> = rows.iter().enumerate().map(|(i, r)| Item {
            id: r.id.as_str().into(), head: r.head.as_str().into(), title: r.title.as_str().into(), sub: r.sub.as_str().into(), kind: r.kind as i32, on: r.on, value: r.value,
            choices: ModelRc::new(VecModel::from_iter(r.choices.iter().map(SharedString::from))), pick: r.pick as i32, button: r.button.as_str().into(), second: r.second.as_str().into(),
            first: i == 0 || r.gap || !r.head.is_empty(), last: rows.get(i + 1).is_none_or(|n| n.gap || !n.head.is_empty()),
        }).collect();
        let old = self.rows.replace(rows);
        let rows = self.rows.borrow();
        let ends = |i: usize| self.model.row_data(i).map(|x| (x.first, x.last));
        if new || old.len() != rows.len() || !old.iter().zip(rows.iter()).all(|(a, b)| (&a.id, a.kind) == (&b.id, b.kind)) { return self.model.set_vec(items) }
        for (i, it) in items.into_iter().enumerate() {
            if old[i] == rows[i] && ends(i) == Some((it.first, it.last)) || sliding && rows[i].kind == Kind::Slider { continue }
            self.model.set_row_data(i, it);
        }
    }
    fn show(&self, page: usize) {
        {
            let (seen, at) = &mut *self.past.borrow_mut();
            if seen.get(*at) != Some(&page) { seen.truncate(*at + 1); seen.push(page); *at = seen.len() - 1 }
        }
        self.open(page)
    }
    /// One page back or forward.
    fn go(&self, by: i32) {
        let page = { let (seen, at) = &mut *self.past.borrow_mut(); let Some(&p) = at.checked_add_signed(by as isize).and_then(|n| seen.get(n)) else { return }; *at = at.wrapping_add_signed(by as isize); p };
        self.open(page)
    }
    fn open(&self, page: usize) {
        let (back, forward) = { let p = self.past.borrow(); (p.1 > 0, p.1 + 1 < p.0.len()) };
        self.ui.set_can_back(back);
        self.ui.set_can_forward(forward);
        self.ui.set_page(page as i32);
        self.ui.set_device(Default::default());
        self.ui.set_status("".into());
        self.ui.set_pictures(Default::default());
        self.ui.set_looks(Default::default());
        self.paint(vec![], true);
        self.ui.invoke_top();
        self.look();
        match PAGES[page].0 {
            "appearance" => self.pictures(),
            "about" => self.device(),
            // Shows what is known at once, and then what a new search finds.
            "wifi" => { let _ = self.to.send(Job { page, act: Some(("wifi-look".into(), String::new())) }); }
            _ => {}
        }
    }
    fn device(&self) {
        std::thread::spawn(|| {
            let (laptop, name, system) = pages::device();
            let screen = theme::wallpaper().and_then(|p| small(&p, 480));
            on_ui(move |c| if PAGES[c.page()].0 == "about" {
                c.ui.set_device(Device { shown: true, laptop, name: name.into(), system: system.into(), screen: screen.map(Image::from_rgb8).unwrap_or_default() })
            });
        });
    }
    /// Small versions of the wallpapers, made one after the other so that a big photo does not fill the memory.
    fn pictures(&self) {
        let known = self.ui.get_looks();
        for i in 0..known.row_count() { if let Some(mut l) = known.row_data(i) { l.here = l.id == theme::current().id; known.set_row_data(i, l) } }
        let looks = known.row_count() == 0;
        std::thread::spawn(move || {
            if looks {
                let done: Vec<_> = theme::THEMES.iter().filter_map(|t| Some((t, small(&theme::picture(t)?, 220)?))).collect();
                on_ui(move |c| if PAGES[c.page()].0 == "appearance" {
                    let now = theme::current().id;
                    c.ui.set_looks(ModelRc::new(VecModel::from_iter(done.into_iter().map(|(t, b)| Look { image: Image::from_rgb8(b), id: t.id.into(), name: t.name.into(), accent: slint::Color::from_argb_encoded(0xff00_0000 | t.accent), here: t.id == now }))));
                });
            }
            let mut done = vec![];
            for (p, here) in pages::wallpapers() { if let Some(b) = small(&p, 480) { done.push((b, p.to_string_lossy().into_owned(), here)) } }
            // The pictures were large; without this the program would keep their memory.
            unsafe { libc::malloc_trim(0) };
            on_ui(move |c| if PAGES[c.page()].0 == "appearance" {
                c.ui.set_pictures(ModelRc::new(VecModel::from_iter(done.into_iter().map(|(b, path, here)| Picture { image: Image::from_rgb8(b), path: path.into(), here }))));
            });
        });
    }
    fn ask(&self, a: &Ask, other: &str, what: Asked) {
        self.ui.set_ask_text(a.text.as_str().into());
        self.ui.set_ask_button(a.button.as_str().into());
        self.ui.set_ask_other(other.into());
        self.ui.set_ask_field(a.field.is_some());
        self.ui.set_ask_name(a.name.into());
        self.ui.set_ask_secret(a.secret);
        self.ui.set_ask(a.title.as_str().into());
        self.ui.invoke_ask_focus(a.field.as_deref().unwrap_or("").into());
        self.asked.replace(Some(what));
    }
    /// A wrong mode can leave the screen black, so without an answer the old one comes back.
    fn keep_screen(&self, id: String, old: String) {
        let text = |s: i32| format!("The old setting comes back in {s} seconds.");
        self.ask(&Ask { title: "Keep this display setting?".into(), text: text(15), button: "Keep".into(), ..Default::default() }, "Go back", Asked::Screen(id, old));
        let left = Cell::new(15);
        self.countdown.start(TimerMode::Repeated, Duration::from_secs(1), move || {
            left.set(left.get() - 1);
            let ctx = CTX.with_borrow(|c| c.clone());
            let Some(c) = ctx else { return };
            if left.get() > 0 { c.ui.set_ask_text(text(left.get()).into()) } else { c.answer(false, "") }
        });
    }
    fn answer(&self, yes: bool, text: &str) {
        self.countdown.stop();
        self.ui.set_ask("".into());
        let asked = self.asked.take();
        match asked {
            Some(Asked::Button(id)) if yes => self.send(id, text.into()),
            Some(Asked::Reply(to)) => { let _ = to.send(yes.then(|| text.to_owned())); }
            Some(Asked::Screen(id, old)) if !yes => {
                // Going back is not another change to confirm.
                if let Some(r) = self.rows.borrow_mut().iter_mut().find(|r| r.id == id) { r.pick = old.parse().unwrap_or(0) }
                self.send(id, old)
            }
            _ => {}
        }
        self.ui.invoke_ask_focus("".into()); // no password stays in the field
    }
    fn press(&self, i: usize, which: i32) {
        let Some(r) = self.rows.borrow().get(i).cloned() else { return };
        let (kind, of) = r.id.split_once('|').unwrap_or((&r.id, ""));
        if kind == "page" { if let Some(p) = PAGES.iter().position(|p| p.0 == of) { self.show(p) } return }
        let (id, ask) = if which == 1 { (format!("{}|{of}", if kind.starts_with("wifi") { "wifi-forget" } else { "bt-forget" }), r.second_ask) } else { (r.id, r.ask) };
        match ask { Some(a) => self.ask(&a, "Cancel", Asked::Button(id)), None => self.send(id, String::new()) }
    }
}

fn small(p: &std::path::Path, size: u32) -> Option<SharedPixelBuffer<slint::Rgb8Pixel>> {
    let i = image::ImageReader::open(p).ok()?.with_guessed_format().ok()?.decode().ok()?.thumbnail(size, size).into_rgb8();
    Some(SharedPixelBuffer::clone_from_slice(&i, i.width(), i.height()))
}

fn main() {
    let arg = std::env::args().nth(1);
    if let (Some("--language"), Some(code)) = (arg.as_deref(), std::env::args().nth(2)) {
        if let Err(e) = pages::set_language(&code) { eprintln!("{e}"); std::process::exit(1) }
        return;
    }
    let first = arg.as_deref().map_or(Some(3), |a| PAGES.iter().position(|p| p.0 == a));
    let Some(first) = first else { eprintln!("usage: fable-settings [{}]", PAGES.map(|p| p.0).join("|")); std::process::exit(2) };
    if let Err(e) = window(first) { eprintln!("Could not open the window: {e}"); std::process::exit(1) }
}
fn window(first: usize) -> Result<(), slint::PlatformError> {
    let ui = App::new()?;
    slint::set_xdg_app_id("fable-settings")?;
    frame::frame!(ui);
    ui.set_main_pages(pages::MAIN as i32);
    ui.set_gaps(ModelRc::new(VecModel::from_iter(PAGES.map(|p| pages::GAPS.contains(&p.0)))));
    ui.set_person(pages::person().into());
    let (to, rx) = mpsc::channel();
    let model = Rc::new(VecModel::default());
    ui.set_pages(ModelRc::new(VecModel::from_iter(PAGES.map(|p| p.1.into()))));
    ui.set_items(ModelRc::from(model.clone()));
    let ctx = Rc::new(Ctx { ui, to, rows: Default::default(), model, asked: Default::default(), slid: Default::default(), waiting: Default::default(), countdown: Default::default(), past: Default::default() });
    CTX.set(Some(ctx.clone()));
    std::thread::spawn(move || worker(rx));
    let ui = &ctx.ui;
    macro_rules! on { ($set:ident, |$c:ident $(, $a:ident)*| $body:expr) => {{ let w = Rc::downgrade(&ctx); ui.$set(move |$($a),*| if let Some($c) = w.upgrade() { $body }) }} }
    on!(on_show, |c, i| c.show(i as usize));
    on!(on_go, |c, by| c.go(by));
    on!(on_change, |c, i, v| {
        let r = c.rows.borrow().get(i as usize).map(|r| (r.id.clone(), r.kind));
        if let Some((id, kind)) = r { if kind == Kind::Slider { c.slid.set(Some(Instant::now())) } c.send(id, v.into()) }
    });
    on!(on_press, |c, i, b| c.press(i as usize, b));
    on!(on_search, |c, q| c.ui.set_hits(ModelRc::new(VecModel::from_iter(pages::search(&q).into_iter().map(|(page, name)| Hit { page: page as i32, name: name.into() })))));
    on!(on_look, |c, id| c.send(format!("theme|{id}"), String::new()));
    on!(on_picture, |c, p| c.send(format!("picture|{p}"), String::new()));
    on!(on_answer, |c, y, t| c.answer(y, &t));
    let (tick, w) = (Timer::default(), Rc::downgrade(&ctx));
    tick.start(TimerMode::Repeated, pages::LOOK, move || if let Some(c) = w.upgrade() { if pages::is_live(c.page()) && !c.waiting.get() && !c.ui.get_busy() && c.ui.get_ask().is_empty() { c.look() } });
    ctx.show(first);
    ui.run()?;
    CTX.set(None);
    Ok(())
}
