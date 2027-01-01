//! The shell of Fable OS. The window manager starts it, and leaving it (log out) ends the session.
mod apps;
#[allow(dead_code)] // Fable Files uses the rest
#[path = "../../files/src/convert.rs"]
mod convert;
#[allow(dead_code)] // Fable Files uses the rest
mod dnd;
#[allow(dead_code)] // Fable Settings uses the rest of it
mod doors;
mod draw;
mod hw;
mod now;
#[allow(dead_code)] // Fable Files uses the rest
#[path = "../../files/src/ops.rs"]
mod ops;
mod panels;
mod radio;
mod sys;
#[allow(dead_code)] // the apps use the rest
mod theme;

use apps::{Apps, run};
use cosmic_protocols::{
    corner_radius::v1::client::{cosmic_corner_radius_layer_v1::CosmicCornerRadiusLayerV1, cosmic_corner_radius_manager_v1::CosmicCornerRadiusManagerV1},
    toplevel_info::v1::client::{
        zcosmic_toplevel_handle_v1::{self as top, ZcosmicToplevelHandleV1},
        zcosmic_toplevel_info_v1::ZcosmicToplevelInfoV1,
    },
    toplevel_management::v1::client::zcosmic_toplevel_manager_v1::ZcosmicToplevelManagerV1,
};
use dnd::{Dnd, Drag};
use draw::{Painter, Rect, Scene};
use convert::{EDGE, Over};
use panels::{Live, Ring, Style, Act, BAR, CENTRE, DESK, DOCK_GAP, DOCK_SIDE, DOCK_TOP, Flash, ISLAND, Kind, LOCK, MENU_WIDTH, NOTCH, Reach, SLEEP, Ui, WIDGETS, Win, slider};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, FrameCallbackData, Region},
    delegate_dispatch2, delegate_registry,
    dispatch2::Dispatch2,
    foreign_toplevel_list::{ForeignToplevelList, ForeignToplevelListHandler},
    output::{OutputHandler, OutputState},
    reexports::{
        calloop::{
            EventLoop, LoopHandle,
            channel::{Event, channel},
            timer::{TimeoutAction, Timer},
        },
        calloop_wayland_source::WaylandSource,
        client::{
            Connection, Proxy, QueueHandle,
            globals::registry_queue_init,
            protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface::WlSurface},
        },
        protocols::ext::{
            background_effect::v1::client::{ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1, ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1},
            foreign_toplevel_list::v1::client::ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
        },
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers},
        pointer::{CursorIcon, PointerEvent, PointerEventKind, PointerHandler, ThemeSpec, ThemedPointer},
    },
    shell::{
        WaylandSurface,
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure, SurfaceKind},
    },
    shm::{Shm, ShmHandler, slot::SlotPool},
};
use std::os::unix::process::CommandExt as _;
use std::{
    collections::HashMap,
    env, fs,
    os::unix::net::UnixDatagram,
    path::PathBuf,
    sync::{atomic::AtomicBool, mpsc::Sender},
    time::{Duration, Instant},
};
use sys::{Do, How, Media, Msg, Note, Now, Row, Status, Weather};

struct Panel {
    kind: Kind,
    output: wl_output::WlOutput,
    layer: LayerSurface,
    glass: Option<ExtBackgroundEffectSurfaceV1>,
    corners: Option<CosmicCornerRadiusLayerV1>,
    size: (u32, u32),
    scale: i32,
    ready: bool,
    dirty: bool,
    /// A frame is on its way to the screen; draw again when it got there.
    waiting: Option<Instant>,
    ptr: Option<(f32, f32)>,
    hits: Vec<(Rect, Act)>,
    /// The island without its wave, and the drawing it came from.
    still: Option<(String, Vec<u8>)>,
    /// Of a dock: 0 when it is up, 1 when it is out of the way.
    hidden: f32,
    /// When it was first drawn.
    shown: Option<Instant>,
    /// Closed, but still on its way back into its button.
    leaving: Option<Instant>,
}

/// Nobody reports when a panel nobody can see was drawn; after this long, go on without.
const SLOW: Duration = Duration::from_millis(100);
/// The window manager needs at most 0.8 seconds to squeeze a panel into its button.
const LEAVE: Duration = Duration::from_millis(900);
/// How long it pours out of its button.
const OPENING: Duration = Duration::from_millis(500);
/// How long a file is held still before it can be converted.
const HOLD: Duration = Duration::from_millis(450);
/// Between two steps of the wave in the island.
const WAVE: Duration = Duration::from_millis(50);

struct Top {
    key: u32,
    ext: ExtForeignToplevelHandleV1,
    cosmic: Option<ZcosmicToplevelHandleV1>,
    /// Its icon in the dock, as the window manager knows it.
    icon: [i32; 4],
}

struct Shell {
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    compositor: CompositorState,
    layers: LayerShell,
    shm: Shm,
    pool: SlotPool,
    glass: Option<ExtBackgroundEffectManagerV1>,
    corners: Option<CosmicCornerRadiusManagerV1>,
    toplevels: ForeignToplevelList,
    info: Option<ZcosmicToplevelInfoV1>,
    manager: Option<ZcosmicToplevelManagerV1>,
    qh: QueueHandle<Shell>,
    handle: LoopHandle<'static, Shell>,
    to: Sender<Do>,
    ui: Ui,
    panels: Vec<Panel>,
    tops: Vec<Top>,
    count: u64,
    main: Option<wl_output::WlOutput>,
    /// The screen the mouse was last on; panels open there.
    here: Option<wl_output::WlOutput>,
    seat: Option<wl_seat::WlSeat>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<ThemedPointer>,
    drag: Option<Act>,
    /// The widget in the user's hand, and what to add to the mouse's place in it.
    carry: Option<(Kind, (f32, f32))>,
    /// Drags from and to other windows, and the folder that lies on the desktop.
    dnd: Option<Dnd>,
    desk: PathBuf,
    /// The file on the desktop under the pressed button, and where and when that was.
    held: Option<(PathBuf, (f32, f32), Instant)>,
    /// Where files that are on their way to the desktop should lie.
    wishes: HashMap<String, (f32, f32)>,
    clicked: Option<(PathBuf, Instant)>,
    scrolled: f64,
    /// The warmth of the screen that the window manager was last told.
    night: String,
    /// The screen reader, and what it is saying for the shell.
    reader: Option<std::process::Child>,
    voice: Option<std::process::Child>,
    said: String,
    /// The words Fable Store was asked for last.
    asked: String,
    tx: smithay_client_toolkit::reexports::calloop::channel::Sender<Msg>,
    stepped: Instant,
    minute: u32,
    counting: bool,
    /// The wave in the island is going to move on.
    waving: bool,
    exit: bool,
}

/// For objects whose events do not matter here.
struct Quiet;
impl<I: Proxy> Dispatch2<I, Shell> for Quiet {
    fn event(&self, _: &mut Shell, _: &I, _: I::Event, _: &Connection, _: &QueueHandle<Shell>) {}
}

/// The key of the window a handle belongs to.
struct Key(u32);
impl Dispatch2<ZcosmicToplevelHandleV1, Shell> for Key {
    fn event(&self, sh: &mut Shell, _: &ZcosmicToplevelHandleV1, event: top::Event, _: &Connection, _: &QueueHandle<Shell>) {
        let state = match event {
            top::Event::State { state } => state,
            top::Event::Geometry { output, x, y, width, height } => {
                if let Some(w) = sh.ui.wins.iter_mut().find(|w| w.key == self.0) {
                    (w.at, w.on) = (Rect(x as f32, y as f32, width as f32, height as f32), number(&output));
                }
                return;
            }
            _ => return,
        };
        let on = |n: u32| state.chunks_exact(4).any(|b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]]) == n);
        let Some(w) = sh.ui.wins.iter_mut().find(|w| w.key == self.0) else { return };
        (w.covers, w.minimised, w.fullscreen) = (on(0), on(1), on(3));
        if on(2) && !w.active {
            sh.count += 1;
            w.last = sh.count;
        }
        w.active = on(2);
        sh.stepped = Instant::now();
        sh.dirty(&[Kind::Bar, Kind::Dock, Kind::Island]);
    }
}

/// Tells screens apart.
fn number(o: &wl_output::WlOutput) -> u32 {
    o.id().protocol_id()
}

fn socket() -> PathBuf {
    let dir = env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(env::temp_dir);
    dir.join(format!("fable-shell-{}", env::var("WAYLAND_DISPLAY").unwrap_or_default().replace('/', "_")))
}

fn main() {
    // `fable-shell start`, `fable-shell volume-up`… talk to the shell that is already running.
    let words: Vec<String> = env::args().skip(1).collect();
    if !words.is_empty() {
        let sent = UnixDatagram::unbound().and_then(|s| s.send_to(words.join(" ").as_bytes(), socket()));
        if let Err(e) = sent {
            eprintln!("fable-shell is not running: {e}");
            std::process::exit(1);
        }
        return;
    }
    // Month and day names, and 12 or 24 hours, follow the user's language.
    unsafe { libc::setlocale(libc::LC_ALL, c"".as_ptr()) };

    let conn = Connection::connect_to_env().expect("fable-shell needs a running window manager");
    let (tx, rx) = channel();
    // Before the shell's own queue: nothing may be waiting there unseen when the loop first sleeps.
    let drags = tx.clone();
    let (dnd, mut ears) = Dnd::new(conn.clone(), move |d| drop(drags.send(Msg::Drag(d)))).unzip();
    let (globals, queue) = registry_queue_init::<Shell>(&conn).expect("cannot list what the window manager offers");
    let qh = queue.handle();
    let mut events: EventLoop<Shell> = EventLoop::try_new().expect("cannot create the event loop");
    let handle = events.handle();
    WaylandSource::new(conn, queue).insert(handle.clone()).expect("cannot listen to the window manager");

    let asker = tx.clone();
    let _ = handle.insert_source(rx, |e, _, sh| {
        if let Event::Msg(m) = e {
            sh.message(m)
        }
    });
    let _ = fs::remove_file(socket());
    match UnixDatagram::bind(socket()) {
        Ok(s) => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let mut b = [0; 4096];
                while let Ok(n) = s.recv(&mut b) {
                    let _ = tx.send(Msg::Command(String::from_utf8_lossy(&b[..n]).into_owned()));
                }
            });
        }
        Err(e) => eprintln!("fable-shell: keyboard shortcuts will not work: {e}"),
    }
    // Without a desktop folder the setting names the home folder, which does not belong there.
    let desk = Some(ops::user_dir("Desktop")).filter(|d| *d != ops::home()).unwrap_or_default();
    let news = tx.clone();
    ops::watch(&desk, move || drop(news.send(Msg::Desk)));
    let _ = handle.insert_source(Timer::immediate(), |_, _, sh| TimeoutAction::ToInstant(sh.tick()));

    let shm = Shm::bind(&globals, &qh).expect("the window manager has no shared memory");
    let mut sh = Shell {
        registry: RegistryState::new(&globals),
        seats: SeatState::new(&globals, &qh),
        outputs: OutputState::new(&globals, &qh),
        compositor: CompositorState::bind(&globals, &qh).expect("the window manager has no compositor"),
        layers: LayerShell::bind(&globals, &qh).expect("the window manager does not support panels"),
        pool: SlotPool::new(1 << 20, &shm).expect("cannot allocate memory for pictures"),
        shm,
        glass: globals.bind(&qh, 1..=1, Quiet).ok(),
        corners: globals.bind(&qh, 2..=2, Quiet).ok(),
        toplevels: ForeignToplevelList::new(&globals, &qh),
        info: globals.bind(&qh, 2..=3, Quiet).ok(),
        manager: globals.bind(&qh, 1..=4, Quiet).ok(),
        qh,
        handle,
        to: sys::start(tx),
        ui: Ui {
            paint: Painter::new(),
            apps: Apps::load(),
            sys: Status::default(),
            media: None::<Media>,
            weather: Weather::default(),
            power: sys::battery(),
            sound: Default::default(),
            since: Instant::now(),
            timer: None,
            style: Style::load(),
            places: Ui::read_places(&apps::setting("widget-places")),
            wins: vec![],
            desk: vec![],
            spots: Ui::read_spots(&apps::setting("desk-places")),
            ring: None,
            naming: None,
            picked: None,
            onto: None,
            names: ops::icon_names(),
            screen: (1366., 768.),
            on: 0,
            news: vec![],
            query: String::new(),
            offers: vec![],
            looking: false,
            all: false,
            sel: None,
            scroll: 0,
            menu: vec![],
            reach: None,
            menu_at: (0., 0.),
            sure: None,
            quiet: apps::setting("focus") == "on",
            cell_size: apps::dock_size(),
            accent: format!("#{:06x}", theme::current().accent),
            open: vec![],
            flash: None,
            big: false,
            size: NOTCH,
            speed: (0., 0.),
            lift: 0.,
            near: 0.,
            started: Instant::now(),
            light: vec![],
        },
        panels: vec![],
        tops: vec![],
        count: 0,
        main: None,
        here: None,
        night: String::new(),
        reader: None,
        voice: None,
        said: String::new(),
        asked: String::new(),
        tx: asker,
        seat: None,
        keyboard: None,
        pointer: None,
        drag: None,
        carry: None,
        dnd,
        desk,
        held: None,
        wishes: HashMap::new(),
        clicked: None,
        scrolled: 0.,
        stepped: Instant::now(),
        minute: 60,
        counting: false,
        waving: false,
        exit: false,
    };
    sh.screen_reader();
    while !sh.exit {
        let late = sh.panels.iter().any(|p| p.ready && p.dirty && p.waiting.is_some());
        if let Err(e) = events.dispatch(late.then_some(SLOW), &mut sh) {
            eprintln!("fable-shell: {e}");
            std::process::exit(1);
        }
        ears.iter_mut().for_each(|e| e.hear());
        sh.flush();
    }
    let _ = fs::remove_file(socket());
}

impl Shell {
    fn dirty(&mut self, kinds: &[Kind]) {
        for p in self.panels.iter_mut().filter(|p| kinds.contains(&p.kind)) {
            p.dirty = true;
        }
    }

    fn screen_of(&self, o: &wl_output::WlOutput) -> (f32, f32) {
        self.outputs.info(o).and_then(|i| i.logical_size).map_or(self.ui.screen, |(w, h)| (w as f32, h as f32))
    }
    /// Does something for the screen a panel is on, which may be another than the main one.
    fn on_screen_of<R>(&mut self, i: usize, f: impl FnOnce(&mut Self) -> R) -> R {
        let o = self.panels[i].output.clone();
        let was = (self.ui.screen, self.ui.on);
        (self.ui.screen, self.ui.on) = (self.screen_of(&o), number(&o));
        let r = f(self);
        (self.ui.screen, self.ui.on) = was;
        r
    }

    /// Position and size of a panel on its screen. Zero means "as wide or high as the screen".
    fn place(&mut self, i: usize) -> (f32, f32, f32, f32) {
        self.on_screen_of(i, |sh| sh.place_here(sh.panels[i].kind, sh.panels[i].hidden))
    }
    fn place_here(&self, kind: Kind, hidden: f32) -> (f32, f32, f32, f32) {
        let (w, h) = self.ui.screen;
        match kind {
            Kind::Wallpaper | Kind::Outside => (0., 0., 0., 0.),
            Kind::Bar => (0., 0., 0., BAR),
            Kind::Desk => {
                let r = self.ui.desk_box();
                (r.0, r.1, r.2, r.3)
            }
            Kind::Clock | Kind::Calendar | Kind::Weather => {
                let r = self.ui.widget_rect(kind);
                (r.0, r.1, r.2, r.3)
            }
            Kind::Island => ((w - ISLAND.0) / 2., 0., ISLAND.0, ISLAND.1),
            Kind::Dock => {
                let s = self.ui.slab();
                let (dw, dh) = (s.0 + 2. * DOCK_SIDE, s.1 + DOCK_TOP + DOCK_GAP);
                // Two pixels stay on screen to notice the mouse.
                ((w - dw) / 2., h - dh + hidden * (dh - 2.), dw, dh)
            }
            Kind::Start => {
                let (sw, sh) = self.ui.start_size();
                let floor = h - DOCK_GAP - self.ui.slab().1;
                ((w - sw) / 2., BAR + ((floor - BAR - sh) / 2.).max(6.), sw, sh)
            }
            Kind::Centre => (w - CENTRE.0 - 10., BAR + 8., CENTRE.0, self.ui.centre_height()),
            Kind::News => (w - panels::NEWS - 10., BAR + 8., panels::NEWS, self.ui.news_height()),
            Kind::Reach => {
                let (y, rh) = self.ui.reach_place();
                (w - CENTRE.0 + 4., y.min(h - rh - 4.), panels::REACH_WIDTH, rh)
            }
            Kind::Ring => {
                let (x, y) = self.ui.ring.as_ref().map_or((0., 0.), |r| r.middle((w, h)));
                (x - EDGE, y - EDGE, 2. * EDGE, 2. * EDGE)
            }
            Kind::Name => {
                let at = self.ui.naming.as_ref().and_then(|n| self.ui.desk_places().into_iter().find(|p| p.0.path == n.0)).map_or(Rect(w / 2., h / 2., 0., 0.), |p| p.1);
                ((at.0 + at.2 / 2. - 110.).clamp(4., w - 224.), (at.1 + 60.).min(h - 34.), 220., 30.)
            }
            Kind::Menu => {
                let mh = self.ui.menu_height();
                let (x, y) = self.ui.menu_at;
                (x.clamp(4., w - MENU_WIDTH - 4.), if y + mh > h - 4. { (y - mh).max(BAR) } else { y }, MENU_WIDTH, mh)
            }
        }
    }

    fn settle(&mut self, i: usize) {
        let ((x, y, w, h), screen) = (self.place(i), self.screen_of(&self.panels[i].output));
        let p = &self.panels[i];
        p.layer.set_size(w.round() as u32, h.round() as u32);
        if !matches!(p.kind, Kind::Wallpaper | Kind::Bar | Kind::Outside) {
            // Panels are cut off at the right and bottom of the screen, unless they hang from that edge.
            let below = screen.1 - y - h;
            p.layer.set_margin(y.round() as i32, 0, if p.kind == Kind::Dock { below.round() as i32 } else { 0 }, x.round() as i32);
        }
        p.layer.commit();
    }

    fn settle_all(&mut self, which: impl Fn(&Panel) -> bool) {
        for i in 0..self.panels.len() {
            if which(&self.panels[i]) {
                self.settle(i);
            }
        }
    }

    fn add(&mut self, kind: Kind, output: &wl_output::WlOutput) {
        let surface = self.compositor.create_surface(&self.qh);
        let level = match kind {
            // Under the widgets, whichever came first.
            Kind::Wallpaper | Kind::Desk => Layer::Background,
            Kind::Clock | Kind::Calendar | Kind::Weather => Layer::Bottom,
            // Panels on the top level get clear glass, the ones above it frosted glass.
            Kind::Island if self.ui.style.glass == "frosted" => Layer::Overlay,
            Kind::Bar | Kind::Dock | Kind::Island | Kind::Outside | Kind::Centre | Kind::News => Layer::Top,
            Kind::Start | Kind::Menu | Kind::Ring | Kind::Name | Kind::Reach => Layer::Overlay,
        };
        let mut name = format!("fable-{}", format!("{kind:?}").to_lowercase());
        // The window manager squeezes it out of its button, and has to know where that is.
        let bar = self.panels.iter().find(|p| p.kind == Kind::Bar && p.output == *output).filter(|_| kind == Kind::Centre);
        if let Some((b, _)) = bar.and_then(|p| p.hits.iter().find(|h| h.1 == Act::Centre)) {
            name += &format!(" {} {}", b.0 as i32, b.2 as i32);
        }
        let layer = self.layers.create_layer_surface(&self.qh, surface, level, Some(name), Some(output));
        layer.set_anchor(match kind {
            Kind::Wallpaper | Kind::Outside => Anchor::all(),
            Kind::Bar => Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
            Kind::Dock => Anchor::BOTTOM | Anchor::LEFT,
            _ => Anchor::TOP | Anchor::LEFT,
        });
        layer.set_exclusive_zone(match kind {
            Kind::Bar => BAR as i32,
            Kind::Outside => 0,
            _ => -1,
        });
        if matches!(kind, Kind::Start | Kind::Centre | Kind::News | Kind::Menu | Kind::Name | Kind::Reach) {
            layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        }
        let see_through = matches!(kind, Kind::Wallpaper | Kind::Bar | Kind::Desk | Kind::Outside) || kind == Kind::Island && self.ui.style.glass.is_empty();
        let glass = self.glass.as_ref().filter(|_| !see_through).map(|g| g.get_background_effect(layer.wl_surface(), &self.qh, Quiet));
        let SurfaceKind::Wlr(wlr) = layer.kind() else { return };
        let corners = self.corners.as_ref().filter(|_| !see_through).map(|c| c.get_corner_radius_layer(wlr, &self.qh, Quiet));
        let p = Panel { kind, output: output.clone(), layer, glass, corners, size: (0, 0), scale: 1, ready: false, dirty: true, waiting: None, ptr: None, hits: vec![], still: None, hidden: 0., shown: None, leaving: None };
        self.panels.push(p);
        self.settle(self.panels.len() - 1);
    }

    /// Adds or removes the widgets, whichever the settings and the weather ask for.
    fn show_widgets(&mut self) {
        if apps::setting("widgets") == "off" {
            return self.panels.retain(|p| !WIDGETS.contains(&p.kind));
        }
        let Some(o) = self.main.clone() else { return };
        for k in WIDGETS {
            if !self.panels.iter().any(|p| p.kind == k) && (k != Kind::Weather || !self.ui.weather.place.is_empty()) {
                self.add(k, &o);
            }
        }
    }

    fn take_screen(&mut self, output: wl_output::WlOutput) {
        (self.ui.screen, self.ui.on) = (self.screen_of(&output), number(&output));
        self.add(Kind::Island, &output);
        self.main = Some(output);
        self.show_desk();
        self.show_widgets();
    }

    /// Reads the desktop folder and shows what is in it.
    fn show_desk(&mut self) {
        let Some(o) = self.main.clone() else { return };
        let list = ops::list(&self.desk, false, "", ops::Sort::Name, false);
        let read = list.is_ok();
        self.ui.desk = list.unwrap_or_default();
        self.ui.desk.retain(|f| !f.up);
        if read {
            self.arrange();
        }
        if self.ui.desk.is_empty() {
            return self.panels.retain(|p| p.kind != Kind::Desk);
        }
        if !self.panels.iter().any(|p| p.kind == Kind::Desk) {
            return self.add(Kind::Desk, &o);
        }
        self.settle_all(|p| p.kind == Kind::Desk);
        self.dirty(&[Kind::Desk]);
    }

    /// Every new file gets a place, and nobody else moves for it.
    fn arrange(&mut self) {
        let before = self.ui.spots.clone();
        let names: Vec<String> = self.ui.desk.iter().map(|f| f.name.clone()).collect();
        let new: Vec<&String> = names.iter().filter(|n| !before.iter().any(|s| s.0 == **n)).collect();
        let mut gone = self.ui.spots.iter_mut().filter(|s| !names.contains(&s.0));
        // One gone and one new is a file with another name.
        if let ([one], Some(old), None) = (&new[..], gone.next(), gone.next())
            && !self.wishes.contains_key(*one)
        {
            old.0 = one.to_string();
        }
        self.ui.spots.retain(|s| names.contains(&s.0));
        for n in new.into_iter().filter(|n| !self.ui.spots.iter().any(|s| s.0 == **n)).cloned().collect::<Vec<_>>() {
            let want = self.wishes.remove(&n);
            self.ui.put(&n, want);
        }
        if self.ui.spots != before {
            self.keep_places();
        }
    }
    fn keep_places(&self) {
        let lines: Vec<String> = self.ui.spots.iter().map(|(n, (x, y))| format!("{x:.0} {y:.0} {}", ops::encode(n.as_ref()))).collect();
        apps::save("desk-places", &lines);
    }

    /// Files from any window, over the desktop or let go there.
    fn dragged(&mut self, d: Drag) {
        let to = match &d {
            Drag::Over(s, at, _) | Drag::Drop(s, at, ..) => self.panels.iter().find(|p| p.layer.wl_surface() == s).and_then(|p| {
                let folder = p.hits.iter().find(|h| h.0.has(*at)).and_then(|h| self.ui.desk.iter().find(|f| f.dir && h.1 == Act::File(f.path.clone())));
                (matches!(p.kind, Kind::Wallpaper | Kind::Desk) || WIDGETS.contains(&p.kind)).then(|| folder.map_or(&self.desk, |f| &f.path).clone())
            }),
            Drag::Gone => None,
        }
        .filter(|to| to.is_dir());
        if let (Drag::Over(..), Some(dnd)) = (&d, &self.dnd) {
            dnd.take(to.is_some());
        }
        let onto = to.clone().filter(|to| matches!(d, Drag::Over(..)) && *to != self.desk);
        if onto != self.ui.onto {
            self.ui.onto = onto;
            self.dirty(&[Kind::Desk]);
        }
        let (Drag::Drop(s, at, copy, files), Some(mut to)) = (d, to) else { return };
        // A folder let go on its own place only moves a little.
        if files.contains(&to) {
            to = self.desk.clone();
        }
        if let Some(i) = self.panels.iter().position(|p| *p.layer.wl_surface() == s).filter(|_| to == self.desk) {
            let from = self.place(i);
            // Where its picture was, which hangs from the mouse.
            let want = (from.0 + at.0 - DESK.0 / 2. + 27., from.1 + at.1 - 6.);
            for f in &files {
                let Some(name) = f.file_name() else { continue };
                if !copy && f.parent() == Some(&self.desk) {
                    self.ui.put(&name.to_string_lossy(), Some(want));
                } else if let Some(name) = ops::free(&self.desk.join(name)).file_name() {
                    self.wishes.insert(name.to_string_lossy().into(), want);
                }
            }
            self.keep_places();
            self.settle_all(|p| p.kind == Kind::Desk);
            self.dirty(&[Kind::Desk]);
        }
        let tx = self.tx.clone();
        // shortcut: a big copy from another drive shows no progress, use the island for it when that is missed.
        std::thread::spawn(move || {
            for f in files.iter().filter(|f| **f != to) {
                if let Err(e) = ops::place(f, &to, !copy, ops::Clash::KeepBoth, &AtomicBool::new(false), |_| ()) {
                    let _ = tx.send(tell(if copy { "Could not copy a file" } else { "Could not move a file" }, e));
                }
            }
        });
    }

    /// The mouse pulls a file off its place on the desktop.
    fn lift(&mut self, i: usize, path: PathBuf) {
        let mut px = vec![0; 54 * 54 * 4];
        let art = self.ui.desk.iter().find(|f| f.path == path).cloned().and_then(|f| self.ui.file_art(&f, 0., 0., 54.));
        self.ui.paint.paint(&Scene::<Act> { art: art.into_iter().collect(), ..Default::default() }, &mut px, 54, 54, 1.);
        if let Some(d) = &self.dnd {
            d.start(self.panels[i].layer.wl_surface(), &[path], Some((54, px)));
        }
    }

    /// Makes a file of another kind beside this one.
    fn convert(&mut self, file: PathBuf, to: &'static str) {
        let here = self.ui.desk_places().into_iter().find(|p| p.0.path == file).map(|p| (p.1.0, p.1.1));
        if let (Some(at), Some(new)) = (here, convert::beside(&file, to)) {
            self.wishes.insert(new.file_name().unwrap_or_default().to_string_lossy().into(), at);
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let (began, mut told) = (Instant::now(), false);
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            let made = convert::convert(&file, to, &AtomicBool::new(false), |_| {
                if !told && began.elapsed() > Duration::from_secs(2) {
                    told = true;
                    let _ = tx.send(tell("Converting…", format!("{name} to {}", to.to_uppercase())));
                }
            });
            let _ = match made {
                Ok(new) if told => tx.send(tell("Converted", format!("{} is ready", new.file_name().unwrap_or_default().to_string_lossy()))),
                Ok(_) => Ok(()),
                Err(e) => tx.send(tell("Could not convert", e)),
            };
        });
    }

    /// The mouse was held still on a file: what it can become appears around it.
    fn open_ring(&mut self, file: PathBuf, at: (f32, f32)) {
        let formats = convert::formats(std::slice::from_ref(&file));
        let (false, Some(o)) = (formats.is_empty(), self.main.clone()) else { return };
        self.held = None;
        self.ui.ring = Some(Ring { file, formats, from: at, mouse: at });
        self.add(Kind::Ring, &o);
        self.dirty(&[Kind::Desk]);
    }
    fn close_ring(&mut self) -> Option<Ring> {
        self.panels.retain(|p| p.kind != Kind::Ring);
        self.dirty(&[Kind::Desk]);
        self.ui.ring.take()
    }

    /// Gives a file on the desktop the typed name. Its ending stays.
    fn rename(&mut self, file: PathBuf, text: &str) {
        let Some(old) = self.ui.desk.iter().find(|f| f.path == file).cloned() else { return };
        let (text, end) = (text.trim(), format!(".{}", old.split().1));
        if text.is_empty() {
            return;
        }
        let name = if end == "." || text.ends_with(&end) { text.to_owned() } else { format!("{text}{end}") };
        match ops::rename(&file, &name) {
            Ok(new) => {
                self.ui.spots.iter_mut().filter(|s| s.0 == old.name).for_each(|s| s.0 = name.clone());
                self.ui.picked = Some(new);
                self.keep_places();
                self.show_desk();
            }
            Err(e) => {
                let _ = self.tx.send(tell("Could not rename it", e));
            }
        }
    }

    fn close(&mut self) {
        let was = std::mem::take(&mut self.ui.open);
        if was.contains(&Kind::Name)
            && let Some((file, text, _)) = self.ui.naming.take()
        {
            self.rename(file, &text);
        }
        self.panels.retain(|p| p.kind != Kind::Outside && (p.kind == Kind::Centre || !was.contains(&p.kind)));
        for p in self.panels.iter_mut().filter(|p| p.kind == Kind::Centre && p.leaving.is_none()) {
            p.leaving = Some(Instant::now());
            p.layer.set_keyboard_interactivity(KeyboardInteractivity::None);
            if let Ok(none) = Region::new(&self.compositor) {
                p.layer.wl_surface().set_input_region(Some(none.wl_region()));
            }
            p.layer.commit();
            let _ = self.handle.insert_source(Timer::from_duration(LEAVE), |_, _, sh| {
                sh.panels.retain(|p| p.leaving.is_none_or(|t| t.elapsed() < LEAVE));
                TimeoutAction::Drop
            });
        }
        self.ui.sure = None;
        self.ui.reach = None;
        self.drag = None;
        self.dirty(&[Kind::Bar]);
    }

    /// Whether a panel is still on its way to the screen. A click meant for it lands beside it then.
    fn opening(&self) -> bool {
        let time = |k| if k == Kind::Centre { OPENING } else { Duration::ZERO };
        self.panels.iter().any(|p| self.ui.open.contains(&p.kind) && p.shown.is_none_or(|t| t.elapsed() < time(p.kind)))
    }

    /// Opens the list of networks or devices, without closing the control centre.
    fn open_reach(&mut self, blue: bool) {
        self.close_reach();
        let Some(here) = self.panels.iter().find(|p| p.kind == Kind::Centre).map(|p| p.output.clone()) else { return };
        self.ui.reach = Some(Reach { blue, ..Default::default() });
        self.ui.open.push(Kind::Reach);
        self.add(Kind::Reach, &here);
        self.said.clear();
        self.say(if blue { "Bluetooth devices. Settings has them for the keyboard." } else { "Networks. Settings has them for the keyboard." });
        self.look_around(blue);
    }
    fn close_reach(&mut self) {
        self.ui.reach = None;
        self.ui.open.retain(|k| *k != Kind::Reach);
        self.panels.retain(|p| p.kind != Kind::Reach);
    }
    fn look_around(&self, blue: bool) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Reach(blue, sys::reach(blue), false));
            sys::search(blue);
            tx.send(Msg::Reach(blue, sys::reach(blue), true))
        });
    }
    fn join(&mut self, row: Row, password: String) {
        let Some(l) = &mut self.ui.reach else { return };
        (l.busy, l.field) = (Some(row.id.clone()), None);
        l.said.clear();
        let (tx, blue) = (self.tx.clone(), l.blue);
        std::thread::spawn(move || {
            let done = sys::join(&row, &password);
            let _ = tx.send(Msg::Reach(blue, sys::reach(blue), false));
            tx.send(Msg::Joined(row, done))
        });
        self.show_reach();
    }
    fn show_reach(&mut self) {
        self.settle_all(|p| p.kind == Kind::Reach);
        self.dirty(&[Kind::Reach]);
    }

    /// Opens one of the pop-up panels, or closes it if it was open.
    fn toggle(&mut self, kind: Kind) {
        let was = self.ui.open.contains(&kind);
        self.close();
        let (false, Some(here)) = (was, self.here.clone().or(self.main.clone())) else { return };
        if kind == Kind::Start {
            self.ui.query.clear();
            self.ui.offers.clear();
            self.asked.clear();
            (self.ui.all, self.ui.sel, self.ui.scroll) = (false, None, 0);
            self.ui.apps.scan();
        }
        self.ui.open.push(kind);
        self.said.clear();
        match kind {
            Kind::Start => self.say("Apps. Type to search, or use the arrow keys."),
            Kind::Centre => self.say("Control centre. Settings has all of this for the keyboard."),
            Kind::News => {
                let all: Vec<String> = self.ui.news.iter().map(|n| format!("{}. {}", n.title, n.body)).collect();
                self.say(&if all.is_empty() { "No notifications".into() } else { format!("Notifications. {}", all.join(". ")) });
            }
            _ => {}
        }
        for o in self.outputs.outputs().collect::<Vec<_>>() {
            self.add(Kind::Outside, &o);
        }
        // Opened again on its way out, it turns round.
        let back = self.panels.iter_mut().find(|p| p.kind == kind && p.output == here && p.leaving.is_some());
        if let Some(p) = back {
            (p.leaving, p.dirty) = (None, true);
            p.layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
            p.layer.commit();
        } else {
            self.panels.retain(|p| p.leaving.is_none());
            self.add(kind, &here);
        }
        self.dirty(&[Kind::Bar]);
    }

    fn menu(&mut self, at: (f32, f32), items: Vec<(String, Act)>) {
        self.close();
        self.ui.menu = items;
        self.ui.menu_at = at;
        self.toggle(Kind::Menu);
    }

    fn flash(&mut self, f: Flash) {
        let secs = match &f {
            Flash::Note(_) => 5.,
            Flash::Power(..) => 3.,
            Flash::TimeUp => 8.,
            _ => 1.6,
        };
        let until = Instant::now() + Duration::from_secs_f32(secs);
        if let Some((Flash::Note(old), _)) = self.ui.flash.replace((f, until)) {
            let same = matches!(&self.ui.flash, Some((Flash::Note(n), _)) if n.id == old.id);
            if !same && !old.keep {
                let _ = self.to.send(Do::NoteClosed(old.id, false, None));
            }
        }
        let _ = self.handle.insert_source(Timer::from_deadline(until), move |_, _, sh| {
            if sh.ui.flash.as_ref().is_some_and(|f| f.1 <= until) {
                sh.unflash(false);
            }
            TimeoutAction::Drop
        });
        self.wake_island();
    }

    fn unflash(&mut self, clicked: bool) {
        if let Some((Flash::Note(n), _)) = self.ui.flash.take() {
            if clicked {
                self.finish(n, "default");
            } else if !n.keep {
                let _ = self.to.send(Do::NoteClosed(n.id, false, None));
            }
        }
        self.wake_island();
    }

    /// The person chose something for a notification. "" only takes it away.
    fn finish(&mut self, n: Note, action: &str) {
        self.ui.news.retain(|o| o.id != n.id);
        self.news_changed();
        let known = n.actions.iter().any(|a| a.0 == action);
        let _ = self.to.send(Do::NoteClosed(n.id, true, known.then(|| action.to_owned())));
        // Without an action of its own, a click shows the app.
        if (action == "default" || action == "open") && let Some(id) = self.ui.apps.of_window(&n.app).map(|a| a.id.clone()) {
            self.show_app(&id);
        }
    }
    fn news_changed(&mut self) {
        self.settle_all(|p| p.kind == Kind::News);
        self.dirty(&[Kind::News, Kind::Bar]);
    }

    /// Starts or stops the screen reader, as the setting says.
    fn screen_reader(&mut self) {
        let on = apps::setting("screen-reader") == "on";
        if on && self.reader.is_none() {
            self.reader = std::process::Command::new("fable-speak").spawn().inspect_err(|e| eprintln!("fable-shell: fable-speak: {e}")).ok();
        } else if !on {
            self.hush();
            if let Some(mut r) = self.reader.take() {
                let _ = r.kill();
                let _ = r.wait();
                let _ = std::process::Command::new("fable-speak").arg("hush").status();
            }
        }
    }
    fn hush(&mut self) {
        if let Some(mut v) = self.voice.take() {
            let _ = v.kill();
            let _ = v.wait();
        }
    }
    /// The shell's panels are drawings, so it says itself what is on them.
    fn say(&mut self, text: &str) {
        if self.reader.is_none() || text.is_empty() || text == self.said {
            return;
        }
        self.hush();
        self.said = text.into();
        self.voice = std::process::Command::new("fable-speak").args(["say", text]).process_group(0).spawn().ok();
    }

    /// Warmer colours in the hours the person chose. The window manager follows this file.
    fn night_light(&mut self, hour: u32) {
        let hours = apps::setting("night-hours");
        let (from, to) = hours.split_once('-').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))).unwrap_or((20, 6));
        let on = apps::setting("night-light") == "on" && is_night(hour, from, to);
        let warm = if on { apps::setting("night-warmth").parse().unwrap_or(50.0f32).clamp(0., 100.) / 100. } else { 0. };
        let text = format!("{warm:?}");
        if text != self.night {
            let dir = apps::config().join("cosmic/com.system76.CosmicComp/v1");
            if let Err(e) = fs::create_dir_all(&dir).and_then(|_| fs::write(dir.join("night_light"), &text)) {
                eprintln!("fable-shell: cannot change the night light: {e}");
            }
            self.night = text;
        }
    }

    fn wake_island(&mut self) {
        self.stepped = Instant::now();
        self.dirty(&[Kind::Island]);
        if !self.counting && (self.ui.timer.is_some() || self.ui.live() == Live::Call) {
            self.counting = true;
            let _ = self.handle.insert_source(Timer::immediate(), |_, _, sh| sh.count_on());
        }
    }

    /// Once each second while a timer or a call shows its time.
    fn count_on(&mut self) -> TimeoutAction {
        let now = Instant::now();
        if self.ui.timer.is_some_and(|t| t <= now) {
            self.ui.timer = None;
            self.flash(Flash::TimeUp);
            run("exec pw-play /usr/share/sounds/freedesktop/stereo/alarm-clock-elapsed.oga");
        }
        self.dirty(&[Kind::Island]);
        let next = match self.ui.timer {
            Some(t) => (t - now).subsec_nanos(),
            None if self.ui.live() == Live::Call => 1_000_000_000 - self.ui.since.elapsed().subsec_nanos(),
            None => {
                self.counting = false;
                return TimeoutAction::Drop;
            }
        };
        TimeoutAction::ToDuration(Duration::from_nanos(next.max(20_000_000) as u64))
    }

    /// Clock and battery. Returns when to look again.
    fn tick(&mut self) -> Instant {
        let (now, power) = (Now::get(), sys::battery());
        if power != self.ui.power {
            if let (Some((old, was)), Some((p, on))) = (self.ui.power, power) {
                let low = !on && [20, 10].iter().any(|l| old > *l && p <= *l);
                if on != was || low {
                    self.flash(Flash::Power(p, on));
                }
            }
            self.ui.power = power;
            self.dirty(&[Kind::Bar]);
            self.wake_island();
        }
        if now.minute != self.minute {
            self.minute = now.minute;
            self.night_light(now.hour);
            self.dirty(&[Kind::Bar, Kind::Clock, Kind::Calendar]);
            let _ = self.to.send(Do::Look);
        }
        sys::until_next_minute(&now).min(Instant::now() + Duration::from_secs(5))
    }

    fn message(&mut self, m: Msg) {
        match m {
            // A value being dragged is newer than the one just read.
            Msg::Status(s) if self.drag.is_none() => {
                let was = std::mem::replace(&mut self.ui.sys, s);
                if let Some(blue) = self.ui.reach.as_ref().map(|l| l.blue) {
                    let on = |s: &Status| if blue { s.bluetooth } else { s.wifi };
                    if on(&self.ui.sys) && !on(&was) {
                        self.look_around(blue);
                    }
                    self.show_reach();
                }
                // A phone makes it taller.
                self.settle_all(|p| p.kind == Kind::Centre);
                self.dirty(&[Kind::Bar, Kind::Centre]);
            }
            Msg::Status(_) => {}
            Msg::Reach(blue, rows, done) => {
                if let Some(l) = self.ui.reach.as_mut().filter(|l| l.blue == blue) {
                    l.rows = rows;
                    l.searched |= done;
                    self.show_reach();
                }
            }
            Msg::Joined(row, done) => {
                let _ = self.to.send(Do::Look);
                match (self.ui.reach.as_mut().filter(|l| l.busy.as_ref() == Some(&row.id)), done) {
                    (Some(l), done) => {
                        l.busy = None;
                        l.said = done.err().unwrap_or_default();
                        if !l.said.is_empty() && row.how == How::Password {
                            l.field = Some((row.id, String::new()));
                        }
                        self.show_reach();
                    }
                    (None, Err(why)) => self.message(tell(&format!("Not connected to {}", row.name), why)),
                    _ => {}
                }
            }
            Msg::Drag(d) => self.dragged(d),
            Msg::Desk => self.show_desk(),
            Msg::Media(m) => {
                self.ui.media = m;
                self.dirty(&[Kind::Centre]);
                self.wake_island();
            }
            Msg::Sound(s) => {
                let app = |s: &sys::Sound| s.call.as_ref().map(|c| c.0.clone());
                if app(&s) != app(&self.ui.sound) {
                    self.ui.since = Instant::now();
                }
                self.ui.sound = s;
                self.wake_island();
            }
            Msg::Weather(w) => {
                self.ui.weather = w;
                self.show_widgets();
                self.dirty(&[Kind::Weather]);
            }
            Msg::Note(n) => {
                if n.keep {
                    self.ui.news.retain(|o| o.id != n.id);
                    self.ui.news.insert(0, n.clone());
                    // Enough for a day; the app of the oldest hears that nobody looked.
                    for old in self.ui.news.drain(self.ui.news.len().min(50)..) {
                        let _ = self.to.send(Do::NoteClosed(old.id, false, None));
                    }
                    self.news_changed();
                }
                if !self.ui.quiet {
                    self.say(&format!("{}. {}. {}", n.app, n.title, n.body));
                    self.flash(Flash::Note(n));
                } else if !n.keep {
                    let _ = self.to.send(Do::NoteClosed(n.id, false, None));
                }
            }
            Msg::Offers(found) => {
                self.ui.looking = false;
                if self.ui.query.trim() == self.asked {
                    // Somebody who chose something below the apps keeps the same place in the list.
                    self.ui.offers = found;
                    self.ui.sel = self.ui.sel.map(|s| s.min(self.ui.picks().saturating_sub(1)));
                }
                self.ask_store();
                self.dirty(&[Kind::Start]);
            }
            Msg::NoteGone(id) => {
                self.ui.news.retain(|n| n.id != id);
                self.news_changed();
                if matches!(&self.ui.flash, Some((Flash::Note(n), _)) if n.id == id) {
                    self.unflash(false);
                }
            }
            Msg::Command(c) => {
                let (word, rest) = c.split_once(' ').unwrap_or((&c, ""));
                match word {
                    "start" => self.toggle(Kind::Start),
                    "centre" => self.act(Act::Centre, (0., 0.)),
                    "say" => {
                        self.said.clear();
                        self.say(rest);
                    }
                    "speak" => {
                        apps::save("screen-reader", &[if self.reader.is_some() { "off" } else { "on" }.to_owned()]);
                        self.screen_reader();
                    }
                    "news" => self.act(Act::News, (0., 0.)),
                    "volume-up" => self.volume(self.ui.sys.volume + 0.05),
                    "volume-down" => self.volume(self.ui.sys.volume - 0.05),
                    "mute" => {
                        self.act(Act::Mute, (0., 0.));
                        self.flash(Flash::Volume);
                    }
                    "bright-up" => self.bright(0.05),
                    "bright-down" => self.bright(-0.05),
                    "play" | "next" | "previous" => {
                        let method = if word == "play" { "PlayPause" } else if word == "next" { "Next" } else { "Previous" };
                        self.act(Act::Player(method), (0., 0.))
                    }
                    "screenshot" => self.act(Act::Screenshot, (0., 0.)),
                    "timer" => self.act(Act::Timer(rest.trim().parse().unwrap_or(0)), (0., 0.)),
                    "lock" => run(LOCK),
                    "menu" => self.act(Act::FableMenu, (0., 0.)),
                    // shortcut: goes back and forth between the last two windows, add a list to pick from when that is not enough.
                    "switch" => {
                        let mut order: Vec<(u64, u32)> = self.ui.wins.iter().map(|w| (w.last, w.key)).collect();
                        order.sort_unstable_by(|a, b| b.cmp(a));
                        if let Some((_, key)) = order.get(1).or(order.first()) {
                            self.focus(*key);
                        }
                    }
                    "wallpaper" => {
                        let file = apps::config().join("fable-os/wallpaper");
                        let _ = fs::create_dir_all(apps::config().join("fable-os"));
                        match fs::write(file, rest) {
                            Ok(()) => self.dirty(&[Kind::Wallpaper]),
                            Err(e) => eprintln!("fable-shell: cannot save the wallpaper: {e}"),
                        }
                    }
                    // Fable Settings changed one of the files.
                    "reload" => {
                        self.ui.quiet = apps::setting("focus") == "on";
                        self.ui.cell_size = apps::dock_size();
                        self.ui.accent = format!("#{:06x}", theme::current().accent);
                        self.ui.places = Ui::read_places(&apps::setting("widget-places"));
                        self.settle_all(|p| WIDGETS.contains(&p.kind));
                        self.night_light(Now::get().hour);
                        self.screen_reader();
                        let style = Style::load();
                        if style != self.ui.style {
                            // Another kind of glass needs another level, so the island is made anew.
                            self.ui.style = style;
                            self.panels.retain(|p| p.kind != Kind::Island);
                            if let Some(o) = self.main.clone() {
                                self.add(Kind::Island, &o);
                            }
                            self.wake_island();
                        }
                        self.resize_dock();
                        self.show_desk();
                        self.dirty(&[Kind::Centre, Kind::Wallpaper]);
                        self.show_widgets();
                        sys::look_at_weather();
                    }
                    "shot" => {
                        let name = rest.rsplit('/').next().unwrap_or(rest).to_owned();
                        self.flash(Flash::Note(Note { id: 0, app: String::new(), icon: rest.into(), title: "Screenshot saved".into(), body: name, actions: vec![], keep: false, time: String::new() }))
                    }
                    _ => eprintln!("fable-shell: unknown command {word}"),
                }
            }
        }
    }

    fn volume(&mut self, v: f32) {
        (self.ui.sys.volume, self.ui.sys.muted) = (v.clamp(0., 1.), false);
        let _ = self.to.send(Do::Volume(self.ui.sys.volume));
        self.dirty(&[Kind::Centre]);
        self.flash(Flash::Volume);
    }
    fn bright(&mut self, by: f32) {
        let Some(v) = self.ui.sys.bright else { return };
        let v = (v + by).clamp(0.02, 1.);
        self.ui.sys.bright = Some(v);
        let _ = self.to.send(Do::Bright(v));
        self.dirty(&[Kind::Centre]);
        self.flash(Flash::Bright);
    }

    fn focus(&self, key: u32) {
        let Some(c) = self.tops.iter().find(|t| t.key == key).and_then(|t| t.cosmic.as_ref()) else { return };
        if let (Some(m), Some(seat)) = (&self.manager, &self.seat) {
            m.unset_minimized(c);
            m.activate(c, seat);
        }
    }
    fn show_app(&self, id: &str) {
        if let Some(w) = self.ui.wins.iter().filter(|w| w.app == id).max_by_key(|w| w.last) {
            self.focus(w.key);
        }
    }

    /// `at` is where the click landed on the screen.
    fn act(&mut self, a: Act, at: (f32, f32)) {
        match a {
            Act::Nothing => {}
            Act::FableMenu => {
                if self.ui.open.contains(&Kind::Menu) {
                    return self.close();
                }
                let item = |s: &str, a| (s.to_owned(), a);
                self.menu(
                    (8., BAR + 4.),
                    vec![
                        item("About This Computer", Act::Run("exec fable-settings about")),
                        item("", Act::Nothing),
                        item("System Settings…", Act::Run("exec fable-settings")),
                        item("Wallpaper…", Act::Run("exec fable-settings appearance")),
                        item("Task Manager", Act::Run("exec fable-monitor")),
                        item("", Act::Nothing),
                        item("Lock Screen", Act::Run(LOCK)),
                        item("Sleep", Act::Run(SLEEP)),
                        item("Restart…", Act::Power("reboot")),
                        item("Shut Down…", Act::Power("poweroff")),
                        item("Log Out…", Act::Power("logout")),
                    ],
                )
            }
            Act::Start => self.toggle(Kind::Start),
            Act::Centre => {
                self.toggle(Kind::Centre);
                let _ = self.to.send(Do::Look);
            }
            Act::News => {
                self.ui.scroll = 0;
                self.toggle(Kind::News);
            }
            Act::ClearNews => {
                for n in std::mem::take(&mut self.ui.news) {
                    let _ = self.to.send(Do::NoteClosed(n.id, true, None));
                }
                self.close();
            }
            Act::Note(id, action) => {
                let shown = matches!(&self.ui.flash, Some((Flash::Note(n), _)) if n.id == id);
                let flash = if shown { self.ui.flash.take() } else { None };
                let note = self.ui.news.iter().find(|n| n.id == id).cloned().or(match flash {
                    Some((Flash::Note(n), _)) => Some(n),
                    _ => None,
                });
                if let Some(n) = note {
                    self.finish(n, &action);
                }
                if !action.is_empty() {
                    self.close();
                }
                self.wake_island();
            }
            Act::Island => {
                self.ui.big = !self.ui.big;
                self.wake_island();
            }
            Act::AllApps(all) => {
                (self.ui.all, self.ui.sel, self.ui.scroll) = (all, None, 0);
                self.dirty(&[Kind::Start]);
            }
            Act::Launch(id) => {
                self.close();
                self.ui.apps.launch(&id);
            }
            Act::Get(from, id) => {
                self.close();
                apps::open(&["fable-store", "show", &from, &id]);
            }
            Act::File(p) => {
                self.ui.picked = Some(p.clone());
                self.dirty(&[Kind::Desk]);
                if self.clicked.take().is_some_and(|(was, when)| was == p && when.elapsed() < Duration::from_millis(400)) {
                    return self.act(opening(&p), at);
                }
                self.clicked = Some((p, Instant::now()));
            }
            Act::New(what) => {
                let at = self.ui.menu_at;
                self.close();
                if !self.desk.is_dir() {
                    return self.message(tell("There is no desktop folder", "Make a folder with the name Desktop in your home folder first".into()));
                }
                let (stem, end) = if what == "folder" { ("New Folder", "") } else { ("New Text Document", ".txt") };
                let made = (1..).find_map(|n| {
                    let p = self.desk.join(if n == 1 { format!("{stem}{end}") } else { format!("{stem} {n}{end}") });
                    match if end.is_empty() { fs::create_dir(&p) } else { fs::File::create_new(&p).map(drop) } {
                        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => None,
                        r => Some(r.map(|_| p)),
                    }
                });
                match made {
                    Some(Ok(p)) => {
                        self.wishes.insert(p.file_name().unwrap_or_default().to_string_lossy().into(), (at.0 - DESK.0 / 2., at.1 - 33.));
                        self.show_desk();
                        self.act(Act::Rename(p), at);
                    }
                    Some(Err(e)) => self.message(tell(&format!("Could not make a {stem}"), e.to_string())),
                    None => {}
                }
            }
            Act::Rename(p) => {
                let Some(stem) = self.ui.desk.iter().find(|f| f.path == p).map(|f| f.split().0.to_owned()) else { return self.close() };
                self.ui.picked = Some(p.clone());
                self.ui.naming = Some((p, stem.clone(), true));
                self.here = self.main.clone();
                self.toggle(Kind::Name);
                self.dirty(&[Kind::Desk]);
                self.say(&format!("Name of {stem}. Type a new one and press Enter."));
            }
            Act::Formats(p) => {
                let items = convert::formats(std::slice::from_ref(&p)).into_iter().map(|f| (format!("Convert to {}", f.to_uppercase()), Act::Convert(p.clone(), f))).collect();
                self.menu(self.ui.menu_at, items);
            }
            Act::Convert(p, to) => {
                self.close();
                self.convert(p, to);
            }
            Act::Open(words) => {
                self.close();
                apps::open(&words.iter().map(String::as_str).collect::<Vec<_>>());
            }
            Act::Web => {
                let to = apps::web(&self.ui.query);
                self.close();
                apps::open(&["xdg-open", &to]);
            }
            Act::Task(id) => {
                let mine: Vec<&Win> = self.ui.wins.iter().filter(|w| w.app == id).collect();
                match mine.iter().find(|w| w.active && !w.minimised) {
                    None if mine.is_empty() => self.ui.apps.launch(&id),
                    None => self.show_app(&id),
                    // Several windows: each click brings the one that waited longest.
                    Some(_) if mine.len() > 1 => mine.iter().min_by_key(|w| w.last).map(|w| w.key).into_iter().for_each(|k| self.focus(k)),
                    Some(w) => {
                        if let (Some(m), Some(c)) = (&self.manager, self.tops.iter().find(|t| t.key == w.key).and_then(|t| t.cosmic.as_ref())) {
                            m.set_minimized(c);
                        }
                    }
                }
            }
            Act::Pin(dock, id) => {
                self.close();
                self.ui.apps.toggle(dock, &id);
                self.resize_dock();
            }
            Act::CloseApp(id) => {
                self.close();
                for w in self.ui.wins.iter().filter(|w| w.app == id) {
                    if let (Some(m), Some(c)) = (&self.manager, self.tops.iter().find(|t| t.key == w.key).and_then(|t| t.cosmic.as_ref())) {
                        m.close(c);
                    }
                }
            }
            Act::Run(cmd) => {
                self.close();
                run(cmd);
            }
            Act::Screenshot => {
                self.close();
                self.panels.retain(|p| p.leaving.is_none());
                // The panel needs a moment to leave the screen.
                let here = self.here.clone().or(self.main.clone());
                let on = here.as_ref().map_or(0, number);
                let name = here.and_then(|o| self.outputs.info(&o)?.name).unwrap_or_default();
                let mut wins: Vec<&Win> = self.ui.wins.iter().filter(|w| !w.minimised && w.at.2 > 0. && w.on == on).collect();
                wins.sort_unstable_by_key(|w| std::cmp::Reverse(w.last));
                let places: String = wins.iter().map(|w| format!(" {},{},{},{}", w.at.0, w.at.1, w.at.2, w.at.3)).collect();
                run(&format!("sleep .3; exec fable-shot '{name}'{places}"));
            }
            Act::Wifi => {
                self.ui.sys.wifi = !self.ui.sys.wifi;
                let _ = self.to.send(Do::Wifi(self.ui.sys.wifi));
                self.dirty(&[Kind::Centre, Kind::Bar]);
            }
            Act::Bluetooth => {
                self.ui.sys.bluetooth = !self.ui.sys.bluetooth;
                let _ = self.to.send(Do::Bluetooth(self.ui.sys.bluetooth));
                self.dirty(&[Kind::Centre]);
            }
            Act::Join(id) => {
                let Some(l) = self.ui.reach.as_mut().filter(|l| l.busy.is_none()) else { return };
                let Some(row) = l.rows.iter().find(|r| r.id == id).cloned() else { return };
                match row.how {
                    How::Work => self.act(Act::Run("exec fable-settings wifi"), at),
                    How::Password => {
                        l.field = Some((id, String::new()));
                        l.said.clear();
                        self.show_reach();
                    }
                    _ => self.join(row, String::new()),
                }
            }
            Act::Focus => {
                self.ui.quiet = !self.ui.quiet;
                apps::save("focus", &[if self.ui.quiet { "on" } else { "off" }.to_owned()]);
                self.dirty(&[Kind::Centre]);
            }
            Act::Mode(m) => {
                self.ui.sys.mode = m;
                let _ = self.to.send(Do::Mode(m));
                self.dirty(&[Kind::Centre]);
                self.flash(Flash::Mode(m));
            }
            Act::Mute => {
                self.ui.sys.muted = !self.ui.sys.muted;
                let _ = self.to.send(Do::Mute(self.ui.sys.muted));
                self.dirty(&[Kind::Centre]);
            }
            Act::Volume | Act::Bright => {
                let t = slider(&a);
                let v = ((at.0 - self.panels.iter().position(|p| p.kind == Kind::Centre).map_or(0., |i| self.place(i).0) - t.0) / t.2).clamp(0., 1.);
                if a == Act::Volume {
                    (self.ui.sys.volume, self.ui.sys.muted) = (v, false);
                    let _ = self.to.send(Do::Volume(v));
                } else if self.ui.sys.bright.is_some() {
                    self.ui.sys.bright = Some(v.max(0.02));
                    let _ = self.to.send(Do::Bright(v.max(0.02)));
                }
                self.drag = Some(a);
                self.dirty(&[Kind::Centre]);
            }
            Act::Player(method) => {
                if let Some(m) = &self.ui.media {
                    let _ = self.to.send(Do::Player(m.player.clone(), method));
                }
            }
            Act::Power(what) if self.ui.sure == Some(what) => {
                self.close();
                match what {
                    "logout" => self.exit = true,
                    "reboot" => run("exec systemctl reboot"),
                    _ => run("exec systemctl poweroff"),
                }
            }
            Act::Power(what) => {
                self.ui.sure = Some(what);
                self.dirty(&[Kind::Menu, Kind::Start]);
            }
            Act::NoteClicked => self.unflash(true),
            Act::Timer(0) => {
                self.ui.timer = None;
                self.wake_island();
            }
            Act::Timer(minutes) => {
                let more = Duration::from_secs(60 * minutes.min(24 * 60) as u64);
                self.ui.timer = Some(self.ui.timer.unwrap_or_else(Instant::now) + more);
                self.wake_island();
            }
        }
    }

    /// Right-click menus of the dock and the Start menu.
    fn context(&mut self, a: Act, at: (f32, f32)) {
        let (id, in_dock) = match a {
            Act::Task(id) => (id, true),
            Act::Launch(id) => (id, false),
            Act::File(p) => {
                self.ui.picked = Some(p.clone());
                self.dirty(&[Kind::Desk]);
                let with = |words: &[&str]| Act::Open(words.iter().map(|w| w.to_string()).chain([p.to_string_lossy().into()]).collect());
                let mut items = vec![("Open".into(), opening(&p)), ("Show in Files".into(), with(&["fable-files"])), (String::new(), Act::Nothing), ("Rename…".into(), Act::Rename(p.clone()))];
                if !convert::formats(std::slice::from_ref(&p)).is_empty() {
                    items.push(("Convert To…".into(), Act::Formats(p.clone())));
                }
                items.extend([(String::new(), Act::Nothing), ("Move to Trash".into(), with(&["gio", "trash", "--"]))]);
                return self.menu(at, items);
            }
            Act::Wifi | Act::Bluetooth => return self.open_reach(a == Act::Bluetooth),
            _ => return,
        };
        let known = self.ui.apps.get(&id).is_some();
        let mut items = vec![];
        if known {
            let has = |l: &[String]| l.contains(&id);
            items.push((if in_dock { "New Window" } else { "Open" }.into(), Act::Launch(id.clone())));
            items.push((if has(&self.ui.apps.dock) { "Remove from Dock" } else { "Keep in Dock" }.into(), Act::Pin(true, id.clone())));
            if !in_dock {
                items.push((if has(&self.ui.apps.start) { "Unpin from Start" } else { "Pin to Start" }.into(), Act::Pin(false, id.clone())));
            }
        }
        if in_dock && self.ui.wins.iter().any(|w| w.app == id) {
            items.push(("Close".into(), Act::CloseApp(id)));
        }
        self.menu(at, items);
    }

    fn resize_dock(&mut self) {
        self.settle_all(|p| p.kind == Kind::Dock);
        self.dirty(&[Kind::Dock, Kind::Bar]);
    }

    /// What a control is called, for the screen reader.
    fn name_of(&self, a: &Act) -> Option<String> {
        let on = |name: &str, on: bool| format!("{name}, {}", if on { "on" } else { "off" });
        Some(match a {
            Act::Task(id) | Act::Launch(id) => self.ui.apps.get(id).map(|a| a.name.clone())?,
            Act::Start => "Apps".into(),
            Act::File(p) => p.file_name()?.to_string_lossy().into(),
            Act::Get(_, id) => format!("{}, not installed. Opens Fable Store", self.ui.offers.iter().find(|o| o.id == *id)?.name),
            Act::Web => "Search the web".into(),
            Act::FableMenu => "Fable menu".into(),
            Act::Centre => "Control centre".into(),
            Act::News => "Date and notifications".into(),
            Act::Island => "Dynamic Island".into(),
            Act::Join(id) => {
                let r = self.ui.reach.as_ref()?.rows.iter().find(|r| r.id == *id)?;
                format!("{}, {}", r.name, if r.how == How::Password { "needs a password" } else { &r.note })
            }
            Act::Wifi => on("Wi-Fi", self.ui.sys.wifi),
            Act::Bluetooth => on("Bluetooth", self.ui.sys.bluetooth),
            Act::Focus => on("Focus", self.ui.quiet),
            Act::Mode(m) => m.name().into(),
            Act::Volume => format!("Volume, {} percent", (self.ui.sys.volume * 100.).round()),
            Act::Bright => format!("Brightness, {} percent", (self.ui.sys.bright? * 100.).round()),
            Act::Mute => on("Mute", self.ui.sys.muted),
            Act::Screenshot => "Screenshot".into(),
            Act::Player(p) => (*p).into(),
            Act::ClearNews => "Clear all".into(),
            _ => self.ui.menu.iter().find(|m| m.1 == *a).map(|m| m.0.clone())?,
        })
    }

    fn windows_changed(&mut self, ext: &ExtForeignToplevelHandleV1) {
        let (Some(t), Some(i)) = (self.tops.iter().find(|t| t.ext == *ext), self.toplevels.info(ext)) else { return };
        if self.ui.apps.of_window(&i.app_id).is_none() {
            self.ui.apps.scan();
        }
        let app = self.ui.apps.of_window(&i.app_id).map_or(i.app_id, |a| a.id.clone());
        if let Some(w) = self.ui.wins.iter_mut().find(|w| w.key == t.key) {
            (w.title, w.app) = (i.title, app);
        }
        self.resize_dock();
    }

    /// Moves every running animation on by the time that passed.
    fn step(&mut self) {
        let dt = self.stepped.elapsed().as_secs_f32().min(0.05);
        self.stepped = Instant::now();
        let over = self.panels.iter().any(|p| p.kind == Kind::Dock && p.ptr.is_some());
        let toward = |v: &mut f32, goal: f32, rate: f32| {
            let old = *v;
            *v += (goal - *v) * (1. - (-rate * dt).exp());
            if (*v - goal).abs() < 0.004 {
                *v = goal;
            }
            *v != old
        };
        if toward(&mut self.ui.near, over as u8 as f32, 30.) {
            self.dirty(&[Kind::Dock]);
        }
        let mut moved = false;
        for p in self.panels.iter_mut().filter(|p| p.kind == Kind::Dock) {
            let on = number(&p.output);
            let covered = p.ptr.is_none() && self.ui.wins.iter().any(|w| (w.covers || w.fullscreen) && !w.minimised && w.on == on);
            moved |= toward(&mut p.hidden, covered as u8 as f32, 14.);
        }
        if moved {
            self.resize_dock();
        }
        let loose = !self.ui.idle() as u8 as f32;
        if toward(&mut self.ui.lift, loose, 14.) {
            self.dirty(&[Kind::Island]);
        }
        let goal = self.ui.island_goal();
        let ui = &mut self.ui;
        let still = |v: f32, s: f32, g: f32| (v - g).abs() < 0.3 && s.abs() < 4.;
        if still(ui.size.0, ui.speed.0, goal.0) && still(ui.size.1, ui.speed.1, goal.1) {
            if ui.size != goal {
                (ui.size, ui.speed) = (goal, (0., 0.));
                self.dirty(&[Kind::Island]);
            }
            return;
        }
        // A spring, in small steps so it stays stable on slow frames.
        for _ in 0..4 {
            let dt = dt / 4.;
            let pull = |v: &mut f32, s: &mut f32, g: f32, max: f32| {
                *s += (320. * (g - *v) - 27. * *s) * dt;
                *v = (*v + *s * dt).clamp(20., max);
            };
            pull(&mut ui.size.0, &mut ui.speed.0, goal.0, ISLAND.0);
            pull(&mut ui.size.1, &mut ui.speed.1, goal.1, ISLAND.1 - 4.);
        }
        self.dirty(&[Kind::Island]);
    }

    fn flush(&mut self) {
        let mut due = vec![];
        for (i, p) in self.panels.iter_mut().enumerate().filter(|(_, p)| p.ready && p.dirty && p.leaving.is_none() && p.waiting.is_none_or(|w| w.elapsed() >= SLOW)) {
            p.dirty = false;
            due.push(i);
        }
        if due.is_empty() {
            return;
        }
        // What still moves marks itself dirty again and is drawn with the next frame.
        self.step();
        due.into_iter().for_each(|i| self.draw(i));
    }

    fn draw(&mut self, i: usize) {
        let p = &mut self.panels[i];
        let (w, h) = p.size;
        let (kind, k) = (p.kind, p.scale as u32);
        let mut shaded = false;
        let (ptr, hidden, on) = (p.ptr, p.hidden, number(&p.output));
        let mut scene = self.on_screen_of(i, |sh| sh.ui.scene(kind, (w as f32, h as f32), ptr));
        let p = &mut self.panels[i];
        let (pw, ph) = ((w * k) as i32, (h * k) as i32);
        let Ok((buffer, canvas)) = self.pool.create_buffer(pw, ph, pw * 4, wl_shm::Format::Argb8888) else {
            return eprintln!("fable-shell: no memory to draw {kind:?}");
        };
        p.hits = std::mem::take(&mut scene.hits);
        p.shown.get_or_insert_with(Instant::now);
        p.waiting = Some(Instant::now());
        let drawn = if kind == Kind::Island { format!("{} {:?}", scene.svg, scene.art) } else { String::new() };
        let same = kind == Kind::Island && p.still.as_ref().is_some_and(|s| s.0 == drawn && s.1.len() == canvas.len());
        if same {
            canvas.copy_from_slice(&p.still.as_ref().unwrap().1);
        } else {
            self.ui.paint.paint(&scene, canvas, w * k, h * k, k as f32);
            p.still = (kind == Kind::Island).then(|| (drawn, canvas.to_vec()));
        }
        for v in &scene.waves {
            draw::wave(canvas, w * k, h * k, k as f32, v, self.ui.started.elapsed().as_secs_f32());
        }
        // Every step makes the window manager bend the glass again, so it takes fewer than the screen could show.
        if !scene.waves.is_empty() && !self.ui.covered() && !self.waving {
            self.waving = true;
            let _ = self.handle.insert_source(Timer::from_duration(WAVE), |_, _, sh| {
                sh.waving = false;
                sh.dirty(&[Kind::Island]);
                TimeoutAction::Drop
            });
        }
        if same {
            let s = p.layer.wl_surface();
            for v in &scene.waves {
                let (x, y) = (v.at.0 as i32 - 3, v.at.1 as i32 - 3);
                s.damage_buffer(x * k as i32, y * k as i32, (v.at.2 as i32 + 7) * k as i32, (v.at.3 as i32 + 7) * k as i32);
            }
            s.frame(&self.qh, FrameCallbackData(s.clone()));
            if let Err(e) = buffer.attach_to(s) {
                eprintln!("fable-shell: {e}");
            }
            return p.layer.commit();
        }
        if kind == Kind::Wallpaper && Some(&p.output) == self.main.as_ref() {
            self.ui.light = light(canvas, (w * k) as usize, (h * k) as usize);
            shaded = true;
        }

        // The clear part, and how far it is from each edge of the panel.
        let (radius, top, side, below) = match kind {
            Kind::Bar => (0, 0, 0, 0),
            Kind::Dock => (21, DOCK_TOP as i32, DOCK_SIDE as i32, DOCK_GAP as i32),
            Kind::Start => (34, 0, 0, 0),
            Kind::Centre | Kind::News => (panels::PANE as i32, 0, 0, 0),
            Kind::Menu | Kind::Reach => (14, 0, 0, 0),
            Kind::Ring => (EDGE as i32, 0, 0, 0),
            Kind::Name => (12, 0, 0, 0),
            Kind::Island => (self.ui.island_corners().1 as i32, 0, 0, 0),
            _ => (28, 0, 0, 0),
        };
        let (gw, gh) = (w as i32 - 2 * side, h as i32 - top - below);
        if let (Some(g), Ok(r)) = (&p.glass, Region::new(&self.compositor)) {
            // The window manager counts from the corner of the glass, not of the panel.
            for q in &scene.panes {
                r.add(q.0 as i32, q.1 as i32, q.2 as i32, q.3 as i32);
            }
            if scene.panes.is_empty() {
                r.add(0, 0, gw, gh);
            }
            g.set_blur_region(Some(r.wl_region()));
        }
        if let Some(c) = &p.corners {
            let r = radius.min(gw.min(gh) / 2) as u32;
            c.set_padding(top, side, below, side);
            let upper = if kind == Kind::Island { r.min(self.ui.island_corners().0 as u32) } else { r };
            c.set_radius(upper, upper, r, r);
        }
        // Clicks beside the island and above the dock belong to what is underneath.
        let own = match kind {
            Kind::Island => Some(self.ui.island_rect()),
            Kind::Ring => Some(Rect(0., 0., 0., 0.)),
            Kind::Dock if hidden < 0.5 => Some(Rect(side as f32, top as f32, gw as f32, (gh + below) as f32)),
            _ => None,
        };
        let s = p.layer.wl_surface();
        match (own, Region::new(&self.compositor)) {
            (Some(o), Ok(r)) => {
                r.add(o.0 as i32, o.1 as i32, o.2 as i32, o.3 as i32);
                s.set_input_region(Some(r.wl_region()));
            }
            _ => s.set_input_region(None),
        }
        s.set_buffer_scale(k as i32);
        s.damage_buffer(0, 0, pw, ph);
        s.frame(&self.qh, FrameCallbackData(s.clone()));
        if let Err(e) = buffer.attach_to(s) {
            eprintln!("fable-shell: {e}");
        }
        p.layer.commit();
        if kind == Kind::Dock && let Some(m) = &self.manager {
            // A minimised window is poured into its own icon.
            for t in &mut self.tops {
                let app = self.ui.wins.iter().find(|w| w.key == t.key && w.on == on).map(|w| &w.app);
                let at = p.hits.iter().find(|h| matches!(&h.1, Act::Task(id) if Some(id) == app)).map(|h| h.0);
                let (Some(r), Some(c)) = (at, &t.cosmic) else { continue };
                let icon = [r.0 as i32 + 5, r.1 as i32 + 14, r.2 as i32 - 10, r.3 as i32 - 14 - DOCK_GAP as i32];
                if icon != t.icon {
                    t.icon = icon;
                    m.set_rectangle(c, s, icon[0], icon[1], icon[2], icon[3]);
                }
            }
        }

        if shaded {
            self.dirty(&[Kind::Bar, Kind::Calendar, Kind::Weather]);
        }
    }

    /// Looks for the typed words in Fable Store, one question at a time; the answer asks again when they changed meanwhile.
    fn ask_store(&mut self) {
        let words = self.ui.query.trim().to_owned();
        if words.chars().count() < 2 {
            self.asked.clear();
            return self.ui.offers.clear();
        }
        if self.ui.looking || words == self.asked {
            return;
        }
        (self.ui.looking, self.asked) = (true, words.clone());
        let tx = self.tx.clone();
        std::thread::spawn(move || tx.send(Msg::Offers(apps::offers(&words))));
    }

    fn key(&mut self, e: KeyEvent) {
        if let Some((_, text, fresh)) = self.ui.naming.as_mut().filter(|_| self.ui.open.contains(&Kind::Name)) {
            match e.keysym {
                Keysym::Escape => {
                    self.ui.naming = None;
                    return self.close();
                }
                Keysym::Return | Keysym::KP_Enter => return self.close(),
                Keysym::BackSpace if !*fresh => drop(text.pop()),
                Keysym::BackSpace => text.clear(),
                _ => {
                    let Some(t) = e.utf8.filter(|t| !t.is_empty() && !t.chars().any(char::is_control)) else { return };
                    if *fresh {
                        text.clear();
                    }
                    if text.len() < 200 {
                        *text += &t;
                    }
                }
            }
            *fresh = false;
            return self.dirty(&[Kind::Name]);
        }
        if let Some(l) = &mut self.ui.reach {
            match (e.keysym, &mut l.field) {
                (Keysym::Escape, Some(_)) => l.field = None,
                (Keysym::Escape, None) => return self.close_reach(),
                (Keysym::Return | Keysym::KP_Enter, Some((id, typed))) => {
                    let (id, typed) = (id.clone(), std::mem::take(typed));
                    let Some(row) = l.rows.iter().find(|r| r.id == id).cloned() else { return };
                    return self.join(row, typed);
                }
                (Keysym::BackSpace, Some((_, typed))) => drop(typed.pop()),
                (_, Some((_, typed))) => {
                    let Some(t) = e.utf8.filter(|t| !t.is_empty() && !t.chars().any(char::is_control)) else { return };
                    if typed.len() < 63 {
                        *typed += &t;
                    }
                }
                _ => return,
            }
            return self.show_reach();
        }
        if e.keysym == Keysym::Escape && (self.ui.query.is_empty() || !self.ui.open.contains(&Kind::Start)) {
            return self.close();
        }
        if !self.ui.open.contains(&Kind::Start) {
            return;
        }
        let (cols, n) = (self.ui.columns(), self.ui.picks());
        let last = n.saturating_sub(1);
        let sel = self.ui.sel;
        match e.keysym {
            Keysym::Escape => {
                self.ui.query.clear();
                self.ui.sel = None;
            }
            Keysym::Return | Keysym::KP_Enter => {
                let pick = sel.or((!self.ui.query.is_empty()).then_some(0));
                if let Some((_, act)) = pick.and_then(|i| self.ui.picked(i)) {
                    return self.act(act, (0., 0.));
                }
            }
            Keysym::Right | Keysym::Tab => self.ui.sel = Some(sel.map_or(0, |s| s + 1).min(last)),
            Keysym::Left | Keysym::ISO_Left_Tab => self.ui.sel = Some(sel.unwrap_or(0).saturating_sub(1)),
            Keysym::Down => self.ui.sel = Some(sel.map_or(0, |s| self.ui.step(s, true))),
            Keysym::Up => self.ui.sel = Some(sel.map_or(0, |s| self.ui.step(s, false))),
            Keysym::BackSpace => {
                self.ui.query.pop();
                (self.ui.sel, self.ui.scroll) = (None, 0);
            }
            _ => {
                let Some(t) = e.utf8.filter(|t| !t.chars().any(char::is_control)) else { return };
                if self.ui.query.len() < 100 {
                    self.ui.query += &t;
                }
                (self.ui.sel, self.ui.scroll) = ((!self.ui.query.is_empty()).then_some(0), 0);
            }
        }
        self.ask_store();
        if n == 0 {
            self.ui.sel = None;
        }
        if let (Some(s), true) = (self.ui.sel.filter(|s| *s < self.ui.shown().len()), self.ui.all || !self.ui.query.is_empty()) {
            let (row, rows) = (s / cols, self.ui.rows());
            self.ui.scroll = self.ui.scroll.clamp((row + 1).saturating_sub(rows), row);
        }
        if let Some(name) = self.ui.sel.and_then(|s| self.ui.picked(s)).map(|p| p.0) {
            self.say(&name);
        }
        self.dirty(&[Kind::Start]);
    }
}

/// Whether an hour is between two others, also across midnight.
fn is_night(hour: u32, from: u32, to: u32) -> bool {
    if from <= to { (from..to).contains(&hour) } else { hour >= from || hour < to }
}

/// What a double click on the desktop does.
fn opening(p: &std::path::Path) -> Act {
    let path = p.to_string_lossy().into_owned();
    Act::Open(if p.is_dir() { vec!["fable-files".into(), path] } else { vec!["gio".into(), "open".into(), path] })
}

/// A message of the desktop.
fn tell(title: &str, body: String) -> Msg {
    Msg::Note(Note { id: 0, app: "Desktop".into(), icon: "fable-files".into(), title: title.into(), body, actions: vec![], keep: false, time: String::new() })
}

/// The right-click menu of the desktop.
fn desktop() -> Vec<(String, Act)> {
    [
        ("New Folder", Act::New("folder")),
        ("New Text Document", Act::New("text")),
        ("New Sticky Note", Act::Run("exec fable-notes --stickies")),
        ("", Act::Nothing),
        ("Open Files", Act::Run("exec fable-files")),
        ("Open Desktop Folder", Act::Run(r#"exec fable-files "$(xdg-user-dir DESKTOP)""#)),
        ("Open Trident", Act::Run("exec trident")),
        ("", Act::Nothing),
        ("Change Wallpaper…", Act::Run("exec fable-settings appearance")),
        ("Display Settings…", Act::Run("exec fable-settings display")),
        ("System Settings…", Act::Run("exec fable-settings")),
    ]
    .map(|(name, act)| (name.to_owned(), act))
    .into()
}

/// Average brightness of the wallpaper in 32 by 18 fields.
fn light(px: &[u8], w: usize, h: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(32 * 18);
    for y in 0..18 {
        for x in 0..32 {
            let (mut sum, mut n) = (0f32, 0f32);
            for py in (y * h / 18..(y + 1) * h / 18).step_by(4) {
                for p in (x * w / 32..(x + 1) * w / 32).step_by(4) {
                    let c = &px[(py * w + p) * 4..];
                    sum += 0.114 * c[0] as f32 + 0.587 * c[1] as f32 + 0.299 * c[2] as f32;
                    n += 255.;
                }
            }
            out.push(sum / n.max(1.));
        }
    }
    out
}

impl PointerHandler for Shell {
    fn pointer_frame(&mut self, conn: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for e in events {
            let Some(i) = self.panels.iter().position(|p| *p.layer.wl_surface() == e.surface) else { continue };
            let kind = self.panels[i].kind;
            let pos = (e.position.0 as f32, e.position.1 as f32);
            let origin = self.place(i);
            if matches!(e.kind, PointerEventKind::Enter { .. }) {
                self.here = Some(self.panels[i].output.clone());
            }
            let at = (origin.0 + pos.0, if kind == Kind::Outside { BAR } else { origin.1 } + pos.1);
            // These look the same wherever the mouse is. A large wallpaper takes a quarter of a second to draw,
            // and the dock the mouse is heading for would have to wait for it.
            let still = matches!(kind, Kind::Wallpaper | Kind::Desk | Kind::Outside) || WIDGETS.contains(&kind);
            match e.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    if matches!(e.kind, PointerEventKind::Enter { .. }) {
                        if let Some(p) = &self.pointer {
                            let _ = p.set_cursor(conn, CursorIcon::Default);
                        }
                        // The first frame already moves.
                        self.stepped = Instant::now() - Duration::from_millis(16);
                    }
                    // While a button is down, the window manager counts from where the widget was at the start.
                    if let Some((_, from)) = self.carry.filter(|c| c.0 == kind) {
                        self.ui.places.retain(|p| p.0 != kind);
                        self.ui.places.push((kind, (from.0 + pos.0, from.1 + pos.1)));
                        self.settle(i);
                        continue;
                    }
                    if let Some(r) = &mut self.ui.ring {
                        r.mouse = at;
                        // Past the ring it is an ordinary drag.
                        if r.over(self.ui.screen) == Over::Outside
                            && let Some(r) = self.close_ring()
                        {
                            self.lift(i, r.file);
                        }
                        self.dirty(&[Kind::Ring]);
                        continue;
                    }
                    if let Some((path, ..)) = self.held.take_if(|h| (pos.0 - h.1.0).hypot(pos.1 - h.1.1) > 8.) {
                        self.lift(i, path);
                    }
                    let p = &mut self.panels[i];
                    let hover = |q: Option<(f32, f32)>| q.and_then(|q| p.hits.iter().position(|h| h.0.has(q)));
                    // Only the dock follows the mouse; the rest changes when another button is under it.
                    let changed = hover(p.ptr) != hover(Some(pos));
                    let under = p.hits.iter().find(|h| h.0.has(pos)).map(|h| h.1.clone()).filter(|_| changed);
                    p.ptr = Some(pos);
                    p.dirty |= !still && changed || kind == Kind::Dock;
                    if let Some(name) = under.and_then(|a| self.name_of(&a)) {
                        self.say(&name);
                    }
                    if let Some(a) = self.drag.clone() {
                        self.act(a, at);
                    }
                }
                PointerEventKind::Leave { .. } => {
                    if self.ui.ring.is_some() {
                        self.close_ring();
                    }
                    let p = &mut self.panels[i];
                    p.ptr = None;
                    p.dirty |= !still;
                    self.stepped = Instant::now();
                    if kind == Kind::Island {
                        self.ui.big = false;
                    }
                }
                PointerEventKind::Press { button, .. } => {
                    let hit = self.panels[i].hits.iter().find(|h| h.0.has(pos)).map(|h| h.1.clone());
                    if self.ui.picked.take().is_some() {
                        self.dirty(&[Kind::Desk]);
                    }
                    if let (0x110, Some(Act::File(p))) = (button, &hit) {
                        let (now, p) = (Instant::now(), p.clone());
                        self.held = Some((p.clone(), pos, now));
                        let _ = self.handle.insert_source(Timer::from_duration(HOLD), move |_, _, sh| {
                            if sh.held.as_ref().is_some_and(|h| h.2 == now) {
                                sh.open_ring(p.clone(), at);
                            }
                            TimeoutAction::Drop
                        });
                    }
                    if kind == Kind::Centre && self.ui.reach.is_some() {
                        self.close_reach();
                        if button == 0x110 {
                            continue;
                        }
                    }
                    match (button, hit) {
                        _ if matches!(kind, Kind::Outside | Kind::News) && self.opening() => {}
                        _ if kind == Kind::Outside => self.close(),
                        (0x110, _) if WIDGETS.contains(&kind) => {
                            self.carry = Some((kind, (origin.0 - pos.0, origin.1 - pos.1)));
                            if let Some(p) = &self.pointer {
                                let _ = p.set_cursor(conn, CursorIcon::Grabbing);
                            }
                        }
                        (_, None) if kind == Kind::News => self.close(),
                        (0x110, Some(a)) => self.act(a, at),
                        (0x111, Some(a)) => self.context(a, at),
                        (0x111, None) if matches!(kind, Kind::Wallpaper | Kind::Desk) || WIDGETS.contains(&kind) => self.menu(at, desktop()),
                        // The middle button opens another window.
                        (0x112, Some(Act::Task(id))) => self.ui.apps.launch(&id),
                        _ => {}
                    }
                }
                PointerEventKind::Release { .. } => {
                    self.drag = None;
                    self.held = None;
                    if let Some(r) = self.ui.ring.is_some().then(|| self.close_ring()).flatten()
                        && let Over::Part(n) = r.over(self.ui.screen)
                    {
                        self.convert(r.file, r.formats[n]);
                    }
                    if self.carry.take().is_some() {
                        // As it is on the screen, not beside it.
                        let r = self.ui.widget_rect(kind);
                        self.ui.places.iter_mut().filter(|p| p.0 == kind).for_each(|p| p.1 = (r.0, r.1));
                        let lines: Vec<String> = self.ui.places.iter().map(|(k, (x, y))| format!("{k:?} {x:.0} {y:.0}")).collect();
                        apps::save("widget-places", &lines);
                        // Its words may need another colour here.
                        self.dirty(&[kind]);
                        if let Some(p) = &self.pointer {
                            let _ = p.set_cursor(conn, CursorIcon::Default);
                        }
                    }
                }
                PointerEventKind::Axis { vertical, .. } if matches!(kind, Kind::Start | Kind::News) => {
                    self.scrolled += vertical.absolute;
                    let rows = (self.scrolled / 15.).trunc();
                    if rows != 0. {
                        self.scrolled = 0.;
                        self.ui.scroll = self.ui.scroll.saturating_add_signed(rows.signum() as isize);
                        self.ui.sel = None;
                        self.dirty(&[kind]);
                    }
                }
                _ => {}
            }
        }
    }
}

impl KeyboardHandler for Shell {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &WlSurface, _: u32, _: &[u32], _: &[Keysym]) {}
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &WlSurface, _: u32) {}
    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, e: KeyEvent) {
        self.key(e)
    }
    fn repeat_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, e: KeyEvent) {
        self.key(e)
    }
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: Modifiers, _: RawModifiers, _: u32) {}
}

impl SeatHandler for Shell {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, c: Capability) {
        if c == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self.seats.get_keyboard_with_repeat(qh, &seat, None, self.handle.clone(), Box::new(|sh, _, e| sh.key(e))).ok();
        }
        if c == Capability::Pointer && self.pointer.is_none() {
            let surface = self.compositor.create_surface(qh);
            self.pointer = self.seats.get_pointer_with_theme::<_, ()>(qh, &seat, self.shm.wl_shm(), surface, ThemeSpec::default()).ok();
        }
        self.seat = Some(seat);
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, c: Capability) {
        match c {
            Capability::Keyboard => drop(self.keyboard.take().map(|k| k.release())),
            Capability::Pointer => drop(self.pointer.take()),
            _ => {}
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl ForeignToplevelListHandler for Shell {
    fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelList {
        &mut self.toplevels
    }
    fn new_toplevel(&mut self, _: &Connection, qh: &QueueHandle<Self>, ext: ExtForeignToplevelHandleV1) {
        self.count += 1;
        let key = self.count as u32;
        let cosmic = self.info.as_ref().map(|i| i.get_cosmic_toplevel(&ext, qh, Key(key)));
        self.tops.push(Top { key, ext: ext.clone(), cosmic, icon: [0; 4] });
        self.ui.wins.push(Win { key, app: String::new(), title: String::new(), active: false, minimised: false, covers: false, fullscreen: false, last: self.count, at: Rect(0., 0., 0., 0.), on: 0 });
        self.windows_changed(&ext);
    }
    fn update_toplevel(&mut self, _: &Connection, _: &QueueHandle<Self>, ext: ExtForeignToplevelHandleV1) {
        self.windows_changed(&ext);
    }
    fn toplevel_closed(&mut self, _: &Connection, _: &QueueHandle<Self>, ext: ExtForeignToplevelHandleV1) {
        if let Some(i) = self.tops.iter().position(|t| t.ext == ext) {
            let t = self.tops.remove(i);
            self.ui.wins.retain(|w| w.key != t.key);
            t.cosmic.iter().for_each(|c| c.destroy());
        }
        self.stepped = Instant::now();
        self.resize_dock();
    }
}

impl LayerShellHandler for Shell {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        self.panels.retain(|p| p.layer != *layer);
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface, c: LayerSurfaceConfigure, _: u32) {
        let Some(p) = self.panels.iter_mut().find(|p| p.layer == *layer) else { return };
        if c.new_size.0 > 0 && c.new_size.1 > 0 {
            p.dirty |= p.size != c.new_size;
            (p.size, p.ready) = (c.new_size, true);
        }
    }
}

impl CompositorHandler for Shell {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, s: &WlSurface, scale: i32) {
        if let Some(p) = self.panels.iter_mut().find(|p| p.layer.wl_surface() == s) {
            p.dirty |= p.scale != scale;
            p.scale = scale;
        }
    }
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, s: &WlSurface, _: u32) {
        if let Some(p) = self.panels.iter_mut().find(|p| p.layer.wl_surface() == s) {
            p.waiting = None;
        }
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for Shell {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        for k in [Kind::Wallpaper, Kind::Bar, Kind::Dock] {
            self.add(k, &output);
        }
        if self.main.is_none() {
            self.take_screen(output);
        }
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        let size = self.outputs.info(&output).and_then(|i| i.logical_size).map(|(w, h)| (w as f32, h as f32));
        let Some(size) = size else { return };
        if self.main.as_ref() == Some(&output) && size != self.ui.screen {
            self.ui.screen = size;
            self.close();
        }
        self.panels.iter_mut().filter(|p| p.output == output).for_each(|p| p.dirty = true);
        self.settle_all(|p| p.output == output);
    }
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        if !self.ui.open.is_empty() {
            self.close();
        }
        self.panels.retain(|p| p.output != output);
        self.here = self.here.take().filter(|h| *h != output);
        if self.main.as_ref() == Some(&output) {
            self.main = None;
            if let Some(next) = self.outputs.outputs().find(|o| *o != output) {
                self.take_screen(next);
            }
        }
    }
}

impl ShmHandler for Shell {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}
impl ProvidesRegistryState for Shell {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}
delegate_registry!(Shell);
delegate_dispatch2!(Shell);

#[cfg(test)]
mod tests {
    #[test]
    fn night_crosses_midnight() {
        let on = |h| super::is_night(h, 20, 6);
        assert_eq!([19, 20, 23, 0, 5, 6].map(on), [false, true, true, true, true, false]);
        assert!((0..24).all(|h| super::is_night(h, 0, 24)));
    }
}
