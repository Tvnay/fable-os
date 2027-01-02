mod aur;
mod images;
mod index;
mod ops;
#[path = "../../kit/frame.rs"]
mod frame;

use index::{App as Entry, Index, Kind, Source};
use ops::Update;
use slint::{CloseRequestResponse, ComponentHandle, Image, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

slint::include_modules!();

const POPULAR: &[&str] = &["brave-bin", "vlc", "gimp", "libreoffice-fresh", "obs-studio", "krita", "inkscape", "blender", "steam", "thunderbird", "audacity", "kdenlive",
    "telegram-desktop", "signal-desktop", "godot", "chromium", "qbittorrent", "handbrake", "darktable", "lutris", "discord", "keepassxc", "firefox", "mpv"];
const CATEGORIES: &[(&str, &str)] = &[("Trending", ""), ("Popular", ""), ("Internet", ";Network;"), ("Sound & video", ";AudioVideo;"), ("Graphics", ";Graphics;"), ("Games", ";Game;"), ("Office", ";Office;"), ("Development", ";Development;"), ("Tools", ";Utility;")];

/// Apps in the big picture on the home page, and the two smaller ones beside it: title, text, category, apps.
const POSTERS: &[&str] = &["PhotoCraft", "WordCraft", "FilmCraft", "VLC media player", "Craft Anything"];
const TOPICS: &[(&str, &str, &str, [&str; 3])] = &[("Time to play", "Games and launchers", "Games", ["steam", "lutris", "godot"]), ("Make something", "Draw, paint and design", "Graphics", ["krita", "inkscape", "blender"])];

enum Ask { Remove(Kind, String, String), UpdateAll }

struct State {
    index: Arc<Index>, file: Option<PathBuf>, trending: Vec<Image>, installed: HashMap<String, String>, picked: HashMap<usize, usize>, icons: HashMap<usize, Option<Image>>,
    list: Vec<usize>, query: String, open: Option<usize>, updates: Option<Vec<Update>>, problems: Vec<String>, plan: aur::Plan, ask: Option<Ask>, preparing: bool,
}
struct Ctx { ui: App, s: RefCell<State> }
thread_local! { static CTX: RefCell<Option<Rc<Ctx>>> = const { RefCell::new(None) }; }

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
        Kind::Image => "AppImage".into(),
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
        let group = CATEGORIES[2..].iter().find(|c| e.cats.contains(c.1)).map_or("", |c| c.0);
        let s = self.source(i);
        let many = e.sources().filter(|s| s.kind == Kind::Aur).count() > 1;
        Row {
            app: i as i32, title: e.title.into(), summary: e.summary.into(), group: group.into(), from: label(&s, false), has_icon: icon.is_some(), icon: icon.unwrap_or_default(), letter: letter(e.title),
            sources: strings(e.sources().map(|s| label(&s, many))), picked: picked as i32, installed: self.installed.contains_key(s.id), aur: s.kind == Kind::Aur, image: s.kind == Kind::Image,
        }
    }
}

/// The strongest colour of an icon, dark enough for white text on it.
fn tint(icon: Option<&Image>) -> slint::Color {
    let px = icon.and_then(|i| i.to_rgba8());
    let mut sum = [0f32; 4];
    for p in px.iter().flat_map(|p| p.as_slice()) {
        let c = [p.r, p.g, p.b].map(|v| v as f32);
        let (most, least) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
        let w = (most - least) * (most - least) * p.a as f32;
        for (s, c) in sum.iter_mut().zip(c) { *s += c * w }
        sum[3] += w;
    }
    if sum[3] < 1. { return slint::Color::from_rgb_u8(0x35, 0x5f, 0x8f) }
    let c = [sum[0], sum[1], sum[2]].map(|v| v / sum[3]);
    let light = (0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]).max(1.);
    let c = c.map(|v| (v * (92. / light).min(1.)) as u8);
    slint::Color::from_rgb_u8(c[0], c[1], c[2])
}
/// A screenshot from the maker of the app, in the size the page shows it.
fn shot(url: &str) -> Option<slint::SharedPixelBuffer<slint::Rgb8Pixel>> {
    let out = std::process::Command::new("curl").args(["-fsSL", "--proto", "=https", "--max-time", "20", "--max-filesize", "12M", "-A", "fable-store", "--"]).arg(url).output().ok()?;
    let mut r = image::ImageReader::new(std::io::Cursor::new(out.stdout)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(8000), Some(8000));
    r.limits(limits);
    let i = r.decode().ok()?;
    let i = if i.height() > 540 { i.thumbnail(1600, 540) } else { i }.into_rgb8();
    Some(slint::SharedPixelBuffer::clone_from_slice(&i, i.width(), i.height()))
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
    let x = match Index::load(None) {
        Ok(x) => x,
        Err(_) => { let _ = index::refresh_aur(); index::build()?; Index::load(None)? }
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
fn trending(x: &Index) -> Vec<usize> { index::TRENDING.iter().filter_map(|t| x.find(Kind::Repo, t.0).or_else(|| x.find(Kind::Aur, &format!("{}-bin", t.0))).map(|f| f.0)).collect() }
fn popular(x: &Index) -> Vec<usize> { POPULAR.iter().filter_map(|p| x.find(Kind::Repo, p).map(|f| f.0)).collect() }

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
        let home = tab == 0 && self.s.borrow().query.trim().is_empty() && self.s.borrow().index.len() > 0;
        ui.set_home(home);
        if home { return self.show_home() }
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
        else if ui.get_category() == 0 { trending(&x) }
        else if ui.get_category() == 1 { popular(&x) }
        else {
            let cat = CATEGORIES[ui.get_category() as usize].1;
            let mut v: Vec<(String, usize)> = (0..x.len()).filter(|&i| x.app(i).cats.contains(cat)).map(|i| (x.app(i).title.to_lowercase(), i)).collect();
            v.sort();
            v.into_iter().map(|v| v.1).collect()
        };
        s.list = list.clone();
        let message = if s.preparing { "Preparing the catalogue. This takes a few seconds the first time.".to_string() }
            else if !q.is_empty() { format!("Nothing found for “{}”", s.query.trim()) } else { "Nothing here".into() };
        drop(s);
        ui.set_message(message.into());
        ui.set_rows(ModelRc::new(Rows(self.clone(), list)));
    }
    fn show_home(self: &Rc<Self>) {
        let mut s = self.s.borrow_mut();
        let x = s.index.clone();
        let (new, known) = (trending(&x), popular(&x));
        let posters: Vec<Poster> = POSTERS.iter().filter_map(|t| new.iter().chain(&known).find(|&&i| x.app(i).title == *t)).map(|&i| Poster { tint: tint(s.icon(i).as_ref()), row: s.row(i) }).collect();
        let topics: Vec<Topic> = TOPICS.iter().filter_map(|(title, text, cat, apps)| {
            let category = CATEGORIES.iter().position(|c| c.0 == *cat)?;
            let icons: Vec<Image> = apps.iter().filter_map(|p| x.find(Kind::Repo, p)).filter_map(|f| s.icon(f.0)).collect();
            Some(Topic { title: (*title).into(), text: (*text).into(), category: category as i32, tint: self.ui.invoke_tone(category as i32), icons: ModelRc::new(VecModel::from(icons)) })
        }).collect();
        let message = if s.preparing { "Preparing the catalogue. This takes a few seconds the first time." } else { "" };
        drop(s);
        self.ui.set_message(message.into());
        self.ui.set_posters(ModelRc::new(VecModel::from(posters)));
        self.ui.set_topics(ModelRc::new(VecModel::from(topics)));
        let shelf = |title: &str, category, apps| Shelf { title: title.into(), category, rows: ModelRc::new(Rows(self.clone(), apps)) };
        self.ui.set_shelves(ModelRc::new(VecModel::from(vec![shelf("Trending apps", 0, new), shelf("Popular apps", 1, known)])));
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
            let from = match u.kind { Kind::Repo => "System", Kind::Flat => "Flathub", _ => "AUR" };
            Row { app: -(n as i32) - 1, title: title.into(), letter: letter(title), summary: if u.old.is_empty() { u.new.clone() } else { format!("{}  →  {}", u.old, u.new) }.into(),
                group: "".into(), from: from.into(), has_icon: icon.is_some(), icon: icon.unwrap_or_default(), sources: strings([from.into()]), picked: 0, installed: true, aur: u.kind == Kind::Aur, image: false }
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
        let other = s.open.replace(i) != Some(i) || self.ui.get_page() == 0;
        let row = s.row(i);
        let colour = tint(s.icon(i).as_ref());
        let src = s.source(i);
        let from = match src.kind { Kind::Repo => format!("The {} repository, checked and signed by its maintainers", src.origin), Kind::Flat => "Flathub, runs in its own sandbox".into(), Kind::Aur => "The AUR, uploaded by a community member".into(), Kind::Image => "A file from outside the store, which nobody checked".into() };
        let mut facts = vec![("Version", src.version.to_string()), ("Comes from", from), if src.kind == Kind::Image { ("File", src.origin.into()) } else { ("Package", src.id.into()) }];
        if let Some(v) = s.installed.get(src.id).filter(|v| !v.is_empty() && src.kind != Kind::Image) { facts.insert(0, ("Installed version", v.clone())) }
        if src.kind == Kind::Aur {
            facts.extend([("Maintainer", if src.origin.is_empty() { "Nobody".into() } else { src.origin.into() }), ("Votes", src.votes.to_string()), ("First added", ago(src.first)), ("Last changed", ago(src.modified))]);
            if src.outdated { facts.push(("Note", "Marked as out of date".into())) }
        }
        facts.retain(|f| !f.1.is_empty());
        self.ui.set_facts(ModelRc::new(VecModel::from_iter(facts.into_iter().map(|(n, v)| Fact { name: n.into(), value: v.into() }))));
        self.ui.set_opens(row.installed && (row.image || ops::launcher(src.kind, src.id).is_some()));
        self.ui.set_app(row);
        let x = s.index.clone();
        drop(s);
        if !other { return }
        self.ui.set_tint(colour);
        self.ui.set_about("".into());
        self.ui.set_shots(Default::default());
        self.ui.set_shots_coming(false);
        std::thread::spawn(move || {
            let here = move |c: &Rc<Ctx>| c.s.borrow().open == Some(i) && c.ui.get_page() > 0;
            let (about, urls) = index::details(&x.app(i));
            drop(x);
            let coming = !urls.is_empty();
            on_ui(move |c| if here(c) { c.ui.set_about(about.into()); c.ui.set_shots_coming(coming) });
            let all: Vec<_> = urls.into_iter().map(|u| std::thread::spawn(move || shot(&u))).collect();
            let all: Vec<_> = all.into_iter().filter_map(|t| t.join().ok().flatten()).collect();
            on_ui(move |c| if here(c) { c.ui.set_shots(ModelRc::new(VecModel::from_iter(all.into_iter().map(Image::from_rgb8)))); c.ui.set_shots_coming(false) });
        });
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
        if (has && app >= 0) || (app < 0 && kind != Kind::Aur) || (kind == Kind::Image && self.ui.get_page() == 0) { return self.open(i) }
        if kind == Kind::Image {
            let slot = Arc::new(Mutex::new(None));
            let put = slot.clone();
            return self.job(format!("Adding {title}…"), format!("{title} is with your apps now. You can delete the file you opened."), format!("Could not add {title}"), move |_| { *put.lock().unwrap() = Some(images::add(id.as_ref())?); Ok(()) }, move |c, ok| if ok {
                c.s.borrow_mut().file = None;
                c.read_again(slot.lock().unwrap().take().map(|l| (Kind::Image, l.display().to_string())));
            });
        }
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
                let extra = if kind == Kind::Image { "\n\nThe AppImage goes to the trash.".into() } else { extra };
                self.ask(format!("Remove {title}? Your own files and settings stay.{extra}"), "Remove", Ask::Remove(kind, id, title));
            }
            Err(e) => { self.ui.set_failed(true); self.ui.set_status(format!("Could not remove {title}: {}", e.to_string().lines().last().unwrap_or("")).into()) }
        }
    }
    fn answer(self: &Rc<Self>, yes: bool) {
        self.ui.set_ask("".into());
        let what = self.s.borrow_mut().ask.take();
        match what.filter(|_| yes) {
            Some(Ask::Remove(kind, id, title)) => self.job(format!("Removing {title}…"), format!("{title} was removed"), format!("Could not remove {title}"), move |l| ops::remove(kind, &id, l), move |c, ok| if ok && kind == Kind::Image { c.read_again(None) }),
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
            on_ui(move |c| {
                c.s.borrow_mut().preparing = false;
                if ok && !c.ui.get_busy() { let open = { let s = c.s.borrow(); s.open.map(|i| { let src = s.source(i); (src.kind, src.id.to_string()) }) }; c.read_again(open) }
                c.show_list(true);
                c.check_updates();
            });
        });
    }
    /// Reads the catalogue again and shows this app in it, if one was open.
    fn read_again(self: &Rc<Self>, open: Option<(Kind, String)>) {
        let file = self.s.borrow().file.clone();
        let x = Index::load(file.as_deref()).unwrap_or_else(|_| Index::empty(file.as_deref()));
        { let mut s = self.s.borrow_mut(); s.index = Arc::new(x); s.picked.clear(); s.icons.clear(); s.open = None; }
        if self.ui.get_page() > 0 && !open.is_some_and(|(kind, id)| self.show_source(kind, &id)) { self.ui.set_page(0) }
        self.show_list(true);
    }
    /// Shows an AppImage from anywhere on the computer.
    fn open_image(self: &Rc<Self>, file: PathBuf) {
        let id = images::launcher_of(&file).unwrap_or(file.clone()).display().to_string();
        self.s.borrow_mut().file = Some(file);
        self.read_again(None);
        if !self.show_source(Kind::Image, &id) { self.ui.set_failed(true); self.ui.set_status("This is not an AppImage, or it is damaged".into()) }
    }
    fn choose_image(self: &Rc<Self>) {
        std::thread::spawn(|| {
            use std::os::unix::ffi::OsStrExt;
            let out = std::process::Command::new("fable-files").args(["--pick", "open", "--suit", "*.appimage", "--title", "Choose an AppImage", "--button", "Open"]).output();
            on_ui(move |c| match out {
                Ok(o) => if let Some(f) = o.stdout.strip_suffix(&[0]) { c.open_image(std::ffi::OsStr::from_bytes(f).into()) },
                Err(_) => { c.ui.set_failed(true); c.ui.set_status("Choosing a file needs Fable Files, which is not installed".into()) }
            });
        });
    }
    /// Starts an app. An AppImage that ends at once with an error is worth a word.
    fn launch(self: &Rc<Self>, app: i32) {
        let Some(i) = self.entry(app) else { return };
        let (kind, id, title) = { let s = self.s.borrow(); let o = s.source(i); (o.kind, o.id.to_string(), s.index.app(i).title.to_string()) };
        self.ui.set_failed(false);
        self.ui.set_status(format!("Opening {title}…").into());
        std::thread::spawn(move || {
            let tell = |why: Option<String>| on_ui(move |c| if !c.ui.get_busy() { c.ui.set_failed(why.is_some()); c.ui.set_status(why.map_or(String::new(), |w| format!("Could not open {title}: {w}")).into()) });
            let start = if kind == Kind::Image { images::start(&id) } else { ops::open(kind, &id) };
            let mut child = match start { Ok(c) => c, Err(e) => return tell(Some(e.to_string())) };
            let early = (0..50).find_map(|_| { std::thread::sleep(std::time::Duration::from_millis(100)); child.try_wait().ok().flatten() });
            tell(early.filter(|s| !s.success()).map(|_| if kind == Kind::Image { "It stopped at once. The file may be damaged or made for another kind of computer" } else { "It stopped at once" }.into()));
            let _ = child.wait();
        });
    }
}

fn window(updates: bool, show: Option<(Kind, &str)>) -> Result<(), slint::PlatformError> {
    let ui = App::new()?;
    slint::set_xdg_app_id("fable-store")?;
    frame::frame!(ui);
    ui.set_categories(strings(CATEGORIES.iter().map(|c| c.0.into())));
    if let Ok(o) = std::process::Command::new("fc-match").args(["-f", "%{family[0]}", "monospace"]).output() { ui.set_mono(String::from_utf8_lossy(&o.stdout).as_ref().into()) }
    let file = show.filter(|s| s.0 == Kind::Image).map(|s| PathBuf::from(s.1));
    let index = Arc::new(Index::load(file.as_deref()).unwrap_or_else(|_| Index::empty(file.as_deref())));
    let trending = slint::Model::iter(&ui.get_trending_icons()).collect();
    let ctx = Rc::new(Ctx { ui, s: RefCell::new(State { index, file, trending, installed: ops::installed(), picked: HashMap::new(), icons: HashMap::new(), list: vec![], query: String::new(), open: None, updates: None, problems: vec![], plan: Default::default(), ask: None, preparing: false }) });
    CTX.set(Some(ctx.clone()));
    let ui = &ctx.ui;
    macro_rules! on { ($set:ident, |$c:ident $(, $a:ident)*| $body:expr) => {{ let w = Rc::downgrade(&ctx); ui.$set(move |$($a),*| if let Some($c) = w.upgrade() { $body }) }} }
    on!(on_search, |c, t| { c.s.borrow_mut().query = t.to_string(); if c.ui.get_tab() == 2 { c.ui.set_tab(0) } c.ui.set_page(0); c.show_list(false) });
    on!(on_open_tab, |c, t| { c.s.borrow_mut().query.clear(); c.ui.invoke_clear_search(); c.ui.set_tab(t); c.ui.set_page(0); c.show_list(false) });
    on!(on_open_category, |c, i| { c.ui.set_tab(3); c.ui.set_category(i); c.show_list(false) });
    on!(on_open_app, |c, a| if let Some(i) = c.entry(a) { c.open(i) });
    on!(on_pick, |c, a, k| if a >= 0 { c.s.borrow_mut().picked.insert(a as usize, k as usize); if c.ui.get_page() == 1 { c.show_app(a as usize) } c.show_list(true) });
    on!(on_act, |c, a| c.act(a));
    on!(on_remove, |c, a| c.remove(a));
    on!(on_launch, |c, a| c.launch(a));
    on!(on_choose_image, |c| c.choose_image());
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
    if let Some((kind, id)) = show && !ctx.show_source(kind, id) { ctx.ui.set_failed(kind == Kind::Image); ctx.ui.set_status(if kind == Kind::Image { format!("{id} is not an AppImage, or it is damaged") } else { format!("{id} is not in the catalogue any more") }.into()) }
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
        Some("search") => match Index::load(None) {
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
        // Double click in Files: an AppImage among the apps starts, another one shows its page.
        Some(f) if Path::new(f).is_file() => {
            let file = Path::new(f).canonicalize().unwrap_or(f.into());
            let known = images::launcher_of(&file).map(|l| l.display().to_string());
            if known.is_some_and(|l| images::start(&l).is_ok()) { return }
            if let Err(e) = window(false, Some((Kind::Image, &file.to_string_lossy()))) { eprintln!("Could not open the window: {e}"); std::process::exit(1) }
        }
        Some(_) => { eprintln!("Usage: fable-store [FILE.AppImage | updates | show r|f|a NAME | find WORDS | search WORDS | --index]"); std::process::exit(2) }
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
    #[test] fn takes_the_colour_of_an_icon() {
        let px = |c: [u8; 4]| slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(&c.repeat(4), 2, 2));
        let red = super::tint(Some(&px([240, 20, 20, 255])));
        assert!(red.red() > 2 * red.blue(), "{red:?}");
        let yellow = super::tint(Some(&px([255, 230, 0, 255])));
        assert!(yellow.red() < 130, "white has to be readable on it: {yellow:?}");
        assert_eq!(super::tint(Some(&px([200, 200, 200, 255]))), super::tint(None), "grey has no colour to show");
    }
    #[test] fn reads_arch_icons() {
        let Some(icon) = std::fs::read_dir("/usr/share/swcatalog/icons/archlinux-arch-extra/64x64").into_iter().flatten().flatten().find(|f| f.path().extension().is_some_and(|e| e == "jxl")) else { return };
        assert_eq!(super::jxl(icon.path().to_str().unwrap()).unwrap().size(), (64, 64).into());
    }
}
