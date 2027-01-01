//! What each panel looks like and what can be clicked in it. No Wayland in here.
use crate::{
    apps::{App, Apps, Offer},
    convert::{EDGE, Over, over, part},
    draw::{Art, At, Look, Painter, Rect, Scene, Wave},
    ops::{Item, decode, icons_of},
    sys::{How, Media, Mode, Note, Now, Row, Sound, Status, Weather},
};
use std::{
    collections::HashMap,
    fmt::Write,
    path::PathBuf,
    time::{Duration, Instant},
};

pub const BAR: f32 = 28.;
pub const ISLAND: (f32, f32) = (400., 200.);
/// The island while nothing happens.
pub const NOTCH: (f32, f32) = (104., 25.);
/// Room above and beside the dock for grown icons and names.
pub const DOCK_TOP: f32 = 46.;
pub const DOCK_SIDE: f32 = 40.;
/// The gap under the dock. It belongs to the dock, so the mouse can rest at the very edge.
pub const DOCK_GAP: f32 = 5.;
pub const CENTRE: (f32, f32) = (308., 396.);
/// How much taller it is with a phone.
const PHONE: f32 = 64.;
/// Corner radius of the controls in it.
pub const PANE: f32 = 22.;
/// Notifications: width of the list, height of one, and what a row of buttons adds.
pub const NEWS: f32 = 340.;
const CARD: f32 = 66.;
const ROW: f32 = 34.;
pub const MENU_WIDTH: f32 = 214.;
pub const REACH_WIDTH: f32 = 272.;
/// shortcut: shows only the first ones, scroll when somebody misses a network that Settings lists.
const REACH: usize = 9;
const GAP: f32 = 11.;
const GOLD: &str = "#f5c84c";
const GREEN: &str = "#32d74b";
const ORANGE: &str = "#ff9f0a";
/// Minutes a click on the island can start a timer with.
const TIMES: [u32; 4] = [1, 5, 10, 30];
/// The place of one file on the desktop.
pub const DESK: (f32, f32) = (104., 90.);
pub const WIDGETS: [Kind; 3] = [Kind::Clock, Kind::Calendar, Kind::Weather];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Wallpaper,
    /// What is in the desktop folder.
    Desk,
    Clock,
    Calendar,
    Weather,
    Bar,
    Dock,
    Island,
    /// Invisible, behind open panels: a click anywhere else closes them.
    Outside,
    Start,
    Centre,
    /// The list of notifications.
    News,
    Menu,
    /// Around a held file: what it can become.
    Ring,
    /// The field for the name of a file on the desktop.
    Name,
    /// The networks or Bluetooth devices, under their control in the control centre.
    Reach,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Act {
    Nothing,
    FableMenu,
    Start,
    Centre,
    Island,
    AllApps(bool),
    Launch(String),
    /// Shows an app that is not installed in Fable Store: where it comes from and its name there.
    Get(String, String),
    /// Looks for the typed words on the web.
    Web,
    /// Dock click: start, bring forward, or minimise.
    Task(String),
    Pin(bool, String),
    /// Something on the desktop: a click selects it, a second one opens it.
    File(PathBuf),
    /// Makes a "folder" or a "text" on the desktop.
    New(&'static str),
    Rename(PathBuf),
    /// Lists what a file can become, and makes one of these.
    Formats(PathBuf),
    Convert(PathBuf, &'static str),
    Open(Vec<String>),
    CloseApp(String),
    Run(&'static str),
    Screenshot,
    Wifi,
    Bluetooth,
    /// Connects to this network or device, or leaves it.
    Join(String),
    Focus,
    Mode(Mode),
    Mute,
    Volume,
    Bright,
    Player(&'static str),
    Power(&'static str),
    NoteClicked,
    News,
    /// A notification's button, or "" to only take it away.
    Note(u32, String),
    ClearNews,
    /// Starts a timer or adds this many minutes to it; 0 stops it.
    Timer(u32),
}

/// What the list of networks (or with `blue` of devices) shows.
#[derive(Default)]
pub struct Reach {
    pub blue: bool,
    pub rows: Vec<Row>,
    pub searched: bool,
    /// The one that was clicked and has not answered.
    pub busy: Option<String>,
    /// The network that wants a password, and what is typed.
    pub field: Option<(String, String)>,
    /// What went wrong.
    pub said: String,
}

pub struct Win {
    pub key: u32,
    pub app: String,
    pub title: String,
    pub active: bool,
    pub minimised: bool,
    pub covers: bool,
    pub fullscreen: bool,
    pub last: u64,
    /// Where it is on its screen, and which that is.
    pub at: Rect,
    pub on: u32,
}

/// What the island tells for a few seconds.
#[derive(Clone)]
pub enum Flash {
    Volume,
    Bright,
    Power(u8, bool),
    Mode(Mode),
    Note(Note),
    TimeUp,
}

/// How the user wants the island, from the files that Fable Settings writes.
#[derive(Clone, PartialEq)]
pub struct Style {
    /// "" is plain, "clear" bends what is behind it, "frosted" blurs it.
    pub glass: &'static str,
    /// How black it is, 0..1.
    pub dark: f32,
    /// What moves while sound plays: "wave", "bars" or "off".
    pub wave: &'static str,
    pub charging: bool,
    pub calls: bool,
}
impl Style {
    pub fn load() -> Self {
        let get = crate::apps::setting;
        let one_of = |name: &str, all: &[&'static str]| all.iter().find(|a| **a == get(name)).copied().unwrap_or(all[0]);
        Style {
            glass: one_of("island-glass", &["", "clear", "frosted"]),
            dark: get("island-opacity").parse::<f32>().ok().filter(|n| n.is_finite()).map_or(1., |n| (n / 100.).clamp(0., 1.)),
            wave: one_of("island-wave", &["wave", "bars", "off"]),
            charging: get("island-charging") != "off",
            calls: get("island-calls") != "off",
        }
    }
}

/// What the small island shows.
#[derive(Clone, Copy, PartialEq)]
pub enum Live {
    Call,
    Media,
    Timer,
    Sound,
    Charging,
    Nothing,
}

/// "4:59", "1:02:03"
fn count(d: Duration) -> String {
    let s = d.as_secs();
    if s < 3600 { format!("{}:{:02}", s / 60, s % 60) } else { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) }
}

pub struct Ui {
    pub paint: Painter,
    pub apps: Apps,
    pub sys: Status,
    pub media: Option<Media>,
    pub weather: Weather,
    pub power: Option<(u8, bool)>,
    pub sound: Sound,
    /// When the call began.
    pub since: Instant,
    /// When the timer rings.
    pub timer: Option<Instant>,
    pub style: Style,
    /// Widgets that the user moved.
    pub places: Vec<(Kind, (f32, f32))>,
    pub wins: Vec<Win>,
    /// The files on the desktop, the selected one, and the folder that a drag is over.
    pub desk: Vec<Item>,
    /// Where they lie. A place in the right or lower half is counted from that edge and negative, so it survives another screen.
    pub spots: Vec<(String, (f32, f32))>,
    pub ring: Option<Ring>,
    /// The file that gets a new name, that name without its ending, and whether typing replaces it.
    pub naming: Option<(PathBuf, String, bool)>,
    pub picked: Option<PathBuf>,
    pub onto: Option<PathBuf>,
    /// Icons for file endings.
    pub names: HashMap<String, String>,
    /// The screen that is being drawn or used: its size and number.
    pub screen: (f32, f32),
    pub on: u32,
    /// Notifications nobody has looked at, the newest first.
    pub news: Vec<Note>,
    pub query: String,
    pub all: bool,
    /// What Fable Store has for the typed words, and whether it is still looking.
    pub offers: Vec<Offer>,
    pub looking: bool,
    pub sel: Option<usize>,
    pub scroll: usize,
    pub menu: Vec<(String, Act)>,
    pub reach: Option<Reach>,
    pub menu_at: (f32, f32),
    /// The power action waiting for its second click.
    pub sure: Option<&'static str>,
    pub quiet: bool,
    /// How big an icon in the dock may be.
    pub cell_size: f32,
    /// Colour of what is on or selected.
    pub accent: String,
    pub open: Vec<Kind>,
    pub flash: Option<(Flash, Instant)>,
    pub big: bool,
    pub size: (f32, f32),
    pub speed: (f32, f32),
    /// How far the island has come off the edge of the screen: 0 is a notch in it, 1 a pill of its own.
    pub lift: f32,
    pub near: f32,
    pub started: Instant,
    /// Wallpaper brightness, 32 by 18 samples.
    pub light: Vec<f32>,
}

/// A held file with its possible conversions around it, in places of the screen.
pub struct Ring {
    pub file: PathBuf,
    pub formats: Vec<&'static str>,
    pub from: (f32, f32),
    pub mouse: (f32, f32),
}
impl Ring {
    /// Its middle: near the edge of the screen it opens beside the mouse.
    pub fn middle(&self, (w, h): (f32, f32)) -> (f32, f32) {
        let r = EDGE + 8.;
        (self.from.0.clamp(r, w - r), self.from.1.clamp(r, h - r))
    }
    /// Nothing is chosen before the mouse has moved.
    pub fn over(&self, screen: (f32, f32)) -> Over {
        let (m, c) = (self.mouse, self.middle(screen));
        if (m.0 - self.from.0).hypot(m.1 - self.from.1) < 12. { Over::Middle } else { over((m.0 - c.0, m.1 - c.1), self.formats.len()) }
    }
}

pub struct Tile {
    pub id: String,
    pub name: String,
    pub open: bool,
}

fn contains(ptr: Option<(f32, f32)>, r: Rect) -> bool {
    ptr.is_some_and(|p| r.has(p))
}

/// The room under the grid for three rows of offers and the web.
const LISTED: f32 = 200.;

impl Ui {
    pub fn tiles(&self) -> Vec<Tile> {
        let mut v: Vec<Tile> = self.apps.dock.iter().filter_map(|id| self.apps.get(id)).map(|a| Tile { id: a.id.clone(), name: a.name.clone(), open: false }).collect();
        for w in &self.wins {
            match v.iter_mut().find(|t| t.id == w.app) {
                Some(t) => t.open = true,
                None => v.push(Tile { id: w.app.clone(), name: self.apps.get(&w.app).map_or(if w.app.is_empty() { &w.title } else { &w.app }, |a| &a.name).clone(), open: true }),
            }
        }
        v
    }

    fn cell(&self) -> f32 {
        let n = self.tiles().len() as f32 + 2.;
        ((self.screen.0 - 60. - n * GAP) / n).min(self.cell_size)
    }
    /// The glass part of the dock.
    pub fn slab(&self) -> (f32, f32) {
        let (c, n) = (self.cell(), self.tiles().len() as f32 + 2.);
        (n * c + n * GAP + 1. + 20., c + 17.)
    }
    pub fn start_size(&self) -> (f32, f32) {
        ((self.screen.0 - 60.).min(820.), (self.screen.1 - 150.).min(600.))
    }
    pub fn centre_height(&self) -> f32 {
        CENTRE.1 + if self.sys.phone.is_some() { PHONE } else { 0. }
    }
    /// Where the list goes: its top under the control, and its height.
    pub fn reach_place(&self) -> (f32, f32) {
        let Some(r) = &self.reach else { return (0., 1.) };
        let rows = r.rows.len().clamp(1, REACH) as f32 * 28.;
        let (field, said) = (if r.field.is_some() { 34. } else { 0. }, if r.said.is_empty() { 0. } else { 20. });
        (BAR + 8. + if r.blue { 150. } else { 80. }, 34. + rows + field + said + 9. + 28. + 6.)
    }
    pub fn menu_height(&self) -> f32 {
        12. + self.menu.iter().map(|m| if m.0.is_empty() { 9. } else { 28. }).sum::<f32>()
    }
    pub fn widget(&self) -> f32 {
        (self.screen.1 * 0.152).round().max(132.)
    }

    /// Where a widget is on the screen.
    pub fn widget_rect(&self, kind: Kind) -> Rect {
        let ((w, h), u) = (self.screen, self.widget());
        let g = u * 0.08;
        let (x, y) = match kind {
            Kind::Clock => (g, BAR + g),
            Kind::Calendar => (2. * g + u, BAR + g),
            _ => (g, BAR + 2. * g + u),
        };
        let ww = if kind == Kind::Calendar { u * 1.1 } else { u };
        let (x, y) = self.places.iter().find(|p| p.0 == kind).map_or((x, y), |p| p.1);
        Rect(x.min(w - ww).max(0.), y.min(h - u).max(BAR), ww, u)
    }
    /// The files on the desktop that have a place, and that place.
    pub fn desk_places(&self) -> Vec<(&Item, Rect)> {
        let at = |v: f32, room: f32, least: f32, size: f32| if v < 0. { room + v } else { v }.min(room - size).max(least);
        let (w, h) = self.screen;
        self.desk.iter().filter_map(|f| self.spots.iter().find(|s| s.0 == f.name).map(|s| (f, Rect(at(s.1.0, w, 0., DESK.0), at(s.1.1, h, BAR, DESK.1), DESK.0, DESK.1)))).collect()
    }
    /// The smallest part of the screen that has all of them.
    pub fn desk_box(&self) -> Rect {
        let all = self.desk_places();
        let edge = |of: fn(&Rect) -> f32| all.iter().map(move |p| of(&p.1));
        let (x, y) = (edge(|r| r.0).fold(f32::MAX, f32::min).floor(), edge(|r| r.1).fold(f32::MAX, f32::min).floor());
        let (right, low) = (edge(|r| r.0 + r.2).fold(0., f32::max), edge(|r| r.1 + r.3).fold(0., f32::max));
        if all.is_empty() { Rect(0., 0., 1., 1.) } else { Rect(x, y, right - x, low - y) }
    }
    /// Gives a file a place: the free one nearest to `want`, or else the next in the columns from the right. False when all is full.
    pub fn put(&mut self, name: &str, want: Option<(f32, f32)>) -> bool {
        self.spots.retain(|s| s.0 != name);
        let (w, h) = self.screen;
        let dock = self.slab();
        let mut taken: Vec<Rect> = self.desk_places().into_iter().map(|p| p.1).collect();
        taken.push(Rect((w - dock.0) / 2., h - dock.1 - DOCK_GAP, dock.0, dock.1));
        if crate::apps::setting("widgets") != "off" {
            taken.extend(WIDGETS.map(|k| self.widget_rect(k)));
        }
        let Some(at) = spot(want, &taken, (w, h), h - BAR - dock.1 - 24.) else { return false };
        let far = |v: f32, room: f32, size: f32| if v + size / 2. > room / 2. { v - room } else { v };
        self.spots.push((name.into(), (far(at.0, w, DESK.0), far(at.1, h, DESK.1))));
        true
    }
    /// The places as lines like "-110 34 My%20file.txt".
    pub fn read_spots(text: &str) -> Vec<(String, (f32, f32))> {
        let one = |l: &str| {
            let mut w = l.splitn(3, ' ');
            let (x, y) = (w.next()?.parse::<f32>().ok()?, w.next()?.parse::<f32>().ok()?);
            (x.is_finite() && y.is_finite()).then_some((decode(w.next()?).to_string_lossy().into_owned(), (x, y)))
        };
        text.lines().filter_map(one).collect()
    }
    /// The places as lines like "Clock 12 40".
    pub fn read_places(text: &str) -> Vec<(Kind, (f32, f32))> {
        text.lines()
            .filter_map(|l| {
                let mut w = l.split_whitespace();
                let (name, x, y) = (w.next()?, w.next()?.parse::<f32>().ok()?, w.next()?.parse::<f32>().ok()?);
                let kind = WIDGETS.into_iter().find(|k| format!("{k:?}") == name)?;
                (x.is_finite() && y.is_finite()).then_some((kind, (x, y)))
            })
            .collect()
    }

    fn app_art(&mut self, icon: &str, x: f32, y: f32, size: f32, alpha: f32) -> Option<Art> {
        let (path, look) = self.apps.icon(icon).or_else(|| self.apps.icon("application-x-executable"))?;
        Some(Art { path, look, x, y, size, alpha })
    }

    /// Dark text over bright wallpaper, white over dark.
    fn ink(&self, r: Rect) -> &'static str {
        let (w, h) = self.screen;
        let col = |v: f32, of: f32, n: usize| ((v / of * n as f32) as usize).min(n - 1);
        let (mut sum, mut n) = (0., 0.);
        for y in col(r.1, h, 18)..=col(r.1 + r.3, h, 18) {
            for x in col(r.0, w, 32)..=col(r.0 + r.2, w, 32) {
                sum += self.light.get(y * 32 + x).copied().unwrap_or(0.);
                n += 1.;
            }
        }
        if sum / n > 0.5 { "#17181b" } else { "#ffffff" }
    }

    pub fn scene(&mut self, kind: Kind, size: (f32, f32), ptr: Option<(f32, f32)>) -> Scene<Act> {
        let mut s = Scene::default();
        match kind {
            Kind::Wallpaper => self.wallpaper(&mut s, size),
            Kind::Desk => self.desk(&mut s),
            Kind::Clock => clock(&mut s, size),
            Kind::Calendar => self.calendar(&mut s, size),
            Kind::Weather => self.weather(&mut s, size),
            Kind::Bar => self.bar(&mut s, size, ptr),
            Kind::Dock => self.dock(&mut s, size, ptr),
            Kind::Island => self.island(&mut s, ptr),
            Kind::Outside => {}
            Kind::Start => self.start(&mut s, size, ptr),
            Kind::Centre => self.centre(&mut s, ptr),
            Kind::News => self.news(&mut s, size, ptr),
            Kind::Menu => self.popup(&mut s, ptr),
            Kind::Ring => self.ring(&mut s),
            Kind::Name => self.name(&mut s, size),
            Kind::Reach => self.reach(&mut s, size, ptr),
        }
        s
    }

    fn wallpaper(&mut self, s: &mut Scene<Act>, (w, h): (f32, f32)) {
        s.rect(Rect(0., 0., w, h), 0., "#3b3550", 1.);
        if let Some(p) = crate::theme::wallpaper() {
            let _ = write!(s.svg, r#"<image href="{}" width="{w}" height="{h}" preserveAspectRatio="xMidYMid slice"/>"#, crate::draw::escape(&p.to_string_lossy()));
        }
    }

    /// The picture of a file, as in Fable Files.
    pub fn file_art(&mut self, f: &Item, x: f32, y: f32, size: f32) -> Option<Art> {
        let names = icons_of(f, &self.names);
        let (path, look) = names.split_whitespace().find_map(|n| self.apps.icon(n).filter(|i| i.1 == Look::Plain))?;
        Some(Art { path, look, x, y, size, alpha: 1. })
    }

    fn desk(&mut self, s: &mut Scene<Act>) {
        s.halo = Some(("#000000", 0.45));
        let (from, all) = (self.desk_box(), self.desk_places().into_iter().map(|(f, r)| (f.clone(), r)).collect::<Vec<_>>());
        let more = self.desk.len() - all.len();
        for (i, (f, r)) in all.iter().enumerate() {
            let r = Rect(r.0 - from.0, r.1 - from.1, r.2, r.3);
            let mid = r.0 + DESK.0 / 2.;
            if more > 0 && i + 1 == all.len() {
                s.text(At::Middle, mid, r.1 + 50., 13., 600, "#ffffff", 1., &format!("{} more…", more + 1));
                s.hit(r, Act::Open(vec!["fable-files".into(), f.path.parent().unwrap_or(&f.path).to_string_lossy().into()]));
                continue;
            }
            if [&self.picked, &self.onto].contains(&&Some(f.path.clone())) {
                s.rect(Rect(r.0 + 5., r.1 + 1., DESK.0 - 10., DESK.1 - 4.), 12., &self.accent, 0.5);
            }
            let held = self.ring.as_ref().is_some_and(|h| h.file == f.path);
            s.art.extend(self.file_art(f, mid - 27., r.1 + 6., 54.).map(|a| Art { alpha: if held { 0.35 } else { 1. }, ..a }));
            let name = self.paint.fit(&f.name, 12., 500, DESK.0 - 14.);
            s.text(At::Middle, mid, r.1 + 77., 12., 500, "#ffffff", 1., &name);
            s.hit(r, Act::File(f.path.clone()));
        }
    }

    fn ring(&mut self, s: &mut Scene<Act>) {
        let Some(r) = &self.ring else { return };
        let (hot, middle, n) = (r.over(self.screen), r.middle(self.screen), r.formats.len());
        for (i, f) in r.formats.iter().enumerate() {
            let (path, (x, y)) = part(i, n);
            let on = hot == Over::Part(i);
            let _ = write!(s.svg, r##"<path d="{path}" fill="{}" fill-opacity="{}"/>"##, if on { &self.accent } else { "#17181d" }, if on { 0.95 } else { 0.55 });
            s.text(At::Middle, x, y + 4.7, if on { 14.5 } else { 13. }, 700, "#ffffff", 1., &f.to_uppercase());
        }
        let (x, y) = (r.mouse.0 - middle.0 + EDGE - 27., r.mouse.1 - middle.1 + EDGE - 31.);
        if let Some(f) = self.desk.iter().find(|f| f.path == r.file).cloned() {
            s.art.extend(self.file_art(&f, x, y, 54.));
        }
    }

    fn name(&mut self, s: &mut Scene<Act>, (w, h): (f32, f32)) {
        let Some((_, text, fresh)) = self.naming.clone() else { return };
        s.rect(Rect(0., 0., w, h), 12., "#17181d", 0.55);
        // The end stays in sight while typing.
        let mut shown = text.as_str();
        while self.paint.width(shown, 13., 500) > w - 26. {
            shown = &shown[shown.chars().next().map_or(0, char::len_utf8)..];
        }
        let wide = self.paint.width(shown, 13., 500);
        if fresh {
            s.rect(Rect(w / 2. - wide / 2. - 3., 7., wide + 6., h - 14.), 4., &self.accent, 0.95);
        } else {
            s.rect(Rect(w / 2. + wide / 2. + 1.5, 8., 1.5, h - 16.), 0.7, GOLD, 1.);
        }
        s.text(At::Middle, w / 2., h / 2. + 4.6, 13., 500, "#ffffff", 1., shown);
    }

    fn calendar(&mut self, s: &mut Scene<Act>, (w, h): (f32, f32)) {
        let now = Now::get();
        let ink = self.ink(self.widget_rect(Kind::Calendar));
        let m = h * 0.09;
        s.text(At::Left, m + 3., m + h * 0.085, h * 0.082, 700, if ink == "#ffffff" { "#ffb4ad" } else { "#b3190f" }, 1., &now.format(c"%B").to_uppercase());
        let (letters, start) = Now::week();
        let first = (now.weekday - (now.day - 1) - start).rem_euclid(7);
        let cw = (w - 2. * m) / 7.;
        for (i, d) in (0..7).map(|i| (i, &letters[(i + start as usize) % 7])) {
            s.text(At::Middle, m + cw * (i as f32 + 0.5), m + h * 0.2, h * 0.078, 600, ink, 0.72, d);
        }
        for day in 1..=now.month_days {
            let at = first + day - 1;
            let (x, y) = (m + cw * ((at % 7) as f32 + 0.5), m + h * (0.302 + 0.1 * (at / 7) as f32));
            let today = day == now.day;
            if today {
                let _ = write!(s.svg, r##"<circle cx="{x}" cy="{}" r="{}" fill="#ff453a"/>"##, y - h * 0.028, h * 0.056);
            }
            s.text(At::Middle, x, y, h * 0.078, 600, if today { "#ffffff" } else { ink }, if !today && matches!((at + start) % 7, 0 | 6) { 0.72 } else { 1. }, &day.to_string());
        }
    }

    fn weather(&mut self, s: &mut Scene<Act>, (w, h): (f32, f32)) {
        let (ink, m) = (self.ink(self.widget_rect(Kind::Weather)), h * 0.1);
        let place = self.weather.place.clone();
        s.text(At::Left, m, m + h * 0.08, h * 0.085, 600, ink, 1., &self.paint.fit(&place, h * 0.085, 600, w - 2. * m));
        let Some((t, code, day, hi, lo)) = self.weather.now else {
            return s.text(At::Left, m, h * 0.55, h * 0.085, 600, ink, 0.8, "Loading…");
        };
        let (say, look) = match code {
            0 => (if day { "Sunny" } else { "Clear" }, if day { "sun" } else { "moon" }),
            1 | 2 => ("Partly cloudy", "cloud"),
            3 => ("Cloudy", "cloud"),
            4..=48 => ("Fog", "fog"),
            49..=57 => ("Drizzle", "rain"),
            58..=67 | 80..=82 => ("Rain", "rain"),
            68..=86 => ("Snow", "snow"),
            _ => ("Thunderstorm", "storm"),
        };
        s.text(At::Left, m, m + h * 0.31, h * 0.25, 400, ink, 1., &format!("{}°", t.round()));
        s.glyph(look, m, h * 0.49, h * 0.16, ink, 1.);
        s.text(At::Left, m, h * 0.775, h * 0.082, 600, ink, 1., say);
        s.text(At::Left, m, h * 0.885, h * 0.082, 600, ink, 1., &format!("H:{}°  L:{}°", hi.round(), lo.round()));
    }

    fn bar(&mut self, s: &mut Scene<Act>, (w, h): (f32, f32), ptr: Option<(f32, f32)>) {
        // Nothing behind it: each side reads on the wallpaper it lies on.
        let ink = self.ink(Rect(0., 0., 160., h));
        s.halo = Some((if ink == "#ffffff" { "#000000" } else { "#ffffff" }, 0.22));
        let logo = Rect(8., 2., 28., h - 4.);
        if contains(ptr, logo) || self.open.contains(&Kind::Menu) && self.menu_at.1 < 60. {
            s.rect(logo, 6., ink, 0.16);
        }
        s.glyph("trident", 12., 4., 20., ink, 1.);
        s.hit(logo, Act::FableMenu);
        let active = self.wins.iter().find(|w| w.active && !w.minimised);
        let name = active.map_or("Desktop".into(), |w| self.apps.get(&w.app).map_or(&w.title, |a| &a.name).clone());
        s.text(At::Left, 46., 18.7, 13., 700, ink, 1., &self.paint.fit(&name, 13., 700, 220.));

        let ink = self.ink(Rect(w - 300., 0., 300., h));
        s.halo = Some((if ink == "#ffffff" { "#000000" } else { "#ffffff" }, 0.22));
        let now = Now::get();
        let mut x = w - 14.;
        let when = format!("{}  {}", now.format(c"%a %-d %b"), now.clock());
        let ww = self.paint.width(&when, 13., 600);
        let r = Rect(x - ww - 6., 2., ww + 14., h - 4.);
        if contains(ptr, r) || self.open.contains(&Kind::News) {
            s.rect(r, 6., ink, 0.16);
        }
        s.text(At::Right, x, 18.5, 13., 600, ink, 1., &when);
        if !self.news.is_empty() {
            s.rect(Rect(x + 3., 4., 6., 6.), 3., &self.accent, 1.);
        }
        s.hit(r, Act::News);
        x -= ww + 12. + 34.;
        let pill = Rect(x, 4., 34., 20.);
        if contains(ptr, pill) || self.open.contains(&Kind::Centre) {
            s.rect(pill, 6., ink, 0.16);
        }
        s.glyph("sliders", x + 10., 7., 14., ink, 1.);
        s.hit(pill, Act::Centre);
        x -= 28.;
        s.glyph("search", x, 6., 16., ink, if self.open.contains(&Kind::Start) { 1. } else { 0.9 });
        s.hit(Rect(x - 5., 0., 26., h), Act::Start);
        x -= 27.;
        s.glyph("wifi", x, 5.5, 17., ink, if self.sys.wifi { 1. } else { 0.4 });
        s.hit(Rect(x - 4., 0., 26., h), Act::Centre);
        if let Some((p, charging)) = self.power {
            let text = format!("{p}%");
            x -= 36.;
            let _ = write!(s.svg, r##"<rect x="{x}.5" y="8.500" width="23" height="11" rx="3.500" fill="none" stroke="{ink}" stroke-opacity=".6"/>"##, x = x.floor());
            s.rect(Rect(x.floor() + 24.5, 12., 1.8, 4.), 0.9, ink, 0.6);
            let fill = if charging { "#32d74b" } else if p <= 20 { "#ff453a" } else { ink };
            s.rect(Rect(x.floor() + 2., 10., 20. * p as f32 / 100., 8.), 2., fill, 1.);
            s.text(At::Right, x - 6., 18.3, 12., 600, ink, 1., &text);
        }
    }

    fn dock(&mut self, s: &mut Scene<Act>, (w, h): (f32, f32), ptr: Option<(f32, f32)>) {
        let h = h - DOCK_GAP;
        let cell = self.cell();
        let mut x = DOCK_SIDE + 10.;
        let mut label = None;
        let mut put = |ui: &mut Self, s: &mut Scene<Act>, x: f32, icon: &str, name: &str, open: bool, act: Act| {
            let near = ptr.map_or(0., |p| (1. - (p.0 - x - cell / 2.).abs() / (cell * 1.9)).max(0.));
            let size = cell * (1. + 0.3 * near * near * ui.near);
            s.art.extend(ui.app_art(icon, x + (cell - size) / 2., h - 10. - size, size, 1.));
            if open {
                s.rect(Rect(x + cell / 2. - 2., h - 7.5, 4., 4.), 2., "#ffffff", 1.);
            }
            let r = Rect(x - GAP / 2., DOCK_TOP - 14., cell + GAP, h + DOCK_GAP - DOCK_TOP + 14.);
            if contains(ptr, r) {
                label = Some((x + cell / 2., h - 10. - size, name.to_owned()));
            }
            s.hit(r, act);
        };
        put(self, s, x, "fable-apps", "Applications", false, Act::Start);
        x += cell + GAP;
        for t in self.tiles() {
            let icon = self.apps.get(&t.id).map_or(t.id.clone(), |a| a.icon.clone());
            put(self, s, x, &icon, &t.name, t.open, Act::Task(t.id));
            x += cell + GAP;
        }
        s.rect(Rect(x, h - 13. - cell * 0.8, 1., cell * 0.8), 0., "#ffffff", 0.44);
        x += 1. + GAP;
        put(self, s, x, "user-trash", "Trash", false, Act::Run("xdg-open trash:/"));
        if let Some((cx, top, name)) = label.filter(|_| self.near > 0.5) {
            let name = self.paint.fit(&name, 12., 600, 260.);
            let tw = self.paint.width(&name, 12., 600) + 20.;
            let left = (cx - tw / 2.).clamp(2., (w - tw - 2.).max(2.));
            s.rect(Rect(left, top - 30., tw, 23.), 8., "#1c1d22", 0.86);
            s.text(At::Middle, left + tw / 2., top - 14.3, 12., 600, "#ffffff", 1., &name);
        }
    }

    pub fn live(&self) -> Live {
        if self.style.calls && self.sound.call.is_some() {
            Live::Call
        } else if self.media.as_ref().is_some_and(|m| m.playing) {
            Live::Media
        } else if self.timer.is_some() {
            Live::Timer
        } else if self.sound.playing.is_some() {
            Live::Sound
        } else if self.style.charging && self.power.is_some_and(|p| p.1) {
            Live::Charging
        } else {
            Live::Nothing
        }
    }
    /// Another app covers the whole screen.
    pub fn covered(&self) -> bool {
        self.wins.iter().any(|w| w.fullscreen && w.active && w.on == self.on)
    }
    /// The size the island is heading for.
    /// Nothing to show: the island goes back into the edge of the screen.
    pub fn idle(&self) -> bool {
        self.flash.is_none() && !self.big && matches!(self.live(), Live::Nothing)
    }
    pub fn island_goal(&self) -> (f32, f32) {
        match &self.flash {
            Some((Flash::Note(n), _)) => (360., if buttons(n).next().is_some() { CARD + ROW } else { CARD }),
            Some(_) => (236., 34.),
            None if self.big && self.media.is_some() => (350., 192.),
            None if self.big => (290., 128.),
            None if self.idle() => NOTCH,
            None => (
                match self.live() {
                    Live::Call => 200.,
                    Live::Media => 256.,
                    Live::Sound => 200.,
                    Live::Timer | Live::Charging | Live::Nothing => 104.,
                },
                22.,
            ),
        }
    }
    pub fn island_rect(&self) -> Rect {
        Rect((ISLAND.0 - self.size.0) / 2., 3. * self.lift, self.size.0, self.size.1)
    }
    /// The radius of its upper and of its lower corners.
    pub fn island_corners(&self) -> (f32, f32) {
        let round = (self.size.1 / 2.).min(30.);
        (round * self.lift, 10. + (round - 10.) * self.lift)
    }

    fn island(&mut self, s: &mut Scene<Act>, ptr: Option<(f32, f32)>) {
        let mut r = self.island_rect();
        let goal = self.island_goal();
        if self.style.glass == "frosted" && self.covered() {
            // Frosted glass is above everything, but a film has the screen for itself.
            return s.panes.push(Rect(0., 0., 0., 0.));
        }
        if !self.style.glass.is_empty() {
            r = Rect(r.0.round(), r.1.round(), r.2.round(), r.3.round());
            s.panes.push(r);
        }
        let Rect(_, y, w, h) = r;
        let (top, low) = self.island_corners();
        // The frame runs into the notch in a small curve; glass has to end at its straight sides.
        let flare = if self.style.glass.is_empty() { 7. * (1. - 3. * self.lift).max(0.) } else { 0. };
        let _ = write!(s.svg, r##"<path d="{}" fill-opacity="{}"/>"##, notch(r, top, low, flare), self.style.dark);
        if self.style.dark < 0.6 {
            s.halo = Some(("#000000", 0.45));
        }
        // Words appear once the shape has nearly arrived.
        let far = ((goal.0 - w).abs() / 60.).max((goal.1 - h).abs() / 24.);
        let a = (1. - far).clamp(0., 1.);
        let x = (ISLAND.0 - goal.0) / 2.;
        s.hit(r, Act::Island);
        if a <= 0. {
            return;
        }
        match self.flash.clone() {
            Some((Flash::Note(n), _)) => {
                if let Some(mut art) = self.apps.icon(&n.icon).map(|(path, look)| Art { path, look, x: x + 14., y: y + 13., size: 40., alpha: a }) {
                    if n.icon.starts_with('/') {
                        art.look = Look::Cover;
                    }
                    s.art.push(art);
                } else {
                    s.glyph("bell", x + 21., y + 20., 26., GOLD, a);
                }
                let title = if n.title.is_empty() { &n.app } else { &n.title };
                s.text(At::Left, x + 66., y + 29., 13.5, 700, "#ffffff", a, &self.paint.fit(title, 13.5, 700, 272.));
                let body = if n.body.is_empty() { &n.app } else { &n.body };
                s.text(At::Left, x + 66., y + 47., 12.5, 400, "#d0d0d6", a, &self.paint.fit(body, 12.5, 400, 272.));
                s.hits = vec![(r, Act::NoteClicked)];
                self.note_buttons(s, &n, Rect(x + 60., y + CARD - 6., 286., 26.), "#ffffff", a, ptr);
            }
            Some((Flash::Power(p, charging), _)) => {
                let (color, say) = if charging { (GREEN, "Charging") } else if p <= 20 { ("#ff453a", "Low battery") } else { ("#ffffff", "On battery") };
                s.glyph("bolt", x + 14., y + 8.5, 17., color, a);
                s.text(At::Left, x + 40., y + 21.7, 13., 600, "#ffffff", a, say);
                s.text(At::Right, x + goal.0 - 16., y + 21.7, 13., 700, color, a, &format!("{p}%"));
            }
            Some((Flash::Mode(m), _)) => {
                let (icon, color) = [("leaf", "#32d74b"), ("scales", "#4aa3ff"), ("bolt", GOLD)][m as usize];
                s.glyph(icon, x + 15., y + 8.5, 17., color, a);
                s.text(At::Left, x + 42., y + 21.7, 13., 600, "#ffffff", a, m.name());
                s.text(At::Right, x + goal.0 - 16., y + 21.7, 12., 600, color, a, "On");
            }
            Some((Flash::TimeUp, _)) => {
                s.glyph("timer", x + 14., y + 8.5, 17., ORANGE, a);
                s.text(At::Left, x + 40., y + 21.7, 13., 600, "#ffffff", a, "Time is up");
            }
            Some((f, _)) => {
                let sound = matches!(f, Flash::Volume);
                let (icon, v) = if !sound { ("sun", self.sys.bright.unwrap_or(0.)) } else if self.sys.muted { ("mute", 0.) } else { ("speaker", self.sys.volume) };
                s.glyph(icon, x + 14., y + 8., 18., "#ffffff", a);
                s.rect(Rect(x + 44., y + 14.5, 146., 5.), 2.5, "#ffffff", 0.25 * a);
                s.rect(Rect(x + 44., y + 14.5, 146. * v.clamp(0., 1.), 5.), 2.5, "#ffffff", a);
                s.text(At::Right, x + goal.0 - 13., y + 21., 11., 600, "#ffffff", a, &format!("{}", (v * 100.).round()));
            }
            None if self.big => {
                match self.media.clone() {
                    Some(m) => self.island_player(s, &m, x, y, goal, a, ptr),
                    None => {
                        let now = Now::get();
                        s.text(At::Left, x + 24., y + 45., 32., 700, "#ffffff", a, &now.clock());
                        let (say, color) = match self.sound.call.clone().filter(|_| self.style.calls) {
                            Some((app, name, talk)) => (format!("{} {}", if talk { "Call in" } else { "Microphone on in" }, self.app_name(&app, &name)), GREEN),
                            None => (now.format(c"%A, %-d %B"), "#d0d0d6"),
                        };
                        s.text(At::Left, x + 25., y + 68., 13., 500, color, a, &self.paint.fit(&say, 13., 500, 180.));
                        if let Some((p, charging)) = self.power {
                            s.text(At::Right, x + goal.0 - 24., y + 45., 20., 700, if charging { GREEN } else { "#ffffff" }, a, &format!("{p}%"));
                            s.text(At::Right, x + goal.0 - 24., y + 68., 12., 500, "#d0d0d6", a, if charging { "Charging" } else { "Battery" });
                        }
                    }
                }
                self.island_timer(s, x, y + goal.1 - 44., goal.0, a, ptr);
            }
            None => self.island_small(s, x, y, goal.0, a),
        }
    }

    fn app_name(&self, program: &str, name: &str) -> String {
        self.apps.of_window(program).map_or(name, |a| &a.name).to_owned()
    }

    fn wave(&self, s: &mut Scene<Act>, at: Rect, alpha: f32) {
        if self.style.wave != "off" {
            s.waves.push(Wave { at, alpha, bars: self.style.wave == "bars" });
        }
    }

    fn island_small(&mut self, s: &mut Scene<Act>, x: f32, y: f32, w: f32, a: f32) {
        let left = |s: &mut Scene<Act>, icon: &str, color: &str| s.glyph(icon, x + 8., y + 4., 14., color, a);
        let right = |s: &mut Scene<Act>, color: &str, say: &str| s.text(At::Right, x + w - 11., y + 15.4, 11.5, 700, color, a, say);
        let timer = self.timer.map(|t| count(t.saturating_duration_since(Instant::now()) + Duration::from_millis(999)));
        match self.live() {
            Live::Call => {
                let Some((app, name, talk)) = self.sound.call.clone() else { return };
                left(s, if talk { "phone" } else { "mic" }, GREEN);
                let name = self.app_name(&app, &name);
                s.text(At::Left, x + 28., y + 15.2, 11.5, 600, "#ffffff", a, &self.paint.fit(&name, 11.5, 600, w - 84.));
                right(s, GREEN, &count(self.since.elapsed()));
            }
            Live::Media => {
                let Some(m) = self.media.clone() else { return };
                match m.cover {
                    Some(path) => s.art.push(Art { path, look: Look::Cover, x: x + 5., y: y + 3., size: 16., alpha: a }),
                    None => s.glyph("play", x + 9., y + 5., 12., GOLD, a),
                }
                let room = if timer.is_some() || self.style.wave != "off" { 98. } else { 42. };
                s.text(At::Left, x + 28., y + 15.2, 11.5, 600, "#ffffff", a, &self.paint.fit(&m.title, 11.5, 600, w - room));
                match timer {
                    Some(t) => right(s, ORANGE, &t),
                    None => self.wave(s, Rect(x + w - 62., y + 3., 50., 16.), a),
                }
            }
            Live::Timer => {
                left(s, "timer", ORANGE);
                right(s, ORANGE, &timer.unwrap_or_default());
            }
            Live::Sound => {
                let Some((app, name)) = self.sound.playing.clone() else { return };
                left(s, "speaker", GOLD);
                let name = self.app_name(&app, &name);
                s.text(At::Left, x + 28., y + 15.2, 11.5, 600, "#ffffff", a, &self.paint.fit(&name, 11.5, 600, w - 98.));
                self.wave(s, Rect(x + w - 62., y + 3., 50., 16.), a);
            }
            Live::Charging => {
                left(s, "bolt", GREEN);
                right(s, GREEN, &format!("{}%", self.power.map_or(0, |p| p.0)));
            }
            Live::Nothing => {}
        }
    }

    /// The row at the bottom of the open island.
    fn island_timer(&mut self, s: &mut Scene<Act>, x: f32, y: f32, w: f32, a: f32, ptr: Option<(f32, f32)>) {
        let left = self.timer.map(|t| count(t.saturating_duration_since(Instant::now()) + Duration::from_millis(999)));
        s.glyph("timer", x + 22., y + 5., 18., ORANGE, a);
        let mut end = x + w - 20.;
        let buttons: Vec<(String, u32)> = match &left {
            Some(t) => {
                s.text(At::Left, x + 48., y + 20.5, 17., 700, ORANGE, a, t);
                vec![("Stop".into(), 0), ("+1 min".into(), 1)]
            }
            None => {
                s.text(At::Left, x + 47., y + 19., 13., 600, "#ffffff", a, "Timer");
                TIMES.iter().rev().map(|m| (format!("{m} m"), *m)).collect()
            }
        };
        for (say, m) in buttons {
            let bw = self.paint.width(&say, 12., 600) + 16.;
            let r = Rect(end - bw, y + 1., bw, 26.);
            s.rect(r, 13., "#ffffff", if contains(ptr, r) { 0.34 } else { 0.18 } * a);
            s.text(At::Middle, end - bw / 2., y + 18.3, 12., 600, "#ffffff", a, &say);
            s.hits.insert(0, (r, Act::Timer(m)));
            end -= bw + 6.;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn island_player(&mut self, s: &mut Scene<Act>, m: &Media, x: f32, y: f32, goal: (f32, f32), a: f32, ptr: Option<(f32, f32)>) {
        match &m.cover {
            Some(path) => s.art.push(Art { path: path.clone(), look: Look::Cover, x: x + 18., y: y + 18., size: 56., alpha: a }),
            None => {
                s.rect(Rect(x + 18., y + 18., 56., 56.), 12., "#2c2c30", a);
                s.glyph("play", x + 35., y + 34., 24., GOLD, a);
            }
        }
        s.text(At::Left, x + 88., y + 42., 14.5, 700, "#ffffff", a, &self.paint.fit(&m.title, 14.5, 700, 208.));
        s.text(At::Left, x + 88., y + 61., 12.5, 400, "#b8b8be", a, &self.paint.fit(&m.artist, 12.5, 400, 208.));
        if m.playing {
            self.wave(s, Rect(x + 20., y + 76., goal.0 - 40., 22.), a);
        }
        for (i, (icon, act)) in [("previous", "Previous"), (if m.playing { "pause" } else { "play" }, if m.playing { "Pause" } else { "Play" }), ("next", "Next")].into_iter().enumerate() {
            let c = x + goal.0 / 2. + (i as f32 - 1.) * 66.;
            let r = Rect(c - 24., y + 100., 48., 42.);
            if contains(ptr, r) {
                s.rect(Rect(c - 21., y + 100., 42., 42.), 21., "#ffffff", 0.16 * a);
            }
            s.glyph(icon, c - 13., y + 108., 26., "#ffffff", a);
            s.hits.insert(0, (r, Act::Player(act)));
        }
    }

    pub fn columns(&self) -> usize {
        ((self.start_size().0 - 48.) / 110.) as usize
    }
    pub fn rows(&self) -> usize {
        let more = if self.query.is_empty() { 0. } else { LISTED };
        (((self.start_size().1 - 102. - 60. - more) / 108.) as usize).max(1)
    }
    /// How many things the keyboard can reach: apps, and while searching also the offers of the store and the web.
    pub fn picks(&self) -> usize {
        self.shown().len() + if self.query.is_empty() { 0 } else { self.offers.len() + 1 }
    }
    /// What the keyboard's choice does.
    pub fn picked(&self, i: usize) -> Option<(String, Act)> {
        let apps = self.shown();
        if let Some(a) = apps.get(i) {
            return Some((a.name.clone(), Act::Launch(a.id.clone())));
        }
        if i >= self.picks() {
            return None;
        }
        Some(match self.offers.get(i - apps.len()) {
            Some(o) => (format!("{}, not installed. Opens Fable Store", o.name), Act::Get(o.from.clone(), o.id.clone())),
            None => (format!("Search the web for {}", self.query.trim()), Act::Web),
        })
    }
    /// One step up or down: by rows in the grid, by rows of two in the offers below it.
    pub fn step(&self, from: usize, down: bool) -> usize {
        let (cols, apps, all) = (self.columns(), self.shown().len(), self.picks());
        match (from < apps, down) {
            (true, true) if from + cols < apps => from + cols,
            (true, true) if from / cols < apps.saturating_sub(1) / cols => apps - 1,
            (true, true) => if all > apps { apps } else { from },
            (true, false) => if from >= cols { from - cols } else { from },
            (false, true) => (from + 2).min(all - 1),
            (false, false) => if from >= apps + 2 { from - 2 } else if apps > 0 { apps - 1 } else { from },
        }
    }
    /// The apps in the grid the keyboard is moving through.
    pub fn shown(&self) -> Vec<&App> {
        if self.all || !self.query.is_empty() { self.apps.search(&self.query) } else { self.apps.start.iter().filter_map(|id| self.apps.get(id)).take(self.columns() * 2).collect() }
    }

    fn start(&mut self, s: &mut Scene<Act>, (w, h): (f32, f32), ptr: Option<(f32, f32)>) {
        s.rect(Rect(0., 0., w, h), 34., "#17181d", 0.3);
        let field = Rect(w / 2. - 160., 22., 320., 36.);
        s.rect(field, 18., "#ffffff", 0.2);
        s.glyph("search", field.0 + 12., 32., 16., "#ffffff", 0.9);
        if self.query.is_empty() {
            s.text(At::Left, field.0 + 38., 45.3, 15., 400, "#ffffff", 0.75, "Search apps");
        } else {
            let q = self.query.clone();
            let q = self.paint.fit(&q, 15., 400, 262.);
            s.text(At::Left, field.0 + 38., 45.3, 15., 400, "#ffffff", 1., &q);
            let end = self.paint.width(&q, 15., 400);
            s.rect(Rect(field.0 + 39.5 + end, 31., 1.5, 18.), 0.7, GOLD, 1.);
        }
        let cols = self.columns();
        let gw = cols as f32 * 110.;
        let left = (w - gw) / 2.;
        let home = !self.all && self.query.is_empty();
        s.text(At::Left, left + 12., 88., 14., 700, "#ffffff", 1., if !self.query.is_empty() { "Results" } else if self.all { "All apps" } else { "Pinned" });
        if self.query.is_empty() {
            let r = Rect(left + gw - 12. - 84., 70., 84., 26.);
            s.rect(r, 13., "#ffffff", if contains(ptr, r) { 0.28 } else { 0.17 });
            s.text(At::Middle, r.0 + 42., 87.3, 12., 600, "#ffffff", 1., if self.all { "‹  Back" } else { "All apps  ›" });
            s.hit(r, Act::AllApps(!self.all));
        }
        let apps: Vec<App> = self.shown().into_iter().cloned().collect();
        let rows = if home { 2 } else { self.rows() };
        self.scroll = self.scroll.min(apps.len().div_ceil(cols).saturating_sub(rows));
        if apps.is_empty() && home {
            s.text(At::Middle, w / 2., 200., 14., 500, "#ffffff", 0.9, "Right-click an app in All apps to pin it here");
        } else if apps.is_empty() {
            s.text(At::Left, left + 14., 116., 12., 400, "#ffffff", 0.85, "None of your apps");
        }
        for (i, app) in apps.iter().enumerate().skip(self.scroll * cols).take(rows * cols) {
            let at = i - self.scroll * cols;
            let (x, y) = (left + (at % cols) as f32 * 110., 102. + (at / cols) as f32 * 108.);
            let r = Rect(x + 4., y + 4., 102., 100.);
            let glow = if self.sel == Some(i) { 0.26 } else if contains(ptr, r) { 0.16 } else { 0. };
            if glow > 0. {
                s.rect(r, 18., "#ffffff", glow);
            }
            s.art.extend(self.app_art(&app.icon, x + 26., y + 12., 58., 1.));
            s.text(At::Middle, x + 55., y + 91., 12., 500, "#ffffff", 1., &self.paint.fit(&app.name, 12., 500, 92.));
            s.hit(r, Act::Launch(app.id.clone()));
        }
        let foot = h - 56.;
        if !self.query.is_empty() {
            let top = if apps.is_empty() { 132. } else { 102. + apps.len().div_ceil(cols).min(rows) as f32 * 108. };
            s.text(At::Left, left + 12., top + 18., 14., 700, "#ffffff", 1., "Get from Fable Store");
            if self.offers.is_empty() {
                s.text(At::Left, left + 14., top + 46., 12., 400, "#ffffff", 0.85, if self.looking { "Looking…" } else { "Nothing else found" });
            }
            let cw = gw / 2.;
            for (i, o) in self.offers.clone().iter().enumerate() {
                let r = Rect(left + (i % 2) as f32 * cw + 3., top + 28. + (i / 2) as f32 * 44., cw - 6., 40.);
                if r.1 + 84. > foot {
                    break;
                }
                let glow = if self.sel == Some(apps.len() + i) { 0.26 } else if contains(ptr, r) { 0.18 } else { 0. };
                if glow > 0. {
                    s.rect(r, 12., "#ffffff", glow);
                }
                let icon = if self.apps.icon(&o.icon).is_some() { &o.icon } else { "fable-store" };
                s.art.extend(self.app_art(icon, r.0 + 9., r.1 + 5., 30., 1.));
                s.text(At::Left, r.0 + 48., r.1 + 17.3, 12., 600, "#ffffff", 1., &self.paint.fit(&o.name, 12., 600, cw - 124.));
                s.text(At::Left, r.0 + 48., r.1 + 32.3, 11., 400, "#ffffff", 0.85, &self.paint.fit(&o.about, 11., 400, cw - 124.));
                s.rect(Rect(r.0 + r.2 - 58., r.1 + 8., 48., 24.), 12., "#ffffff", 0.24);
                s.text(At::Middle, r.0 + r.2 - 34., r.1 + 24.3, 12., 600, "#ffffff", 1., "Get");
                s.hit(r, Act::Get(o.from.clone(), o.id.clone()));
            }
            let r = Rect(left + 3., top + 30. + self.offers.len().div_ceil(2).max(1) as f32 * 44., gw - 6., 36.);
            let r = Rect(r.0, r.1.min(foot - 40.), r.2, r.3);
            let glow = if self.sel == Some(apps.len() + self.offers.len()) { 0.26 } else if contains(ptr, r) { 0.18 } else { 0. };
            if glow > 0. {
                s.rect(r, 12., "#ffffff", glow);
            }
            s.glyph("search", r.0 + 15., r.1 + 9., 18., "#ffffff", 1.);
            let q = format!("Search the web for “{}”", self.query.trim());
            s.text(At::Left, r.0 + 48., r.1 + 22.3, 12., 600, "#ffffff", 1., &self.paint.fit(&q, 12., 600, gw - 80.));
            s.hit(r, Act::Web);
        }
        if home {
            s.text(At::Left, left + 12., 342., 14., 700, "#ffffff", 1., "Recent");
            let recent: Vec<App> = self.apps.recent.iter().filter_map(|id| self.apps.get(id)).cloned().collect();
            if recent.is_empty() {
                s.text(At::Left, left + 14., 372., 12., 400, "#ffffff", 0.85, "Apps you open show up here");
            }
            let cw = gw / 3.;
            for (i, app) in recent.iter().enumerate() {
                let (x, y) = (left + (i % 3) as f32 * cw, 354. + (i / 3) as f32 * 46.);
                if y + 46. > foot {
                    break;
                }
                let r = Rect(x + 3., y + 3., cw - 6., 40.);
                if contains(ptr, r) {
                    s.rect(r, 12., "#ffffff", 0.18);
                }
                s.art.extend(self.app_art(&app.icon, x + 14., y + 9., 28., 1.));
                s.text(At::Left, x + 52., y + 27.3, 12., 400, "#ffffff", 1., &self.paint.fit(&app.name, 12., 400, cw - 66.));
                s.hit(r, Act::Launch(app.id.clone()));
            }
        }
        s.rect(Rect(left + 12., foot, gw - 24., 1.), 0., "#ffffff", 0.19);
        s.rect(Rect(left + 12., foot + 12., 32., 32.), 16., "#ffffff", 0.22);
        s.glyph("person", left + 18., foot + 18., 20., "#ffffff", 1.);
        let user = std::env::var("USER").unwrap_or_default();
        s.text(At::Left, left + 54., foot + 32.5, 13., 600, "#ffffff", 1., &user);
        for (i, (icon, name, act)) in
            [("lock", "Lock", Act::Run(LOCK)), ("moon", "Sleep", Act::Run(SLEEP)), ("restart", "Restart", Act::Power("reboot")), ("power", "Shut down", Act::Power("poweroff"))].into_iter().enumerate()
        {
            let r = Rect(left + gw - 12. - 152. + i as f32 * 38., foot + 11., 34., 34.);
            let hover = contains(ptr, r);
            let sure = matches!(act, Act::Power(p) if self.sure == Some(p));
            if hover || sure {
                s.rect(r, 17., if sure { "#ff453a" } else { "#ffffff" }, if sure { 0.9 } else { 0.28 });
                s.text(At::Right, left + gw - 176., foot + 32.5, 12., 600, "#ffffff", 1., &if sure { format!("Click again to {}", name.to_lowercase()) } else { name.into() });
            }
            s.glyph(icon, r.0 + 8., r.1 + 8., 18., "#ffffff", 1.);
            s.hit(r, act);
        }
    }

    /// Starts a piece of clear glass in a panel of this width at the right edge, and returns the colour for what is on it.
    fn pane(&self, s: &mut Scene<Act>, r: Rect, width: f32, act: Act, ptr: Option<(f32, f32)>) -> &'static str {
        let at = Rect(self.screen.0 - width - 10. + r.0, BAR + 8. + r.1, r.2, r.3);
        // The brightness of a window is not known, only that of the wallpaper: white with a dark edge reads on both.
        let over_window = self.wins.iter().any(|w| !w.minimised && w.on == self.on && w.at.meets(at));
        let ink = if over_window { "#ffffff" } else { self.ink(at) };
        s.halo = None;
        if act != Act::Nothing && contains(ptr, r) {
            s.rect(r, PANE.min(r.3 / 2.), "#ffffff", 0.16);
        }
        s.panes.push(r);
        s.hit(r, act);
        s.halo = Some((if ink == "#ffffff" { "#000000" } else { "#ffffff" }, if over_window { 0.6 } else { 0.28 }));
        ink
    }

    pub fn news_height(&self) -> f32 {
        let all: f32 = self.news.iter().map(|n| card(n) + 8.).sum();
        (44. + all.max(CARD)).min(self.screen.1 - BAR - 90.)
    }
    fn news(&mut self, s: &mut Scene<Act>, (w, h): (f32, f32), ptr: Option<(f32, f32)>) {
        let all = std::mem::take(&mut self.news);
        // Never further than the last ones that fill the list.
        let (mut room, mut last) = (h - 44., all.len());
        while last > 0 && room >= card(&all[last - 1]) {
            last -= 1;
            room -= card(&all[last]) + 8.;
        }
        self.scroll = self.scroll.min(last);
        let ink = self.pane(s, Rect(0., 0., if all.is_empty() { w } else { w - 88. }, 36.), NEWS, Act::Nothing, ptr);
        s.text(At::Left, 16., 23., 13., 700, ink, 1., if all.is_empty() { "No notifications" } else { "Notifications" });
        if !all.is_empty() {
            let r = Rect(w - 80., 0., 80., 36.);
            let ink = self.pane(s, r, NEWS, Act::ClearNews, ptr);
            s.text(At::Middle, r.0 + 40., 23., 12., 600, ink, 1., "Clear all");
        }
        let mut y = 44.;
        for n in all.iter().skip(self.scroll) {
            let r = Rect(0., y, w, card(n));
            if y + r.3 > h {
                break;
            }
            let click = if n.actions.iter().any(|a| a.0 == "default") { "default" } else { "open" };
            let ink = self.pane(s, r, NEWS, Act::Note(n.id, click.into()), ptr);
            // The glass bends what is around it into the card, so its text needs a calmer ground.
            s.rect(r, PANE, if ink == "#ffffff" { "#000000" } else { "#ffffff" }, 0.34);
            let halo = s.halo.take();
            match self.apps.icon(&n.icon).filter(|(p, _)| p.exists()) {
                Some((path, look)) => s.art.push(Art { path, look: if n.icon.starts_with('/') { Look::Cover } else { look }, x: 13., y: y + 14., size: 38., alpha: 1. }),
                None => s.glyph("bell", 20., y + 20., 24., ink, 1.),
            }
            s.halo = halo;
            let title = if n.title.is_empty() { &n.app } else { &n.title };
            s.text(At::Left, 63., y + 28., 13., 700, ink, 1., &self.paint.fit(title, 13., 700, w - 160.));
            let body = if n.body.is_empty() { &n.app } else { &n.body };
            s.text(At::Left, 63., y + 46., 12., 500, ink, 1., &self.paint.fit(body, 12., 500, w - 80.));
            // The cross takes the place of the time under the mouse.
            let end = Rect(w - 40., y + 8., 32., 28.);
            if contains(ptr, r) {
                s.text(At::Middle, end.0 + 18., y + 29., 17., 600, ink, 1., "×");
                s.hits.insert(0, (end, Act::Note(n.id, String::new())));
            } else {
                s.text(At::Right, w - 15., y + 27., 11., 500, ink, 0.9, &n.time);
            }
            self.note_buttons(s, n, Rect(57., y + CARD - 6., w - 70., 26.), ink, 1., ptr);
            y += r.3 + 8.;
        }
        self.news = all;
    }
    /// Up to three buttons beside each other.
    fn note_buttons(&mut self, s: &mut Scene<Act>, n: &Note, at: Rect, ink: &str, a: f32, ptr: Option<(f32, f32)>) {
        let many = buttons(n).count().max(1) as f32;
        let w = (at.2 - 6. * (many - 1.)) / many;
        for (i, (key, name)) in buttons(n).enumerate() {
            let r = Rect(at.0 + i as f32 * (w + 6.), at.1, w, at.3);
            s.rect(r, 13., ink, if contains(ptr, r) { 0.34 } else { 0.18 } * a);
            s.text(At::Middle, r.0 + w / 2., r.1 + 17.3, 12., 600, ink, a, &self.paint.fit(name, 12., 600, w - 14.));
            s.hits.insert(0, (r, Act::Note(n.id, key.clone())));
        }
    }

    /// No panel behind it: every control is its own piece of clear glass.
    fn centre(&mut self, s: &mut Scene<Act>, ptr: Option<(f32, f32)>) {
        let sys = self.sys.clone();
        let tile = |ui: &Self, s: &mut Scene<Act>, r: Rect, act: Act| ui.pane(s, r, CENTRE.0, act, ptr);
        // A filled bubble when on; its symbol needs no edge.
        let bubble = |s: &mut Scene<Act>, x: f32, y: f32, size: f32, on: Option<&str>, icon: &str, ink: &str| {
            let halo = s.halo;
            s.rect(Rect(x, y, size, size), size / 2., if on.is_some() { "#ffffff" } else { ink }, if on.is_some() { 1. } else { 0.16 });
            if on.is_some() {
                s.halo = None;
            }
            s.glyph(icon, x + size * 0.22, y + size * 0.22, size * 0.56, on.unwrap_or(ink), 1.);
            s.halo = halo;
        };
        let words = |ui: &mut Self, s: &mut Scene<Act>, r: Rect, on: bool, icon: &str, title: &str, detail: &str, act: Act| {
            let ink = tile(ui, s, r, act);
            let my = r.1 + r.3 / 2.;
            bubble(s, r.0 + 11., my - 17., 34., on.then_some(ui.accent.as_str()), icon, ink);
            let room = r.2 - 63.;
            s.text(At::Left, r.0 + 53., my - 2.5, 12., 700, ink, 1., &ui.paint.fit(title, 12., 700, room));
            s.text(At::Left, r.0 + 53., my + 12., 11., 500, ink, 1., &ui.paint.fit(detail, 11., 500, room));
        };
        let net = if !sys.wifi { "Off" } else if sys.joining { "Connecting…" } else if sys.ssid.is_empty() { "Not connected" } else { &sys.ssid };
        words(self, s, Rect(14., 14., 136., 62.), sys.wifi, "wifi", "Wi-Fi", net, Act::Wifi);
        let blue = if !sys.bluetooth { "Off" } else if sys.device.is_empty() { "On" } else { &sys.device };
        words(self, s, Rect(14., 84., 136., 62.), sys.bluetooth, "bluetooth", "Bluetooth", blue, Act::Bluetooth);

        let r = Rect(158., 14., 136., 132.);
        let ink = tile(self, s, r, Act::Nothing);
        let m = self.media.clone();
        match m.as_ref().and_then(|m| m.cover.clone()) {
            Some(path) => s.art.push(Art { path, look: Look::Cover, x: r.0 + 14., y: r.1 + 13., size: 36., alpha: 1. }),
            None => s.glyph("note", r.0 + 14., r.1 + 16., 26., ink, 0.8),
        }
        let title = m.as_ref().map_or("Not playing", |m| &m.title);
        s.text(At::Left, r.0 + 14., r.1 + 66., 12., 700, ink, 1., &self.paint.fit(title, 12., 700, 108.));
        if let Some(m) = &m {
            s.text(At::Left, r.0 + 14., r.1 + 81., 11., 500, ink, 1., &self.paint.fit(&m.artist, 11., 500, 108.));
        }
        let playing = m.as_ref().is_some_and(|m| m.playing);
        for (i, (icon, act)) in [("previous", "Previous"), (if playing { "pause" } else { "play" }, if playing { "Pause" } else { "Play" }), ("next", "Next")].into_iter().enumerate() {
            let c = r.0 + 68. + (i as f32 - 1.) * 38.;
            s.glyph(icon, c - 11., r.1 + 97., 22., ink, if m.is_some() { 1. } else { 0.45 });
            s.hits.insert(0, (Rect(c - 18., r.1 + 90., 36., 36.), if m.is_some() { Act::Player(act) } else { Act::Nothing }));
        }

        words(self, s, Rect(14., 154., 136., 56.), self.quiet, "moon", "Focus", if self.quiet { "On" } else { "Off" }, Act::Focus);
        for (x, icon, act) in [(158., "camera", Act::Screenshot), (230., "lock", Act::Run(LOCK))] {
            let ink = tile(self, s, Rect(x, 154., 64., 56.), act);
            s.glyph(icon, x + 21., 171., 22., ink, 1.);
        }
        for (i, (mode, icon)) in Mode::ALL.into_iter().zip(["leaf", "scales", "bolt"]).enumerate() {
            let x = 14. + i as f32 * 96.;
            let ink = tile(self, s, Rect(x, 218., 88., 60.), Act::Mode(mode));
            let color = ["#1f9d3a", "#0a6be0", "#c98a00"][i];
            bubble(s, x + 30., 225., 28., (sys.mode == mode).then_some(color), icon, ink);
            s.text(At::Middle, x + 44., 270., 11., 700, ink, 1., mode.name());
        }
        for (name, icon, v, act) in [("Display", "sun", sys.bright.unwrap_or(0.), Act::Bright), ("Sound", if sys.muted { "mute" } else { "speaker" }, if sys.muted { 0. } else { sys.volume }, Act::Volume)] {
            let t = slider(&act);
            let r = Rect(14., t.1, 280., t.3);
            let ink = tile(self, s, r, Act::Nothing);
            s.text(At::Left, r.0 + 16., t.1 + 15., 11., 700, ink, 1., name);
            s.glyph(icon, r.0 + 13., t.1 + 20., 17., ink, 1.);
            s.rect(Rect(t.0, t.1 + 27., t.2, 4.), 2., ink, 0.35);
            s.rect(Rect(t.0, t.1 + 27., t.2 * v.clamp(0., 1.), 4.), 2., ink, 1.);
            let _ = write!(s.svg, r##"<circle cx="{}" cy="{}" r="7" fill="#fff" stroke="#000" stroke-opacity=".18"/>"##, t.0 + t.2 * v.clamp(0., 1.), t.1 + 29.);
            if act == Act::Volume {
                s.hits.insert(0, (Rect(r.0 + 6., t.1 + 14., 30., 28.), Act::Mute));
            }
            s.hits.insert(0, (Rect(t.0 - 8., t.1 + 14., t.2 + 16., 28.), act));
        }
        if let Some((name, charge)) = &sys.phone {
            words(self, s, Rect(14., CENTRE.1 - 6., 280., 56.), true, "phone", name, charge, Act::Run("exec fab-connekt"));
        }
    }

    fn reach(&mut self, s: &mut Scene<Act>, (w, h): (f32, f32), ptr: Option<(f32, f32)>) {
        let Some(l) = self.reach.take() else { return };
        s.rect(Rect(0., 0., w, h), 14., "#17181d", 0.5);
        let on = if l.blue { self.sys.bluetooth } else { self.sys.wifi };
        s.text(At::Left, 18., 23., 13., 700, "#ffffff", 1., if l.blue { "Bluetooth" } else { "Wi-Fi" });
        if on && !l.searched {
            s.text(At::Right, w - 18., 22.5, 11., 500, "#ffffff", 0.7, "Searching…");
        }
        let mut y = 34.;
        let hover = |s: &mut Scene<Act>, r: Rect, accent: &str| {
            if contains(ptr, r) {
                s.rect(r, 9., accent, 0.9);
            }
        };
        if !on {
            let r = Rect(6., y, w - 12., 28.);
            hover(s, r, &self.accent);
            s.text(At::Left, 18., y + 18.7, 13., 500, "#ffffff", 1., "Turn On");
            s.hit(r, if l.blue { Act::Bluetooth } else { Act::Wifi });
            y += 28.;
        } else if l.rows.is_empty() {
            s.text(At::Left, 18., y + 18.7, 13., 500, "#ffffff", 0.7, if l.searched { "Nothing found" } else { "Looking around…" });
            y += 28.;
        }
        for row in l.rows.iter().take(if on { REACH } else { 0 }) {
            let r = Rect(6., y, w - 12., 28.);
            hover(s, r, &self.accent);
            s.glyph(if l.blue { "bluetooth" } else { "wifi" }, 15., y + 6.5, 15., "#ffffff", if row.note.starts_with("Connected") { 1. } else { 0.6 });
            let busy = l.busy.as_ref() == Some(&row.id);
            let note = if busy { "One moment…" } else { &row.note };
            let wide = if row.how == How::Password && !busy { 14. } else { self.paint.width(note, 11., 500) };
            if row.how == How::Password && !busy {
                s.glyph("lock", w - 32., y + 7.5, 13., "#ffffff", 0.7);
            } else {
                s.text(At::Right, w - 18., y + 18.2, 11., 500, "#ffffff", 0.8, note);
            }
            s.text(At::Left, 38., y + 18.7, 13., if row.note.starts_with("Connected") { 700 } else { 500 }, "#ffffff", 1., &self.paint.fit(&row.name, 13., 500, w - 38. - 26. - wide));
            s.hit(r, Act::Join(row.id.clone()));
            y += 28.;
            if let Some((_, typed)) = l.field.as_ref().filter(|f| f.0 == row.id) {
                s.rect(Rect(14., y + 2., w - 28., 28.), 8., "#000000", 0.45);
                // The end stays in sight while typing.
                let dots: String = typed.chars().take(28).map(|_| '•').collect();
                let wide = self.paint.width(&dots, 13., 500);
                if typed.is_empty() {
                    s.text(At::Left, 26., y + 20.5, 12., 500, "#ffffff", 0.6, "Password, then Enter");
                } else {
                    s.text(At::Left, 24., y + 20.7, 13., 500, "#ffffff", 1., &dots);
                }
                s.rect(Rect(23. + wide, y + 8., 1.5, 16.), 0.7, GOLD, 1.);
                s.hit(Rect(14., y + 2., w - 28., 28.), Act::Nothing);
                y += 34.;
            }
        }
        if !l.said.is_empty() {
            s.text(At::Left, 18., y + 13.5, 11., 600, "#ffb4ad", 1., &self.paint.fit(&l.said, 11., 600, w - 36.));
            y += 20.;
        }
        s.rect(Rect(14., y + 4., w - 28., 1.), 0., "#ffffff", 0.2);
        let r = Rect(6., y + 9., w - 12., 28.);
        hover(s, r, &self.accent);
        s.text(At::Left, 18., r.1 + 18.7, 13., 500, "#ffffff", 1., if l.blue { "Bluetooth Settings…" } else { "Wi-Fi Settings…" });
        s.hit(r, Act::Run(if l.blue { "exec fable-settings bluetooth" } else { "exec fable-settings wifi" }));
        self.reach = Some(l);
    }

    fn popup(&mut self, s: &mut Scene<Act>, ptr: Option<(f32, f32)>) {
        s.rect(Rect(0., 0., MENU_WIDTH, self.menu_height()), 14., "#17181d", 0.38);
        let mut y = 6.;
        for (label, act) in self.menu.clone() {
            if label.is_empty() {
                s.rect(Rect(14., y + 4., MENU_WIDTH - 28., 1.), 0., "#ffffff", 0.2);
                y += 9.;
                continue;
            }
            let r = Rect(6., y, MENU_WIDTH - 12., 28.);
            let sure = matches!(act, Act::Power(p) if self.sure == Some(p));
            if sure || contains(ptr, r) {
                s.rect(r, 9., if sure { "#ff453a" } else { &self.accent }, 0.9);
            }
            s.text(At::Left, 18., y + 18.7, 13., 500, "#ffffff", 1., &if sure { "Click again to confirm".into() } else { self.paint.fit(&label, 13., 500, MENU_WIDTH - 36.) });
            s.hit(r, act);
            y += 28.;
        }
    }
}

/// A free place for a file: the one nearest to `want`, or the first in columns of `deep` from the top right.
fn spot(want: Option<(f32, f32)>, taken: &[Rect], (w, h): (f32, f32), deep: f32) -> Option<(f32, f32)> {
    // Names seldom fill the whole width, so neighbours may come a little closer.
    let free = |p: &(f32, f32)| {
        let me = Rect(p.0 + 5., p.1 + 4., DESK.0 - 10., DESK.1 - 8.);
        !taken.iter().any(|t| t.meets(me))
    };
    let Some((x, y)) = want else {
        let (cols, rows) = (((w - 6.) / DESK.0) as usize, (deep / DESK.1).max(1.) as usize);
        return (0..cols * rows).map(|i| (w - 6. - (i / rows + 1) as f32 * DESK.0, BAR + 8. + (i % rows) as f32 * DESK.1)).find(free);
    };
    let (x, y) = (x.min(w - DESK.0).max(0.), y.min(h - DESK.1).max(BAR));
    if free(&(x, y)) {
        return Some((x, y));
    }
    let far = |p: &(f32, f32)| (p.0 - x).powi(2) + (p.1 - y).powi(2);
    let steps = |from: f32, to: f32| (0..=((to - from) / 8.).max(0.) as usize).map(move |i| from + i as f32 * 8.);
    steps(BAR, h - DESK.1).flat_map(|y| steps(0., w - DESK.0).map(move |x| (x, y))).filter(free).min_by(|a, b| far(a).total_cmp(&far(b)))
}

fn buttons(n: &Note) -> impl Iterator<Item = &(String, String)> {
    n.actions.iter().filter(|a| a.0 != "default" && !a.1.is_empty()).take(3)
}
fn card(n: &Note) -> f32 {
    if buttons(n).next().is_some() { CARD + ROW } else { CARD }
}

pub const LOCK: &str = "exec fable-lock";
pub const SLEEP: &str = "exec systemctl suspend";

/// The draggable part of a slider in the control centre.
pub fn slider(act: &Act) -> Rect {
    Rect(56., if *act == Act::Bright { 286. } else { 338. }, 218., 44.)
}

/// A box with its own radius above and below, or with a hollow curve out to both sides above.
fn notch(Rect(x, y, w, h): Rect, top: f32, low: f32, flare: f32) -> String {
    let (r, b, turn) = (x + w, y + h, (flare > 0.) as u8);
    let (from, to, c) = if turn == 1 { (x - flare, r + flare, flare) } else { (x + top, r - top, top) };
    let (shoulder, hip) = (y + c, b - low);
    format!(
        "M{from} {y}A{c} {c} 0 0 {turn} {x} {shoulder}V{hip}A{low} {low} 0 0 0 {} {b}H{}A{low} {low} 0 0 0 {r} {hip}V{shoulder}A{c} {c} 0 0 {turn} {to} {y}Z",
        x + low, r - low
    )
}
fn clock(s: &mut Scene<Act>, (w, h): (f32, f32)) {
    let now = Now::get();
    let (c, d) = ((w / 2., h / 2.), w.min(h) - 22.);
    let r = d / 2.;
    let _ = write!(s.svg, r##"<circle cx="{}" cy="{}" r="{r}" fill="#f2f2f4"/>"##, c.0, c.1);
    let line = |s: &mut Scene<Act>, deg: f32, from: f32, to: f32, width: f32, color: &str| {
        let (sin, cos) = deg.to_radians().sin_cos();
        let _ = write!(
            s.svg,
            r#"<line x1="{}" y1="{}" x2="{}" y2="{}" stroke="{color}" stroke-width="{width}" stroke-linecap="round"/>"#,
            c.0 + sin * from,
            c.1 - cos * from,
            c.0 + sin * to,
            c.1 - cos * to
        );
    };
    for i in 0..60 {
        let big = i % 5 == 0;
        line(s, i as f32 * 6., r - 3., r - 3. - d * if big { 0.03 } else { 0.015 }, if big { 1.6 } else { 0.8 }, if big { "#3a3a3e" } else { "#9a9aa0" });
    }
    for n in 1..=12 {
        let (sin, cos) = (n as f32 * 30.).to_radians().sin_cos();
        s.text(At::Middle, c.0 + sin * d * 0.375, c.1 - cos * d * 0.375 + d * 0.042, d * 0.115, 600, "#1c1c1e", 1., &n.to_string());
    }
    line(s, (now.hour % 12) as f32 * 30. + now.minute as f32 / 2., 0., d * 0.24, d * 0.045, "#111113");
    line(s, now.minute as f32 * 6., 0., d * 0.375, d * 0.032, "#111113");
    let _ = write!(s.svg, r##"<circle cx="{}" cy="{}" r="{}" fill="#ff9f0a"/>"##, c.0, c.1, d * 0.03);
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_find_a_place() {
        let (screen, deep) = ((1366., 768.), 640.);
        let widget = Rect(1200., 0., 160., 200.);
        let mut taken = vec![widget];
        for _ in 0..70 {
            let Some(p) = spot(None, &taken, screen, deep) else { break };
            assert!(!taken.iter().any(|t| t.meets(Rect(p.0 + 5., p.1 + 4., DESK.0 - 10., DESK.1 - 8.))));
            taken.push(Rect(p.0, p.1, DESK.0, DESK.1));
        }
        assert_eq!(spot(None, &[], screen, deep), Some((1256., BAR + 8.)), "the first is at the top right");
        assert_eq!(spot(Some((300., 300.)), &taken[..1], screen, deep), Some((300., 300.)), "just where it was let go");
        assert_eq!(spot(Some((-50., 9999.)), &[], screen, deep), Some((0., 768. - DESK.1)), "but on the screen");
        let beside = spot(Some((310., 300.)), &[Rect(300., 300., DESK.0, DESK.1)], screen, deep).unwrap();
        assert!((beside.0 - 310.).hypot(beside.1 - 300.) < 110. && beside != (310., 300.), "{beside:?}");
        assert_eq!(spot(None, &[Rect(0., 0., 1366., 768.)], screen, deep), None);
    }
    #[test]
    fn the_notch_runs_into_the_frame() {
        let r = Rect(100., 0., 104., 25.);
        assert_eq!(notch(r, 0., 10., 7.), "M93 0A7 7 0 0 1 100 7V15A10 10 0 0 0 110 25H194A10 10 0 0 0 204 15V7A7 7 0 0 1 211 0Z");
        assert_eq!(notch(r, 11., 11., 0.), "M111 0A11 11 0 0 0 100 11V14A11 11 0 0 0 111 25H193A11 11 0 0 0 204 14V11A11 11 0 0 0 193 0Z");
    }
    #[test]
    fn counts_and_places() {
        assert_eq!([59, 61, 3723].map(|s| count(Duration::from_secs(s))), ["0:59", "1:01", "1:02:03"]);
        let p = Ui::read_places("Clock 12 40\nDock 1 1\nWeather nan 3\nCalendar 5.5 7\njunk");
        assert!(p == [(Kind::Clock, (12., 40.)), (Kind::Calendar, (5.5, 7.))]);
        assert_eq!(Ui::read_spots("-110 34 My%20file.txt\n5 x a\n1 2\n7 8 b"), [("My file.txt".into(), (-110., 34.)), ("b".into(), (7., 8.))]);
    }
}
