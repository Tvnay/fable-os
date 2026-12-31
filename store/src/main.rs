mod aur;
mod index;
mod ops;
#[allow(dead_code)] // the shell uses the rest
#[path = "../../shell/src/theme.rs"]
mod theme;

use index::{App as Entry, Index, Kind, Source};
use ops::Update;
use slint::{CloseRequestResponse, ComponentHandle, Image, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

slint::include_modules!();

const POPULAR: &[&str] = &["brave-bin", "vlc", "gimp", "libreoffice-fresh", "obs-studio", "krita", "inkscape", "blender", "steam", "thunderbird", "audacity", "kdenlive",
    "telegram-desktop", "signal-desktop", "godot", "chromium", "qbittorrent", "handbrake", "darktable", "lutris", "discord", "keepassxc", "firefox", "mpv"];
const CATEGORIES: &[(&str, &str)] = &[("Trending", ""), ("Popular", ""), ("Internet", ";Network;"), ("Sound & video", ";AudioVideo;"), ("Graphics", ";Graphics;"), ("Games", ";Game;"), ("Office", ";Office;"), ("Development", ";Development;"), ("Tools", ";Utility;")];

enum Ask { Remove(Kind, String, String), UpdateAll }

struct State {
    index: Arc<Index>, trending: Vec<Image>, installed: HashMap<String, String>, picked: HashMap<usize, usize>, icons: HashMap<usize, Option<Image>>,
    list: Vec<usize>, query: String, open: Option<usize>, updates: Option<Vec<Update>>, problems: Vec<String>, plan: aur::Plan, ask: Option<Ask>, preparing: bool,
}
struct Ctx { ui: App, s: RefCell<State> }
thread_local! { static CTX: RefCell<Option<Rc<Ctx>>> = const { RefCell::new(None) }; }

fn colours(ui: &App, t: &theme::Theme) {
    let (c, of) = (ui.global::<C>(), |rgb: u32| slint::Color::from_argb_encoded(0xff00_0000 | rgb));
    c.set_accent(of(t.accent));
}

/// Runs on the window's thread, from any thread.
fn on_ui(f: impl FnOnce(&Rc<Ctx>) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || { let ctx = CTX.with_borrow(|c| c.clone()); if let Some(c) = ctx { f(&c) } });
}

fn label(s: &Source, many: bool) -> SharedString {
    match s.kind {
        Kind::Repo if s.origin.starts_with("cachyos") => "CachyOS".into(),
        Kind::Repo if matches!(s.origin, "core" | "extra" | "multilib") => "Arch".into(),
        Kind::Repo => s.origin.into(),
        Kind::Flat => "Flathub".into(),
        Kind::Aur if many => format!("AUR: {}", s.id).into(),
        Kind::Aur => "AUR".into(),
    }
}
fn ago(t: u64) -> String {
    match index::now().saturating_sub(t) / 86400 { _ if t == 0 => "Unknown".into(), 0 => "Today".into(), 1 => "Yesterday".into(), d if d < 60 => format!("{d} days ago"), d if d < 730 => format!("{} months ago", d / 30), d => format!("{} years ago", d / 365) }
}
fn letter(title: &str) -> SharedString { title.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or("?".into()).into() }
fn strings(v: impl IntoIterator<Item = SharedString>) -> ModelRc<SharedString> { ModelRc::new(VecModel::from_iter(v)) }

impl State {
    fn picked(&self, i: usize, e: &Entry) -> usize {
        self.picked.get(&i).copied().or_else(|| e.sources().position(|s| self.installed.contains_key(s.id))).unwrap_or(0)
    }
    fn source(&self, i: usize) -> Source<'_> { let e = self.index.app(i); let k = self.picked(i, &e); e.sources().nth(k).or(e.sources().next()).unwrap() }
    fn icon(&mut self, i: usize) -> Option<Image> {
        let e = self.index.app(i);
        if let Some(k) = index::TRENDING.iter().position(|t| t.1 == e.title) { return self.trending.get(k).cloned() }
        let path = e.icon.to_string();
        self.icons.entry(i).or_insert_with(|| if path.is_empty() { None } else if path.ends_with(".jxl") { jxl(&path) } else { Image::load_from_path(path.as_ref()).ok() }).clone()
    }
    fn row(&mut self, i: usize) -> Row {
        let icon = self.icon(i);
        let e = self.index.app(i);
        let picked = self.picked(i, &e);
        let s = self.source(i);
        let many = e.sources().filter(|s| s.kind == Kind::Aur).count() > 1;
        Row {
            app: i as i32, title: e.title.into(), summary: e.summary.into(), has_icon: icon.is_some(), icon: icon.unwrap_or_default(), letter: letter(e.title),
            sources: strings(e.sources().map(|s| label(&s, many))), picked: picked as i32, installed: self.installed.contains_key(s.id), aur: s.kind == Kind::Aur,
        }
    }
}

/// Arch ships its catalogue icons as JPEG XL, which Slint cannot read.
fn jxl(path: &str) -> Option<Image> { pixels(path).map(Image::from_rgba8) }
fn pixels(path: &str) -> Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>> {
    let render = jxl_oxide::JxlImage::builder().open(path).ok()?.render_frame(0).ok()?;
    let mut s = render.stream();
    let (w, h, n) = (s.width(), s.height(), s.channels() as usize);
    let mut raw = vec![0u8; w as usize * h as usize * n];
    s.write_to_buffer(&mut raw);
    let mut out = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(w, h);
    for (to, p) in out.make_mut_slice().iter_mut().zip(raw.chunks_exact(n)) {
        *to = match p { [r, g, b, a, ..] => [*r, *g, *b, *a], [r, g, b] => [*r, *g, *b, 255], [v, a] => [*v, *v, *v, *a], _ => [p[0], p[0], p[0], 255] }.into();
    }
    Some(out)
}
/// The icon as a file the launcher can read: PNG and SVG stay as they are, JPEG XL is kept as PNG.
fn plain_icon(path: &str) -> Option<String> {
    if !path.ends_with(".jxl") { return Some(path.into()).filter(|p: &String| !p.is_empty()) }
    let to = index::cache().join("icons").join(std::path::Path::new(path).with_extension("png").file_name()?);
    if !to.exists() {
        let px = pixels(path)?;
        std::fs::create_dir_all(to.parent()?).ok()?;
        // Under another name first, so that nobody reads half a picture.
        let part = to.with_extension(std::process::id().to_string());
        let mut e = png::Encoder::new(std::fs::File::create(&part).ok()?, px.width(), px.height());
        e.set_color(png::ColorType::Rgba);
        e.write_header().ok()?.write_image_data(px.as_bytes()).ok()?;
        std::fs::rename(part, &to).ok()?;
    }
    Some(to.display().to_string())
}

/// Apps the launcher offers for these words: not installed yet, and things people open. A package that is no app only counts by its full name.
fn offers(x: &Index, words: &str, installed: &HashMap<String, String>) -> Vec<usize> {
    let name = words.trim().to_lowercase().replace(' ', "-");
    let hits: Vec<usize> = x.search(words, 80).into_iter().filter(|&i| !x.app(i).sources().any(|s| installed.contains_key(s.id))).collect();
    let mut good: Vec<usize> = hits.iter().copied().filter(|&i| x.app(i).is_app() || x.app(i).sources().any(|s| index::parent(s.id) == name)).collect();
    if good.is_empty() { good = hits }
    good.truncate(6);
    good
}
fn find(words: &str) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let x = match Index::load() {
        Ok(x) => x,
        Err(_) => { let _ = index::refresh_aur(); index::build()?; Index::load()? }
    };
    for i in offers(&x, words, &ops::installed()) {
        let e = x.app(i);
        let Some(s) = e.sources().next() else { continue };
        let own = index::TRENDING.iter().find(|t| t.1 == e.title).map(|t| format!("/usr/share/fable-os/store/{}.png", t.0));
        println!("{}\t{}\t{}\t{}\t{}", s.kind.letter(), s.id, e.title, e.summary, own.or_else(|| plain_icon(e.icon)).unwrap_or_default());
    }
    Ok(())
}

/// Rows are made only when the list scrolls to them, so 1,000 installed packages cost nothing until seen.
struct Rows(Rc<Ctx>, Vec<usize>);
impl slint::Model for Rows {
    type Data = Row;
    fn row_count(&self) -> usize { self.1.len() }
    fn row_data(&self, i: usize) -> Option<Row> { self.1.get(i).map(|&a| self.0.s.borrow_mut().row(a)) }
    fn model_tracker(&self) -> &dyn slint::ModelTracker { &() }
}

impl Ctx {
    fn show_list(self: &Rc<Self>, keep_place: bool) {
        let (ui, tab) = (&self.ui, self.ui.get_tab());
        if !keep_place { ui.set_scroll(0.0) }
        if tab == 2 { return self.show_updates() }
        let mut s = self.s.borrow_mut();
        let x = s.index.clone();
        let q = s.query.trim().to_lowercase();
        let list = if tab == 1 {
            let mut v: Vec<(bool, String, usize)> = (0..x.len()).filter_map(|i| {
                let e = x.app(i);
                (e.sources().any(|src| s.installed.contains_key(src.id)) && q.split_whitespace().all(|w| e.key.contains(w))).then(|| (!e.is_app(), e.title.to_lowercase(), i))
            }).collect();
            v.sort();
            v.into_iter().map(|v| v.2).collect()
        } else if !q.is_empty() { x.search(&q, 80) }
        else if ui.get_category() == 0 { index::TRENDING.iter().filter_map(|t| x.find(Kind::Repo, t.0).or_else(|| x.find(Kind::Aur, &format!("{}-bin", t.0))).map(|f| f.0)).collect() }
        else if ui.get_category() == 1 { POPULAR.iter().filter_map(|p| x.find(Kind::Repo, p).map(|f| f.0)).collect() }
        else {
            let cat = CATEGORIES[ui.get_category() as usize].1;
            let mut v: Vec<(String, usize)> = (0..x.len()).filter(|&i| x.app(i).cats.contains(cat)).map(|i| (x.app(i).title.to_lowercase(), i)).collect();
            v.sort();
            v.into_iter().map(|v| v.1).collect()
        };
        s.list = list.clone();
        let message = if s.preparing && x.len() == 0 { "Preparing the catalogue. This takes a few seconds the first time.".to_string() }
            else if !q.is_empty() { format!("Nothing found for “{}”", s.query.trim()) } else { "Nothing here".into() };
        drop(s);
        ui.set_message(message.into());
        ui.set_rows(ModelRc::new(Rows(self.clone(), list)));
    }
    fn show_updates(self: &Rc<Self>) {
        let mut s = self.s.borrow_mut();
        let ups = s.updates.clone();
        self.ui.set_updates(ups.as_ref().map_or(-1, |u| u.len() as i32));
        let x = s.index.clone();
        let rows: Vec<Row> = ups.unwrap_or_default().iter().enumerate().map(|(n, u)| {
            let found = x.find(u.kind, &u.id).map(|f| f.0);
            let icon = found.and_then(|i| s.icon(i));
            let title = found.map_or(u.id.as_str(), |i| x.app(i).title);
            let from = match u.kind { Kind::Repo => "System", Kind::Flat => "Flathub", Kind::Aur => "AUR" };
            Row { app: -(n as i32) - 1, title: title.into(), letter: letter(title), summary: if u.old.is_empty() { u.new.clone() } else { format!("{}  →  {}", u.old, u.new) }.into(),
                has_icon: icon.is_some(), icon: icon.unwrap_or_default(), sources: strings([from.into()]), picked: 0, installed: true, aur: u.kind == Kind::Aur }
        }).collect();
        self.ui.set_message("".into());
        self.ui.set_problems(s.problems.join("\n").into());
        self.ui.set_rows(ModelRc::new(VecModel::from(rows)));
    }
    /// Update rows count down from -1; turn one into its place in the index.
    fn entry(&self, app: i32) -> Option<usize> {
        if app >= 0 { return Some(app as usize) }
        let mut s = self.s.borrow_mut();
        let u = s.updates.as_ref()?.get((-app - 1) as usize)?.clone();
        let x = s.index.clone();
        let (i, _) = x.find(u.kind, &u.id)?;
        let k = x.app(i).sources().position(|o| o.kind == u.kind && o.id == u.id)?;
        s.picked.insert(i, k);
        Some(i)
    }
    fn show_app(self: &Rc<Self>, i: usize) {
        let mut s = self.s.borrow_mut();
        s.open = Some(i);
        let row = s.row(i);
        let src = s.source(i);
        let from = match src.kind { Kind::Repo => format!("The {} repository, checked and signed by its maintainers", src.origin), Kind::Flat => "Flathub, runs in its own sandbox".into(), Kind::Aur => "The AUR, uploaded by a community member".into() };
        let mut facts = vec![("Version", src.version.to_string()), ("Comes from", from), ("Package", src.id.into())];
        if let Some(v) = s.installed.get(src.id).filter(|v| !v.is_empty()) { facts.insert(0, ("Installed version", v.clone())) }
        if src.kind == Kind::Aur {
            facts.extend([("Maintainer", if src.origin.is_empty() { "Nobody".into() } else { src.origin.into() }), ("Votes", src.votes.to_string()), ("First added", ago(src.first)), ("Last changed", ago(src.modified))]);
            if src.outdated { facts.push(("Note", "Marked as out of date".into())) }
        }
        facts.retain(|f| !f.1.is_empty());
        self.ui.set_facts(ModelRc::new(VecModel::from_iter(facts.into_iter().map(|(n, v)| Fact { name: n.into(), value: v.into() }))));
        self.ui.set_app(row);
    }
    fn refresh(self: &Rc<Self>) {
        self.s.borrow_mut().installed = ops::installed();
        self.show_list(true);
        let open = self.s.borrow().open;
        if let Some(i) = open.filter(|_| self.ui.get_page() > 0) { self.show_app(i) }
    }

    /// One change at a time, on its own thread, with its output in the bar at the bottom.
    fn job(self: &Rc<Self>, doing: String, done: String, failed: String, work: impl FnOnce(&dyn Fn(&str)) -> ops::Res<()> + Send + 'static, after: impl FnOnce(&Rc<Ctx>, bool) + Send + 'static) {
        if self.ui.get_busy() { return }
        self.ui.set_busy(true);
        self.ui.set_failed(false);
        self.ui.set_log("".into());
        self.ui.set_status(doing.into());
        std::thread::spawn(move || {
            let log = Arc::new(Mutex::new((VecDeque::<String>::new(), false)));
            let line = |l: &str| {
                let mut g = log.lock().unwrap();
                g.0.push_back(l.chars().take(400).collect());
                if g.0.len() > 300 { g.0.pop_front(); }
                if std::mem::replace(&mut g.1, true) { return } // one redraw is already on its way
                let log = log.clone();
                on_ui(move |c| { let mut g = log.lock().unwrap(); g.1 = false; c.ui.set_log(g.0.make_contiguous().join("\n").into()) });
            };
            let result = work(&line).map_err(|e| e.to_string());
            on_ui(move |c| {
                c.ui.set_busy(false);
                c.ui.set_failed(result.is_err());
                c.ui.set_status(match &result { Ok(()) => done, Err(e) => format!("{failed}: {}", e.lines().collect::<Vec<_>>().join(" ")) }.into());
                after(c, result.is_ok());
                c.refresh();
            });
        });
    }
    fn act(self: &Rc<Self>, app: i32) {
        let Some(i) = self.entry(app) else { return };
        let s = self.s.borrow();
        let (kind, id, title) = { let src = s.source(i); (src.kind, src.id.to_string(), s.index.app(i).title.to_string()) };
        let (has, x) = (s.installed.contains_key(&id), s.index.clone());
        drop(s);
        if (has && app >= 0) || (app < 0 && kind != Kind::Aur) { return self.open(i) }
        if kind != Kind::Aur { return self.job(format!("Installing {title}…"), format!("{title} is installed"), format!("Could not install {title}"), move |l| ops::install(kind, &id, l), |_, _| ()) }
        self.show_app(i);
        let slot = Arc::new(Mutex::new(None));
        let put = slot.clone();
        self.job(format!("Getting the build files of {title}…"), String::new(), format!("Could not get {title}"), move |l| { *put.lock().unwrap() = Some(aur::plan(&x, &id, l)?); Ok(()) }, move |c, ok| {
            let Some(plan) = slot.lock().unwrap().take().filter(|_| ok) else { return };
            c.ui.set_warnings(strings(plan.warnings.iter().map(|w| w.into())));
            let mut text = format!("Builds, in this order: {}\n", plan.items.iter().map(|i| i.base.as_str()).collect::<Vec<_>>().join(", "));
            if !plan.repo_deps.is_empty() { text += &format!("Also installs from the repositories: {}\n", plan.repo_deps.join(", ")) }
            c.ui.set_review_text(format!("{text}\n{}", plan.text).into());
            c.ui.set_review_root(plan.root_scripts);
            c.s.borrow_mut().plan = plan;
            c.ui.set_page(2);
        });
    }
    fn build(self: &Rc<Self>) {
        let s = self.s.borrow();
        let Some(i) = s.open else { return };
        let (id, title, plan) = (s.source(i).id.to_string(), s.index.app(i).title.to_string(), s.plan.clone());
        drop(s);
        self.job(format!("Building {title}…"), format!("{title} is installed"), format!("Could not install {title}"), move |l| aur::install(&plan, &id, l), |c, ok| if ok { c.ui.set_page(1); c.check_updates() });
    }
    fn open(self: &Rc<Self>, i: usize) { self.show_app(i); self.ui.set_page(1) }
    /// Opens the page of an app with this source chosen.
    fn show_source(self: &Rc<Self>, kind: Kind, id: &str) -> bool {
        let x = self.s.borrow().index.clone();
        let Some((i, _)) = x.find(kind, id) else { return false };
        let k = x.app(i).sources().position(|s| s.kind == kind && s.id == id).unwrap_or(0);
        self.s.borrow_mut().picked.insert(i, k);
        self.open(i);
        true
    }
    fn ask(&self, text: String, yes: &str, what: Ask) { self.s.borrow_mut().ask = Some(what); self.ui.set_ask_yes(yes.into()); self.ui.set_ask(text.into()) }
    fn remove(self: &Rc<Self>, app: i32) {
        let Some(i) = self.entry(app) else { return };
        let s = self.s.borrow();
        let (kind, id, title) = { let src = s.source(i); (src.kind, src.id.to_string(), s.index.app(i).title.to_string()) };
        drop(s);
        match ops::removal(kind, &id) {
            Ok(all) => {
                let others: Vec<_> = all.into_iter().filter(|n| *n != id).collect();
                let extra = if others.is_empty() { String::new() } else { format!("\n\nThis also removes {} package{} nothing else needs: {}", others.len(), if others.len() == 1 { "" } else { "s" }, others.join(", ")) };
                self.ask(format!("Remove {title}? Your own files and settings stay.{extra}"), "Remove", Ask::Remove(kind, id, title));
            }
            Err(e) => { self.ui.set_failed(true); self.ui.set_status(format!("Could not remove {title}: {}", e.to_string().lines().last().unwrap_or("")).into()) }
        }
    }
    fn answer(self: &Rc<Self>, yes: bool) {
        self.ui.set_ask("".into());
        let what = self.s.borrow_mut().ask.take();
        match what.filter(|_| yes) {
            Some(Ask::Remove(kind, id, title)) => self.job(format!("Removing {title}…"), format!("{title} was removed"), format!("Could not remove {title}"), move |l| ops::remove(kind, &id, l), |_, _| ()),
            Some(Ask::UpdateAll) => {
                let flat = self.s.borrow().updates.iter().flatten().any(|u| u.kind == Kind::Flat);
                self.job("Updating the system…".into(), "Updated. Restart the computer if the kernel or desktop changed.".into(), "The update did not finish".into(), move |l| ops::update_all(flat, l), |c, _| { c.check_updates(); c.prepare() });
            }
            None => {}
        }
    }
    fn check_updates(self: &Rc<Self>) {
        let x = self.s.borrow().index.clone();
        if x.len() == 0 { return }
        std::thread::spawn(move || {
            let (ups, problems) = ops::updates(&x);
            on_ui(move |c| {
                c.ui.set_updates(ups.len() as i32);
                { let mut s = c.s.borrow_mut(); s.updates = Some(ups); s.problems = problems; }
                if c.ui.get_tab() == 2 { c.show_updates() }
            });
        });
    }
    /// Rebuilds the catalogue in a separate process when something it was made from has changed.
    fn prepare(self: &Rc<Self>) {
        self.s.borrow_mut().preparing = true;
        std::thread::spawn(|| {
            let ok = std::env::current_exe().and_then(|me| std::process::Command::new(me).arg("--index").status()).is_ok_and(|s| s.success());
            let new = if ok { Index::load().ok() } else { None };
            on_ui(move |c| {
                let open = { let s = c.s.borrow(); s.open.map(|i| { let src = s.source(i); (src.kind, src.id.to_string()) }) };
                { let mut s = c.s.borrow_mut(); s.preparing = false; if let Some(x) = new.filter(|x| x.len() > 0) { s.index = Arc::new(x); s.picked.clear(); s.icons.clear(); s.open = None; } }
                if !c.ui.get_busy() && c.ui.get_page() > 0 && !open.is_some_and(|(kind, id)| c.show_source(kind, &id)) { c.ui.set_page(0) }
                c.show_list(true);
                c.check_updates();
            });
        });
    }
}

fn window(updates: bool, show: Option<(Kind, &str)>) -> Result<(), slint::PlatformError> {
    let ui = App::new()?;
    slint::set_xdg_app_id("fable-store")?;
    colours(&ui, theme::current());
    theme::watch(|t| on_ui(move |c| colours(&c.ui, t)));
    ui.set_categories(strings(CATEGORIES.iter().map(|c| c.0.into())));
    if let Ok(o) = std::process::Command::new("fc-match").args(["-f", "%{family[0]}", "monospace"]).output() { ui.set_mono(String::from_utf8_lossy(&o.stdout).as_ref().into()) }
    let index = Arc::new(Index::load().unwrap_or_else(|_| Index::empty()));
    let trending = slint::Model::iter(&ui.get_trending_icons()).collect();
    let ctx = Rc::new(Ctx { ui, s: RefCell::new(State { index, trending, installed: ops::installed(), picked: HashMap::new(), icons: HashMap::new(), list: vec![], query: String::new(), open: None, updates: None, problems: vec![], plan: Default::default(), ask: None, preparing: false }) });
    CTX.set(Some(ctx.clone()));
    let ui = &ctx.ui;
    macro_rules! on { ($set:ident, |$c:ident $(, $a:ident)*| $body:expr) => {{ let w = Rc::downgrade(&ctx); ui.$set(move |$($a),*| if let Some($c) = w.upgrade() { $body }) }} }
    on!(on_search, |c, t| { c.s.borrow_mut().query = t.to_string(); if c.ui.get_tab() == 2 { c.ui.set_tab(0) } c.ui.set_page(0); c.show_list(false) });
    on!(on_open_tab, |c, t| { c.s.borrow_mut().query.clear(); c.ui.invoke_clear_search(); c.ui.set_tab(t); c.ui.set_page(0); c.show_list(false) });
    on!(on_open_category, |c, i| { c.ui.set_category(i); c.show_list(false) });
    on!(on_open_app, |c, a| if let Some(i) = c.entry(a) { c.open(i) });
    on!(on_pick, |c, a, k| if a >= 0 { c.s.borrow_mut().picked.insert(a as usize, k as usize); if c.ui.get_page() == 1 { c.show_app(a as usize) } c.show_list(true) });
    on!(on_act, |c, a| c.act(a));
    on!(on_remove, |c, a| c.remove(a));
    on!(on_update_all, |c| c.ask("Update everything now? Save your work first.\n\nAUR packages are not included. Review those one by one.".into(), "Update", Ask::UpdateAll));
    on!(on_build, |c| c.build());
    on!(on_answer, |c, y| c.answer(y));
    on!(on_dismiss, |c| c.ui.set_status("".into()));
    let w = Rc::downgrade(&ctx);
    ui.window().on_close_requested(move || match w.upgrade() {
        Some(c) if c.ui.get_busy() => { c.ui.set_status("Still working. Stopping halfway could break packages, so please wait.".into()); CloseRequestResponse::KeepWindowShown }
        _ => CloseRequestResponse::HideWindow,
    });
    if updates { ctx.ui.set_tab(2) }
    ctx.show_list(false);
    if let Some((kind, id)) = show && !ctx.show_source(kind, id) { ctx.ui.set_status(format!("{id} is not in the catalogue any more").into()) }
    if index::is_fresh() && !index::aur_is_old() { ctx.check_updates() } else { ctx.prepare() }
    ui.invoke_focus_search();
    ui.run()?;
    CTX.set(None);
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(|s| s.as_str()) {
        Some("--index") => {
            if let Err(e) = index::refresh_aur() { eprintln!("{e}") } // offline is fine: use the last list
            if let Err(e) = if index::is_fresh() { Ok(()) } else { index::build() } { eprintln!("{e}"); std::process::exit(1) }
        }
        Some("search") => match Index::load() {
            Ok(x) => {
                let t = std::time::Instant::now();
                let hits = x.search(&args[1..].join(" "), 12);
                eprintln!("{} apps searched in {:?}", x.len(), t.elapsed());
                for i in hits { let a = x.app(i); println!("{:<28.28} {:<44.44} {}", a.title, a.summary, a.sources().map(|s| format!("{} {}", label(&s, true), s.version)).take(4).collect::<Vec<_>>().join(", ")) }
            }
            Err(_) => { eprintln!("Run `fable-store --index` first"); std::process::exit(1) }
        },
        // For the launcher: apps that could be installed, one per line.
        Some("find") => if let Err(e) = find(&args[1..].join(" ")) { eprintln!("{e}"); std::process::exit(1) },
        None | Some("updates" | "show") => if let Err(e) = window(args.first().is_some_and(|a| a == "updates"), args.get(1).zip(args.get(2)).map(|(k, id)| (Kind::of(k), id.as_str()))) { eprintln!("Could not open the window: {e}"); std::process::exit(1) },
        Some(_) => { eprintln!("Usage: fable-store [updates | show r|f|a NAME | find WORDS | search WORDS | --index]"); std::process::exit(2) }
    }
}

#[cfg(test)]
mod tests {
    #[test] fn offers_what_is_not_there() {
        let line = |name: &str, title: &str, cats: &str| format!("{name}|{}|\t{title}\t\t\t{cats}\tr\x1f{name}\x1f1\x1fextra\x1f0\x1f0\x1f0\x1f0\x1f{name}\n", title.to_lowercase());
        let x = super::Index::new(format!("sig\n{}{}{}{}", line("firefox", "Firefox", ";Network;"), line("firefox-dev", "Firefox Developer Edition", ";Network;"), line("firefox-i18n-de", "firefox-i18n-de", ""), line("firefly-bin", "firefly-bin", "")));
        let names = |q: &str, has: &str| super::offers(&x, q, &[(has.to_string(), String::new())].into()).into_iter().map(|i| x.app(i).title).collect::<Vec<_>>();
        assert_eq!(names("firef", ""), ["Firefox", "Firefox Developer Edition"]);
        assert_eq!(names("firefox", "firefox"), ["Firefox Developer Edition"]);
        assert_eq!(names("firefly", ""), ["firefly-bin"]);
        assert_eq!(names("i18n", ""), ["firefox-i18n-de"], "nothing better");
    }
    #[test] fn reads_arch_icons() {
        let Some(icon) = std::fs::read_dir("/usr/share/swcatalog/icons/archlinux-arch-extra/64x64").into_iter().flatten().flatten().find(|f| f.path().extension().is_some_and(|e| e == "jxl")) else { return };
        assert_eq!(super::jxl(icon.path().to_str().unwrap()).unwrap().size(), (64, 64).into());
    }
}
