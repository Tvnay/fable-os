//! Music and videos. The libmpv of mpv decodes and draws, with the graphics chip where it can; the window and the controls are ours.
#[path = "../kit.rs"]
#[macro_use]
mod kit;
window!("play");
use slint::{ComponentHandle, GraphicsAPI, Model, ModelRc, RenderingState, SharedString, VecModel};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ffi::{CStr, CString, c_char, c_int, c_void},
    path::PathBuf,
    ptr,
    rc::Rc,
    time::{Duration, Instant},
};
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

type Ptr = *mut c_void;
/// `mpv_render_param` of mpv/render.h
#[repr(C)]
struct Param(c_int, Ptr);
/// `mpv_opengl_init_params` of mpv/render_gl.h
#[repr(C)]
struct Gl(extern "C" fn(Ptr, *const c_char) -> Ptr, Ptr);
/// `mpv_event` of mpv/client.h
#[repr(C)]
struct Event { id: c_int, error: c_int, user: u64, data: Ptr }
#[link(name = "mpv")]
unsafe extern "C" {
    fn mpv_create() -> Ptr;
    fn mpv_initialize(h: Ptr) -> c_int;
    fn mpv_terminate_destroy(h: Ptr);
    fn mpv_set_option_string(h: Ptr, name: *const c_char, to: *const c_char) -> c_int;
    fn mpv_set_property_string(h: Ptr, name: *const c_char, to: *const c_char) -> c_int;
    fn mpv_get_property_string(h: Ptr, name: *const c_char) -> *mut c_char;
    fn mpv_free(p: Ptr);
    fn mpv_command(h: Ptr, words: *const *const c_char) -> c_int;
    fn mpv_error_string(e: c_int) -> *const c_char;
    fn mpv_wait_event(h: Ptr, seconds: f64) -> *const Event;
    fn mpv_render_context_create(out: *mut Ptr, h: Ptr, p: *mut Param) -> c_int;
    fn mpv_render_context_set_update_callback(c: Ptr, f: extern "C" fn(Ptr), user: Ptr);
    fn mpv_render_context_render(c: Ptr, p: *mut Param) -> c_int;
    fn mpv_render_context_free(c: Ptr);
}

fn text(s: &str) -> CString { CString::new(s.replace('\0', "")).unwrap_or_default() }
#[derive(Clone, Copy)]
struct Mpv(Ptr);
// Its own documentation: every function may be called from every thread.
unsafe impl Send for Mpv {}
unsafe impl Sync for Mpv {}
impl Mpv {
    fn new(options: &[(&str, &str)]) -> Result<Self, String> {
        let h = unsafe { mpv_create() };
        if h.is_null() { return Err("libmpv does not start".into()) }
        for (n, v) in options { if unsafe { mpv_set_option_string(h, text(n).as_ptr(), text(v).as_ptr()) } < 0 { eprintln!("fable-play: this libmpv does not know {n}={v}") } }
        match unsafe { mpv_initialize(h) } { e if e < 0 => Err(why(e)), _ => Ok(Self(h)) }
    }
    fn get(&self, name: &str) -> String {
        let p = unsafe { mpv_get_property_string(self.0, text(name).as_ptr()) };
        if p.is_null() { return String::new() }
        let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
        unsafe { mpv_free(p.cast()) };
        s
    }
    fn number(&self, name: &str) -> f64 { self.get(name).parse().unwrap_or(0.) }
    fn set(&self, name: &str, to: &str) { unsafe { mpv_set_property_string(self.0, text(name).as_ptr(), text(to).as_ptr()); } }
    fn run(&self, words: &[&str]) {
        let words: Vec<CString> = words.iter().map(|w| text(w)).collect();
        let mut p: Vec<*const c_char> = words.iter().map(|w| w.as_ptr()).collect();
        p.push(ptr::null());
        unsafe { mpv_command(self.0, p.as_ptr()); }
    }
    fn playing(&self) -> bool { self.get("pause") == "no" && self.get("eof-reached") != "yes" && self.get("idle-active") != "yes" }
    fn pause(&self) {
        // At the end there is nothing left to go on with, so it starts again.
        if self.get("eof-reached") == "yes" { self.run(&["seek", "0", "absolute"]); self.set("pause", "no") } else { self.run(&["cycle", "pause"]) }
    }
    /// Like every player: the start of this one first, then the one before.
    fn previous(&self) { if self.number("time-pos") > 3. || self.number("playlist-pos") < 1. { self.run(&["seek", "0", "absolute"]) } else { self.run(&["playlist-prev"]) } }
    fn title(&self) -> String { Some(self.get("metadata/by-key/title")).filter(|t| !t.is_empty()).unwrap_or_else(|| self.get("media-title")) }
    /// A picture that moves, not the cover of a song.
    fn film(&self) -> bool { !self.get("dwidth").is_empty() && self.get("current-tracks/video/albumart") != "yes" }
}
fn why(e: c_int) -> String { unsafe { CStr::from_ptr(mpv_error_string(e)) }.to_string_lossy().into_owned() }

/// 3725 is "1:02:05"
fn clock(s: f64) -> String {
    let s = s.max(0.) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

// ---- Picture

extern "C" fn find(user: Ptr, name: *const c_char) -> Ptr {
    let f = unsafe { &*(user as *const &dyn Fn(&CStr) -> *const c_void) };
    f(unsafe { CStr::from_ptr(name) }) as Ptr
}
extern "C" fn fresh(user: Ptr) {
    let w = unsafe { &*(user as *const slint::Weak<App>) };
    let _ = w.upgrade_in_event_loop(|ui| ui.window().request_redraw());
}
fn wayland(ui: &App) -> Option<(Ptr, Ptr)> {
    use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle::Wayland as D, RawWindowHandle::Wayland as W};
    let h = ui.window().window_handle();
    match (h.display_handle().ok()?.as_raw(), h.window_handle().ok()?.as_raw()) { (D(d), W(w)) => Some((d.display.as_ptr(), w.surface.as_ptr())), _ => None }
}
fn start_drawing(ui: &App, mpv: Mpv, api: &GraphicsAPI) -> Result<Ptr, String> {
    let GraphicsAPI::NativeOpenGL { get_proc_address } = api else { return Err("videos need OpenGL".into()) };
    let mut gl = Gl(find, get_proc_address as *const &dyn Fn(&CStr) -> *const c_void as Ptr);
    let mut p = vec![Param(1, c"opengl".as_ptr() as Ptr), Param(2, &raw mut gl as Ptr)];
    // Lets the graphics chip decode straight into the picture.
    if let Some((display, _)) = wayland(ui) { p.push(Param(9, display)) }
    p.push(Param(0, ptr::null_mut()));
    let mut c = ptr::null_mut();
    match unsafe { mpv_render_context_create(&mut c, mpv.0, p.as_mut_ptr()) } { e if e < 0 => return Err(why(e)), _ => () }
    // Lives as long as the program: mpv may still call while it stops.
    let w = Box::into_raw(Box::new(ui.as_weak()));
    unsafe { mpv_render_context_set_update_callback(c, fresh, w.cast()) };
    Ok(c)
}

// ---- The screen stays on during a film

mod awake {
    use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, backend::{Backend, ObjectId}, globals::{GlobalListContents, registry_queue_init}, protocol::{wl_registry::{self, WlRegistry}, wl_surface::WlSurface}};
    use wayland_protocols::wp::idle_inhibit::zv1::client::{zwp_idle_inhibit_manager_v1::{self as m, ZwpIdleInhibitManagerV1 as Manager}, zwp_idle_inhibitor_v1::{self as i, ZwpIdleInhibitorV1 as Inhibitor}};
    struct Nothing;
    impl Dispatch<WlRegistry, GlobalListContents> for Nothing { fn event(_: &mut Self, _: &WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {} }
    impl Dispatch<Manager, ()> for Nothing { fn event(_: &mut Self, _: &Manager, _: m::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {} }
    impl Dispatch<Inhibitor, ()> for Nothing { fn event(_: &mut Self, _: &Inhibitor, _: i::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {} }
    pub struct Awake { c: Connection, qh: QueueHandle<Nothing>, manager: Manager, surface: WlSurface, on: Option<Inhibitor> }
    impl Awake {
        /// `display` and `surface` belong to the window, which has to outlive this.
        pub fn new(display: super::Ptr, surface: super::Ptr) -> Option<Self> {
            let c = Connection::from_backend(unsafe { Backend::from_foreign_display(display.cast()) });
            let (globals, queue) = registry_queue_init::<Nothing>(&c).ok()?;
            let qh = queue.handle();
            let manager = globals.bind(&qh, 1..=1, ()).ok()?;
            let surface = WlSurface::from_id(&c, unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.cast()) }.ok()?).ok()?;
            Some(Self { c, qh, manager, surface, on: None })
        }
        pub fn set(&mut self, on: bool) {
            if on == self.on.is_some() { return }
            match self.on.take() { Some(i) => i.destroy(), None => self.on = Some(self.manager.create_inhibitor(&self.surface, &self.qh, ())) }
            let _ = self.c.flush();
        }
    }
}

// ---- What the Dynamic Island and the media keys use (MPRIS)

const PATH: &str = "/org/mpris/MediaPlayer2";
struct Root(slint::Weak<App>);
#[zbus::interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    fn raise(&self) {}
    fn quit(&self) { let _ = self.0.upgrade_in_event_loop(|ui| ui.invoke_do("quit".into())); }
    #[zbus(property)] fn can_quit(&self) -> bool { true }
    #[zbus(property)] fn can_raise(&self) -> bool { false }
    #[zbus(property)] fn has_track_list(&self) -> bool { false }
    #[zbus(property)] fn identity(&self) -> &str { "Fable Player" }
    #[zbus(property)] fn desktop_entry(&self) -> &str { "fable-play" }
    #[zbus(property)] fn supported_uri_schemes(&self) -> Vec<&str> { vec!["file"] }
    #[zbus(property)] fn supported_mime_types(&self) -> Vec<&str> { vec![] }
}
struct Player(Mpv);
#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    fn play(&self) { if !self.0.playing() { self.0.pause() } }
    fn pause(&self) { self.0.set("pause", "yes") }
    fn play_pause(&self) { self.0.pause() }
    fn stop(&self) { self.0.set("pause", "yes") }
    fn next(&self) { self.0.run(&["playlist-next"]) }
    fn previous(&self) { self.0.previous() }
    fn seek(&self, by: i64) { self.0.run(&["seek", &(by as f64 / 1e6).to_string()]) }
    fn set_position(&self, _track: ObjectPath<'_>, to: i64) { self.0.run(&["seek", &(to as f64 / 1e6).to_string(), "absolute"]) }
    fn open_uri(&self, uri: &str) { if uri.starts_with("file:///") { self.0.run(&["loadfile", uri]) } }
    #[zbus(property)] fn playback_status(&self) -> &str { status(self.0) }
    #[zbus(property)] fn metadata(&self) -> HashMap<String, OwnedValue> { metadata(self.0) }
    #[zbus(property)] fn position(&self) -> i64 { (self.0.number("time-pos") * 1e6) as i64 }
    #[zbus(property)] fn volume(&self) -> f64 { self.0.number("volume") / 100. }
    #[zbus(property)] fn set_volume(&self, v: f64) { self.0.set("volume", &(v.clamp(0., 1.) * 100.).to_string()) }
    #[zbus(property)] fn rate(&self) -> f64 { 1. }
    #[zbus(property)] fn minimum_rate(&self) -> f64 { 1. }
    #[zbus(property)] fn maximum_rate(&self) -> f64 { 1. }
    #[zbus(property)] fn can_go_next(&self) -> bool { self.0.number("playlist-pos") + 1. < self.0.number("playlist-count") }
    #[zbus(property)] fn can_go_previous(&self) -> bool { true }
    #[zbus(property)] fn can_play(&self) -> bool { true }
    #[zbus(property)] fn can_pause(&self) -> bool { true }
    #[zbus(property)] fn can_seek(&self) -> bool { true }
    #[zbus(property)] fn can_control(&self) -> bool { true }
}
fn status(m: Mpv) -> &'static str { if m.playing() { "Playing" } else if m.get("idle-active") == "yes" { "Stopped" } else { "Paused" } }
fn metadata(m: Mpv) -> HashMap<String, OwnedValue> {
    let at = m.number("playlist-pos").max(0.) as u64;
    let mut l: Vec<(&str, Value)> = vec![
        ("mpris:trackid", ObjectPath::try_from(format!("/org/fable/play/{at}")).unwrap().into()),
        ("mpris:length", ((m.number("duration") * 1e6) as i64).into()),
        ("xesam:title", m.title().into()),
        ("xesam:artist", vec![m.get("metadata/by-key/artist")].into()),
        ("xesam:album", m.get("metadata/by-key/album").into()),
    ];
    let cover = covers().join(format!("{at}.jpg"));
    if cover.exists() { l.push(("mpris:artUrl", format!("file://{}", cover.display()).into())) }
    l.into_iter().filter_map(|(k, v)| Some((k.to_owned(), OwnedValue::try_from(v).ok()?))).collect()
}
/// The covers of this program's songs, for as long as it runs.
fn covers() -> PathBuf { PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or("/tmp".into())).join(format!("fable-play-{}", std::process::id())) }
fn tell(ui: &App, mpv: Mpv) -> zbus::Result<zbus::blocking::Connection> {
    zbus::blocking::connection::Builder::session()?.serve_at(PATH, Root(ui.as_weak()))?.serve_at(PATH, Player(mpv))?.name(format!("org.mpris.MediaPlayer2.fable_play.instance{}", std::process::id()))?.build()
}

fn main() -> Result<(), slint::PlatformError> {
    let ui = App::new()?;
    slint::set_xdg_app_id("fable-play")?;
    colours(&ui);
    let config = kit::theme::config().join("fable-os");
    let kept = config.join("player-volume");
    let loud = std::fs::read_to_string(&kept).ok().and_then(|t| t.trim().parse::<f64>().ok()).unwrap_or(80.).clamp(0., 100.);
    let places = kit::theme::home().join(".local/state/fable-play");
    let mpv = match Mpv::new(&[
        ("config", "no"), ("vo", "libmpv"), ("hwdec", "auto-safe"), ("osc", "no"), ("input-default-bindings", "no"), ("ytdl", "no"), ("load-scripts", "no"),
        ("idle", "yes"), ("keep-open", "yes"), ("volume", &loud.to_string()), ("volume-max", "100"),
        // The next song or episode in the folder follows by itself.
        ("autocreate-playlist", "same"), ("directory-mode", "ignore"),
        ("watch-later-dir", &places.to_string_lossy()), ("watch-later-options", "start"),
    ]) { Ok(m) => m, Err(e) => { eprintln!("fable-play: {e}"); std::process::exit(1) } };
    let bus = tell(&ui, mpv).inspect_err(|e| eprintln!("fable-play: {e}")).ok();

    let drawing = Rc::new(Cell::new(ptr::null_mut::<c_void>()));
    let started = Rc::new(Cell::new(false));
    let files: Vec<PathBuf> = std::env::args_os().skip(1).map(|a| match a.to_str() { Some(u) if u.starts_with("file://") => u.into(), _ => std::path::absolute(&a).unwrap_or(a.into()) }).collect();
    let open = move |files: &[PathBuf]| for (i, f) in files.iter().enumerate() { mpv.run(&["loadfile", &f.to_string_lossy(), if i == 0 { "replace" } else { "append" }]); if i == 0 { mpv.set("pause", "no") } };
    let (w, d, s) = (ui.as_weak(), drawing.clone(), started.clone());
    ui.window().set_rendering_notifier(move |state, api| match state {
        RenderingState::RenderingSetup => {
            let Some(ui) = w.upgrade() else { return };
            match start_drawing(&ui, mpv, api) { Ok(c) => d.set(c), Err(e) => eprintln!("fable-play: {e}") }
            // Without a place to draw, mpv would leave the picture out for good.
            if !s.replace(true) { open(&files) }
        }
        RenderingState::BeforeRendering if !d.get().is_null() => {
            let Some(ui) = w.upgrade().filter(|ui| ui.get_video()) else { return };
            let size = ui.window().size();
            let (mut to, mut flip) = ([0, size.width as c_int, size.height as c_int, 0], 1 as c_int);
            // The controls keep their place under a cover; a film gets the whole window.
            let mut p = [Param(3, &raw mut to as Ptr), Param(4, &raw mut flip as Ptr), Param(0, ptr::null_mut())];
            unsafe { mpv_render_context_render(d.get(), p.as_mut_ptr()); }
        }
        RenderingState::RenderingTeardown => { let c = d.replace(ptr::null_mut()); if !c.is_null() { unsafe { mpv_render_context_free(c) } } }
        _ => (),
    }).map_err(|e| slint::PlatformError::Other(e.to_string()))?;

    let list = Rc::new(VecModel::<SharedString>::default());
    ui.set_list(ModelRc::from(list.clone()));
    let awake: RefCell<Option<awake::Awake>> = RefCell::new(None);
    let told: RefCell<(String, String, u64)> = Default::default();
    let quiet: Rc<Cell<Option<Instant>>> = Rc::default();
    let hush = quiet.clone();
    let w = ui.as_weak();
    let look = move || {
        let Some(ui) = w.upgrade() else { return };
        loop {
            let e = unsafe { &*mpv_wait_event(mpv.0, 0.) };
            match e.id {
                0 => break,
                // MPV_EVENT_END_FILE; reason 4 is an error
                7 if !e.data.is_null() => {
                    let end = unsafe { std::slice::from_raw_parts(e.data as *const c_int, 2) };
                    if end[0] == 4 { ui.set_said(format!("This file cannot be played: {}", why(end[1])).into()); hush.set(Some(Instant::now())) }
                }
                _ => (),
            }
        }
        if hush.get().is_some_and(|t| t.elapsed() > Duration::from_secs(4)) { hush.set(None); ui.set_said("".into()) }
        let loaded = mpv.get("idle-active") != "yes";
        let (long, at) = (mpv.number("duration"), mpv.number("time-pos"));
        let title = if loaded { mpv.title() } else { String::new() };
        ui.set_loaded(loaded);
        ui.set_name(title.as_str().into());
        ui.set_artist(mpv.get("metadata/by-key/artist").into());
        ui.set_playing(mpv.playing());
        let picture = !mpv.get("dwidth").is_empty();
        ui.set_video(loaded && picture);
        ui.set_cover(picture && !mpv.film());
        ui.set_at(if long > 0. { (at / long) as f32 } else { 0. });
        ui.set_gone(clock(at).into());
        ui.set_length(clock(long).into());
        ui.set_loud((mpv.number("volume") / 100.) as f32);
        ui.set_muted(mpv.get("mute") == "yes");
        ui.set_current(mpv.number("playlist-pos") as i32);
        let count = mpv.number("playlist-count") as usize;
        if count != list.row_count() {
            list.set_vec((0..count).map(|i| {
                let t = mpv.get(&format!("playlist/{i}/title"));
                if !t.is_empty() { return t.into() }
                let f = mpv.get(&format!("playlist/{i}/filename"));
                f.rsplit('/').next().unwrap_or(&f).into()
            }).collect::<Vec<SharedString>>());
        }
        if awake.borrow().is_none() { *awake.borrow_mut() = wayland(&ui).and_then(|(d, s)| awake::Awake::new(d, s)) }
        if let Some(a) = &mut *awake.borrow_mut() { a.set(mpv.playing() && mpv.film()) }
        // The song's own cover, once, for the island.
        let cover = covers().join(format!("{}.jpg", ui.get_current()));
        if ui.get_cover() && !cover.exists() {
            let _ = std::fs::create_dir_all(covers());
            mpv.run(&["screenshot-to-file", &cover.to_string_lossy(), "video"]);
        }
        let now = (title, status(mpv).to_owned(), long as u64 * 2 + cover.exists() as u64);
        if *told.borrow() != now && let Some(c) = &bus {
            let changed = HashMap::from([("PlaybackStatus", Value::from(status(mpv))), ("Metadata", Value::from(metadata(mpv)))]);
            let _ = c.emit_signal(None::<&str>, PATH, "org.freedesktop.DBus.Properties", "PropertiesChanged", &("org.mpris.MediaPlayer2.Player", changed, Vec::<&str>::new()));
            *told.borrow_mut() = now;
        }
    };
    // shortcut: looks four times a second instead of following every change; a paused window draws nothing new
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(250), look);

    let w = ui.as_weak();
    ui.on_do(move |what| {
        let Some(ui) = w.upgrade() else { return };
        let say = |t: String| { ui.set_said(t.into()); quiet.set(Some(Instant::now())) };
        match what.as_str() {
            "open" => {
                let w = ui.as_weak();
                std::thread::spawn(move || { let f = kit::choose(&["many", "--title", "Open music or videos"]); let _ = w.upgrade_in_event_loop(move |_| if !f.is_empty() { open(&f) }); });
            }
            "pause" => mpv.pause(),
            "next" => mpv.run(&["playlist-next"]),
            "previous" => mpv.previous(),
            "forward" => mpv.run(&["seek", "10"]),
            "back" => mpv.run(&["seek", "-10"]),
            "mute" => mpv.run(&["cycle", "mute"]),
            "subtitles" | "track" => {
                let (kind, name) = if what == "track" { ("audio", "Sound") } else { ("sub", "Subtitles") };
                mpv.run(&["cycle", kind]);
                let of = |k: &str| mpv.get(&format!("current-tracks/{kind}/{k}"));
                let now = [of("title"), of("lang")].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", ");
                say(format!("{name}: {}", if of("id").is_empty() { "off" } else if now.is_empty() { "on" } else { &now }));
            }
            "full" => ui.window().set_fullscreen(!ui.window().is_fullscreen()),
            "escape" => if ui.window().is_fullscreen() { ui.window().set_fullscreen(false) },
            "quit" => { let _ = slint::quit_event_loop(); }
            _ => (),
        }
    });
    ui.on_seek(move |to| mpv.run(&["seek", &(to * 100.).to_string(), "absolute-percent"]));
    ui.on_volume(move |v| { mpv.set("volume", &(v * 100.).round().to_string()); mpv.set("mute", "no") });
    ui.on_pick(move |i| { mpv.set("playlist-pos", &i.to_string()); mpv.set("pause", "no") });
    let result = ui.run();

    timer.stop();
    // A long film goes on where it stopped; a finished one starts over.
    if mpv.film() && mpv.number("duration") > 600. && mpv.number("percent-pos") < 95. { let _ = std::fs::create_dir_all(&places); mpv.run(&["write-watch-later-config"]) }
    if let Err(e) = std::fs::create_dir_all(&config).and_then(|_| std::fs::write(&kept, format!("{}\n", mpv.number("volume")))) { eprintln!("fable-play: {e}") }
    let _ = std::fs::remove_dir_all(covers());
    let c = drawing.replace(ptr::null_mut());
    if !c.is_null() { unsafe { mpv_render_context_free(c) } }
    unsafe { mpv_terminate_destroy(mpv.0) };
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn times() { assert_eq!([0., 65.9, 3725., -1.].map(clock), ["0:00", "1:05", "1:02:05", "0:00"]); }
    #[test]
    fn mpv_answers() {
        let m = Mpv::new(&[("config", "no"), ("vo", "null"), ("ao", "null"), ("idle", "yes"), ("autocreate-playlist", "same"), ("watch-later-options", "start")]).unwrap();
        assert_eq!((m.get("idle-active").as_str(), m.get("volume-nonsense").as_str(), status(m)), ("yes", "", "Stopped"));
        m.set("volume", "40");
        assert_eq!(m.number("volume"), 40.);
        unsafe { mpv_terminate_destroy(m.0) };
    }
}
