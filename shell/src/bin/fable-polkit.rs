//! Asks for the password when a program wants to change the system.
//! `fable-polkit` waits for polkit's questions. For each one it starts `fable-polkit ask`, a window that holds the
//! password only as long as it is open and hands it to polkit's own helper, which does the checking.
#[allow(dead_code)] // the shell uses the rest
#[path = "../draw.rs"]
mod draw;
#[path = "../secret.rs"]
mod secret;
#[allow(dead_code)]
#[path = "../theme.rs"]
mod theme;
#[path = "../window.rs"]
mod window;

use cosmic_protocols::corner_radius::v1::client::{cosmic_corner_radius_layer_v1::CosmicCornerRadiusLayerV1, cosmic_corner_radius_manager_v1::CosmicCornerRadiusManagerV1};
use draw::{At, Painter, Rect, Scene};
use secret::Secret;
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_dispatch2, delegate_registry,
    dispatch2::Dispatch2,
    output::{OutputHandler, OutputState},
    reexports::{
        calloop::{
            EventLoop, LoopHandle,
            channel::{Event, Sender, channel},
        },
        calloop_wayland_source::WaylandSource,
        client::{
            Connection, Proxy, QueueHandle,
            globals::registry_queue_init,
            protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface::WlSurface},
        },
        protocols::ext::background_effect::v1::client::{ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1, ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1},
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
        wlr_layer::{KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure, SurfaceKind},
    },
    shm::{Shm, ShmHandler, slot::SlotPool},
};
use std::{
    collections::HashMap,
    fmt::Write as _,
    io::{BufRead, BufReader, Write as _},
    os::unix::net::UnixStream,
    process::{Command, exit},
    sync::{Arc, Mutex},
};
use zbus::zvariant::{OwnedValue, Value};

fn main() {
    let end = match std::env::args().nth(1).as_deref() {
        None => wait().map_err(|e| e.to_string()),
        Some("ask") => ask(),
        Some(_) => Err("usage: fable-polkit".into()),
    };
    if let Err(e) = end {
        eprintln!("fable-polkit: {e}");
        exit(1)
    }
}

const POLKIT: &str = "org.freedesktop.PolicyKit1";
const PATH: &str = "/org/fableos/Polkit";

/// Listens to polkit for the whole session.
fn wait() -> zbus::Result<()> {
    let bus = zbus::blocking::Connection::system()?;
    let owners = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).sender("org.freedesktop.DBus")?.member("NameOwnerChanged")?.add_arg(POLKIT)?.build();
    let messages = zbus::blocking::MessageIterator::from(&bus);
    zbus::blocking::fdo::DBusProxy::new(&bus)?.add_match_rule(owners)?;
    register(&bus)?;
    // Questions by their cookie. One window at a time.
    let open: Arc<window::Open> = Default::default();
    let turn = Arc::new(Mutex::new(()));
    for m in messages {
        let m = m?;
        let h = m.header();
        let member = h.member().map_or("", |x| x.as_str());
        if member == "NameOwnerChanged" && m.message_type() == zbus::message::Type::Signal {
            // polkit has started again and knows nobody.
            if m.body().deserialize::<(String, String, String)>().is_ok_and(|b| b.0 == POLKIT && !b.2.is_empty()) {
                // The first call above may be what started it; then it knows this program already and says so.
                if let Err(e) = register(&bus) {
                    eprintln!("fable-polkit: {e}");
                }
            }
            continue;
        }
        if m.message_type() != zbus::message::Type::MethodCall {
            continue;
        }
        // Only polkit may ask.
        let polkit: Option<String> = bus.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "GetNameOwner", &POLKIT).ok().and_then(|r| r.body().deserialize().ok());
        if polkit.is_none() || h.sender().map(|s| s.as_str()) != polkit.as_deref() {
            bus.reply_error(&h, "org.freedesktop.DBus.Error.AccessDenied", &"Only polkit may ask")?;
            continue;
        }
        match member {
            "BeginAuthentication" => {
                type Question = (String, String, String, HashMap<String, String>, String, Vec<(String, HashMap<String, OwnedValue>)>);
                let Ok((action, text, _, _, cookie, who)) = m.body().deserialize::<Question>() else {
                    bus.reply_error(&h, "org.freedesktop.DBus.Error.InvalidArgs", &"")?;
                    continue;
                };
                let users: Vec<u32> = who.iter().filter(|w| w.0 == "unix-user").filter_map(|w| u32::try_from(w.1.get("uid")?).ok()).collect();
                open.lock().unwrap().insert(cookie.clone(), None);
                let (bus, m, open, turn) = (bus.clone(), m.clone(), open.clone(), turn.clone());
                std::thread::spawn(move || {
                    let fine = {
                        let _turn = turn.lock().unwrap();
                        let me = std::env::current_exe().unwrap_or("fable-polkit".into());
                        // The cookie is a secret, so it does not go on the command line, which everybody can read.
                        let question = serde_json::json!({"action": action, "text": text, "cookie": cookie, "users": users}).to_string();
                        window::run(&open, &cookie, Command::new(me).arg("ask"), &question).is_some()
                    };
                    let _ = if fine { bus.reply(&m.header(), &()) } else { bus.reply_error(&m.header(), "org.freedesktop.PolicyKit1.Error.Cancelled", &"Nobody gave the password") };
                });
            }
            "CancelAuthentication" => {
                if let Ok(cookie) = m.body().deserialize::<String>() {
                    window::stop(&open, &cookie)
                }
                bus.reply(&h, &())?;
            }
            _ => bus.reply_error(&h, "org.freedesktop.DBus.Error.UnknownMethod", &"")?,
        }
    }
    Ok(())
}

/// Tells polkit that this program asks the questions of this login.
fn register(bus: &zbus::blocking::Connection) -> zbus::Result<()> {
    let id = std::env::var("XDG_SESSION_ID").unwrap_or_default();
    let subject = ("unix-session", HashMap::from([("session-id", Value::from(id))]));
    let locale = std::env::var("LANG").unwrap_or("C".into());
    bus.call_method(Some(POLKIT), "/org/freedesktop/PolicyKit1/Authority", Some("org.freedesktop.PolicyKit1.Authority"), "RegisterAuthenticationAgent", &(subject, locale, PATH)).map(|_| ())
}

/// What the helper says while it checks.
#[derive(Debug, PartialEq)]
enum Say {
    /// It wants an answer; the flag says whether others may read it.
    Prompt(String, bool),
    Words(String),
    End(bool),
}
/// One line of the helper. It writes special characters as in C.
fn heard(line: &str) -> Option<Say> {
    let text = |s: &str| {
        let (mut out, mut b) = (vec![], s.trim().bytes().peekable());
        while let Some(c) = b.next() {
            if c != b'\\' {
                out.push(c);
                continue;
            }
            match b.next() {
                Some(d @ b'0'..=b'7') => {
                    let mut n = (d - b'0') as u32;
                    for _ in 0..2 {
                        if let Some(d) = b.next_if(|d| (b'0'..=b'7').contains(d)) {
                            n = n * 8 + (d - b'0') as u32
                        }
                    }
                    out.push(n as u8);
                }
                Some(b'n' | b't' | b'r' | b'b' | b'f' | b'v') => out.push(b' '),
                Some(d) => out.push(d),
                None => {}
            }
        }
        String::from_utf8_lossy(&out).trim().to_owned()
    };
    let (word, rest) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
    Some(match word {
        "PAM_PROMPT_ECHO_OFF" => Say::Prompt(text(rest), false),
        "PAM_PROMPT_ECHO_ON" => Say::Prompt(text(rest), true),
        "PAM_ERROR_MSG" | "PAM_TEXT_INFO" => Say::Words(text(rest)),
        "SUCCESS" => Say::End(true),
        "FAILURE" => Say::End(false),
        _ => return None,
    })
}

const SIZE: (u32, u32) = (420, 250);
const FIELD: Rect = Rect(24., 142., 372., 36.);
const BUTTONS: [Rect; 2] = [Rect(190., 196., 98., 34.), Rect(298., 196., 98., 34.)];

struct Quiet;
impl<I: Proxy, D> Dispatch2<I, D> for Quiet {
    fn event(&self, _: &mut D, _: &I, _: I::Event, _: &Connection, _: &QueueHandle<D>) {}
}

struct Ask {
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    compositor: CompositorState,
    shm: Shm,
    pool: SlotPool,
    handle: LoopHandle<'static, Ask>,
    layer: LayerSurface,
    glass: Option<ExtBackgroundEffectSurfaceV1>,
    corners: Option<CosmicCornerRadiusLayerV1>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<ThemedPointer>,
    paint: Painter,
    to: Sender<(usize, Say)>,
    round: usize,
    scale: i32,
    ready: bool,
    dirty: bool,
    action: String,
    text: Vec<String>,
    cookie: String,
    /// Who may answer: login name and the name to show.
    users: Vec<(String, String)>,
    who: usize,
    secret: Secret,
    helper: Option<UnixStream>,
    prompt: Option<(String, bool)>,
    entered: bool,
    /// Something answered since the helper started, so its "no" is a wrong password.
    tried: bool,
    wrong: usize,
    said: String,
    caps: bool,
    hover: Option<usize>,
}

/// The window itself. Ends with success when the password was right.
fn ask() -> Result<(), String> {
    // Other programs of the same user cannot read the password from memory, and a crash does not write it to disk.
    unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0) };
    let q: serde_json::Value = serde_json::from_reader(std::io::stdin()).map_err(|e| e.to_string())?;
    let word = |k: &str| q[k].as_str().unwrap_or("").to_owned();
    let me = unsafe { libc::getuid() };
    let mut ids: Vec<u32> = q["users"].as_array().into_iter().flatten().filter_map(|u| u.as_u64().map(|u| u as u32)).collect();
    // One's own password first.
    ids.sort_by_key(|u| *u != me);
    let users: Vec<_> = ids.into_iter().filter_map(person).collect();
    if users.is_empty() {
        return Err("polkit named nobody who may answer".into());
    }
    let no = |e: &dyn std::fmt::Display| e.to_string();
    let conn = Connection::connect_to_env().map_err(|e| no(&e))?;
    let (globals, queue) = registry_queue_init::<Ask>(&conn).map_err(|e| no(&e))?;
    let qh = queue.handle();
    let mut events: EventLoop<Ask> = EventLoop::try_new().map_err(|e| no(&e))?;
    let handle = events.handle();
    WaylandSource::new(conn, queue).insert(handle.clone()).map_err(|e| no(&e))?;
    let (to, says) = channel::<(usize, Say)>();
    let _ = handle.insert_source(says, |e, _, a: &mut Ask| {
        if let Event::Msg(m) = e {
            // An answer of a helper that is no longer asked does not count.
            if m.0 == a.round { a.hear(m.1) }
        }
    });
    let compositor = CompositorState::bind(&globals, &qh).map_err(|e| no(&e))?;
    let shm = Shm::bind(&globals, &qh).map_err(|e| no(&e))?;
    let layers = LayerShell::bind(&globals, &qh).map_err(|e| no(&e))?;
    let layer = layers.create_layer_surface(&qh, compositor.create_surface(&qh), Layer::Overlay, Some("fable-polkit"), None);
    layer.set_size(SIZE.0, SIZE.1);
    layer.set_exclusive_zone(-1);
    layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
    let glass = globals.bind::<ExtBackgroundEffectManagerV1, _, _>(&qh, 1..=1, Quiet).ok().map(|g| g.get_background_effect(layer.wl_surface(), &qh, Quiet));
    let corners = match layer.kind() {
        SurfaceKind::Wlr(l) => globals.bind::<CosmicCornerRadiusManagerV1, _, _>(&qh, 2..=2, Quiet).ok().map(|c| c.get_corner_radius_layer(l, &qh, Quiet)),
        _ => None,
    };
    layer.commit();
    let mut paint = Painter::new();
    let text = wrap(&mut paint, &word("text"), 372., 2);
    let mut a = Ask {
        registry: RegistryState::new(&globals),
        seats: SeatState::new(&globals, &qh),
        outputs: OutputState::new(&globals, &qh),
        pool: SlotPool::new((SIZE.0 * SIZE.1 * 4) as usize, &shm).map_err(|e| no(&e))?,
        compositor,
        shm,
        handle,
        layer,
        glass,
        corners,
        keyboard: None,
        pointer: None,
        paint,
        to,
        round: 0,
        scale: 1,
        ready: false,
        dirty: false,
        action: word("action"),
        text,
        cookie: word("cookie"),
        users,
        who: 0,
        secret: Secret::new(),
        helper: None,
        prompt: None,
        entered: false,
        tried: false,
        wrong: 0,
        said: String::new(),
        caps: false,
        hover: None,
    };
    a.begin();
    loop {
        events.dispatch(None, &mut a).map_err(|e| no(&e))?;
        if a.ready && std::mem::take(&mut a.dirty) {
            a.draw();
        }
    }
}

fn person(uid: u32) -> Option<(String, String)> {
    unsafe {
        let p = libc::getpwuid(uid);
        if p.is_null() {
            return None;
        }
        let text = |s: *const libc::c_char| if s.is_null() { String::new() } else { std::ffi::CStr::from_ptr(s).to_string_lossy().into_owned() };
        let (login, full) = (text((*p).pw_name), text((*p).pw_gecos).split(',').next().unwrap_or("").trim().to_owned());
        Some((login.clone(), if full.is_empty() { login } else { full }))
    }
}

/// Breaks a sentence into lines; what does not fit ends with "…".
fn wrap(p: &mut Painter, s: &str, room: f32, most: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for w in s.split_whitespace() {
        let n = lines.len();
        let last = &mut lines[n - 1];
        let longer = format!("{last} {w}").trim_start().to_owned();
        if n == most || last.is_empty() || p.width(&longer, 14., 400) <= room { *last = longer } else { lines.push(w.into()) }
    }
    lines.iter().map(|l| p.fit(l, 14., 400, room)).collect()
}

impl Ask {
    /// Starts polkit's helper, which runs as the system and checks the password.
    fn begin(&mut self) {
        (self.prompt, self.tried, self.dirty) = (None, false, true);
        self.round += 1;
        let at = std::env::var("FABLE_POLKIT_HELPER").unwrap_or("/run/polkit/agent-helper.socket".into());
        let line = format!("{}\n{}\n", self.users[self.who].0, self.cookie);
        let helper = UnixStream::connect(at).and_then(|mut s| s.write_all(line.as_bytes()).and_then(|_| Ok((s.try_clone()?, s))));
        match helper {
            Ok((read, write)) => {
                self.helper = Some(write);
                let (to, round) = (self.to.clone(), self.round);
                std::thread::spawn(move || {
                    for line in BufReader::new(read).lines().map_while(Result::ok) {
                        if let Some(s) = heard(&line) {
                            let end = matches!(s, Say::End(_));
                            if to.send((round, s)).is_err() || end {
                                return;
                            }
                        }
                    }
                    // Gone without a word is a no.
                    let _ = to.send((round, Say::End(false)));
                });
            }
            Err(e) => self.said = format!("The password check does not answer: {e}"),
        }
    }

    fn hear(&mut self, s: Say) {
        self.dirty = true;
        match s {
            Say::Prompt(text, open) => {
                self.prompt = Some((text, open));
                if std::mem::take(&mut self.entered) {
                    self.enter()
                }
            }
            Say::Words(t) => self.said = t,
            Say::End(true) => exit(0),
            Say::End(false) => {
                (self.entered, self.prompt) = (false, None);
                if !self.tried {
                    // It never asked: a blocked account, for example. Cancel is what is left.
                    if self.said.is_empty() {
                        self.said = "This account cannot answer.".into()
                    }
                    return;
                }
                self.wrong += 1;
                // Three wrong passwords block the account for a while, so it stops there, as at login.
                if self.wrong >= 3 {
                    exit(1)
                }
                if self.said.is_empty() {
                    self.said = "Wrong password. Try again.".into()
                }
                self.begin()
            }
        }
    }

    fn enter(&mut self) {
        self.dirty = true;
        if self.secret.0.is_empty() || self.tried && self.prompt.is_none() {
            return;
        }
        // Typed faster than the helper started.
        let (Some(helper), true) = (&mut self.helper, self.prompt.is_some()) else { return self.entered = true };
        self.secret.0.push(b'\n');
        let sent = helper.write_all(&self.secret.0);
        self.secret.wipe();
        (self.prompt, self.tried) = (None, true);
        self.said = sent.map_or_else(|e| format!("The password check does not answer: {e}"), |_| String::new());
    }

    fn key(&mut self, e: KeyEvent) {
        match e.keysym {
            Keysym::Escape => exit(1),
            Keysym::Return | Keysym::KP_Enter => return self.enter(),
            Keysym::BackSpace => self.secret.pop(),
            Keysym::Tab if self.users.len() > 1 => {
                self.who = (self.who + 1) % self.users.len();
                self.secret.wipe();
                self.said.clear();
                self.entered = false;
                if let Some(h) = self.helper.take() {
                    let _ = h.shutdown(std::net::Shutdown::Both);
                }
                return self.begin();
            }
            _ => match e.utf8.as_deref() {
                Some(s) if !s.is_empty() && !s.chars().any(char::is_control) => self.secret.push(s),
                _ => return,
            },
        }
        self.said.clear();
        self.dirty = true;
    }

    fn draw(&mut self) {
        let k = self.scale as u32;
        let (w, h) = (SIZE.0 as f32, SIZE.1 as f32);
        let accent = format!("#{:06x}", theme::current().accent);
        let mut s = Scene::<()>::default();
        // Dark enough for white words over any wallpaper.
        s.rect(Rect(0., 0., w, h), 24., "#16171c", 0.62);
        let _ = write!(s.svg, r##"<rect x=".5" y=".5" width="{}" height="{}" rx="23.5" fill="none" stroke="#fff" stroke-opacity=".28"/>"##, w - 1., h - 1.);
        s.rect(Rect(24., 22., 40., 40.), 12., &accent, 1.);
        s.glyph("lock", 33., 31., 22., "#ffffff", 1.);
        s.text(At::Left, 76., 40., 17., 700, "#ffffff", 1., "Password needed");
        let action = self.paint.fit(&self.action, 11.5, 400, 320.);
        s.text(At::Left, 76., 58., 11.5, 400, "#ffffff", 0.72, &action);
        for (i, l) in self.text.iter().enumerate() {
            s.text(At::Left, 24., 88. + 19. * i as f32, 14., 400, "#ffffff", 0.96, l);
        }
        let more = if self.users.len() > 1 { "   (Tab: somebody else)" } else { "" };
        let who = self.paint.fit(&format!("{}{more}", self.users[self.who].1), 12.5, 600, 372.);
        s.text(At::Left, 24., 133., 12.5, 600, "#ffffff", 0.85, &who);
        s.rect(FIELD, 10., "#000000", 0.34);
        let _ = write!(s.svg, r#"<rect x="{}" y="{}" width="{}" height="{}" rx="10" fill="none" stroke="{accent}" stroke-width="1.6"/>"#, FIELD.0, FIELD.1, FIELD.2, FIELD.3);
        let (busy, n, mid) = (self.tried && self.prompt.is_none() || self.entered, self.secret.letters(), FIELD.1 + FIELD.3 / 2.);
        match &self.prompt {
            _ if busy => s.text(At::Left, FIELD.0 + 13., mid + 5., 14., 400, "#ffffff", 0.75, "Checking…"),
            Some((_, true)) if n > 0 => {
                let t = self.paint.fit(&String::from_utf8_lossy(&self.secret.0), 14., 400, 340.);
                s.text(At::Left, FIELD.0 + 13., mid + 5., 14., 400, "#ffffff", 1., &t)
            }
            _ if n > 0 => (0..n.min(25)).for_each(|j| { let _ = write!(s.svg, r##"<circle cx="{}" cy="{mid}" r="4" fill="#fff"/>"##, FIELD.0 + 18. + 14. * j as f32); }),
            Some((p, _)) if !p.trim_end_matches(':').eq_ignore_ascii_case("password") && !p.is_empty() => {
                let p = self.paint.fit(p, 14., 400, 340.);
                s.text(At::Left, FIELD.0 + 13., mid + 5., 14., 400, "#ffffff", 0.75, &p)
            }
            _ => s.text(At::Left, FIELD.0 + 13., mid + 5., 14., 400, "#ffffff", 0.75, "Password"),
        }
        let said = if self.said.is_empty() && self.caps { "Caps Lock is on." } else { self.said.as_str() }.to_owned();
        for (i, l) in wrap(&mut self.paint, &said, 158., 2).iter().enumerate() {
            s.text(At::Left, 24., 209. + 17. * i as f32, 13., 600, "#ffd7a8", 1., l);
        }
        for (i, (r, t)) in BUTTONS.into_iter().zip(["Cancel", "OK"]).enumerate() {
            let hover = self.hover == Some(i);
            if i == 1 { s.rect(r, 10., &accent, 1.) } else { s.rect(r, 10., "#ffffff", 0.16) }
            if hover { s.rect(r, 10., "#ffffff", 0.14) }
            s.text(At::Middle, r.0 + r.2 / 2., r.1 + 22., 14., 600, "#ffffff", 1., t);
        }
        let (pw, ph) = (SIZE.0 * k, SIZE.1 * k);
        let Ok((buffer, canvas)) = self.pool.create_buffer(pw as i32, ph as i32, pw as i32 * 4, wl_shm::Format::Argb8888) else { return eprintln!("fable-polkit: no memory to draw") };
        self.paint.paint(&s, canvas, pw, ph, k as f32);
        if let (Some(g), Ok(r)) = (&self.glass, Region::new(&self.compositor)) {
            r.add(0, 0, SIZE.0 as i32, SIZE.1 as i32);
            g.set_blur_region(Some(r.wl_region()));
        }
        if let Some(c) = &self.corners {
            c.set_padding(0, 0, 0, 0);
            c.set_radius(24, 24, 24, 24);
        }
        let surface = self.layer.wl_surface();
        surface.set_buffer_scale(self.scale);
        surface.damage_buffer(0, 0, pw as i32, ph as i32);
        if buffer.attach_to(surface).is_ok() {
            self.layer.commit()
        }
    }
}

impl LayerShellHandler for Ask {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        exit(1)
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface, _: LayerSurfaceConfigure, _: u32) {
        (self.ready, self.dirty) = (true, true);
    }
}
impl KeyboardHandler for Ask {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &WlSurface, _: u32, _: &[u32], _: &[Keysym]) {}
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &WlSurface, _: u32) {}
    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, e: KeyEvent) {
        self.key(e)
    }
    fn repeat_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, e: KeyEvent) {
        self.key(e)
    }
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, m: Modifiers, _: RawModifiers, _: u32) {
        self.dirty |= self.caps != m.caps_lock;
        self.caps = m.caps_lock;
    }
}
impl PointerHandler for Ask {
    fn pointer_frame(&mut self, conn: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for e in events {
            let at = BUTTONS.iter().position(|r| r.has((e.position.0 as f32, e.position.1 as f32)));
            match e.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    if matches!(e.kind, PointerEventKind::Enter { .. }) && let Some(p) = &self.pointer {
                        let _ = p.set_cursor(conn, CursorIcon::Default);
                    }
                    self.dirty |= at != self.hover;
                    self.hover = at;
                }
                PointerEventKind::Leave { .. } => (self.hover, self.dirty) = (None, true),
                PointerEventKind::Press { button: 0x110, .. } => match at {
                    Some(0) => exit(1),
                    Some(_) => self.enter(),
                    None => {}
                },
                _ => {}
            }
        }
    }
}
impl SeatHandler for Ask {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, c: Capability) {
        if c == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self.seats.get_keyboard_with_repeat(qh, &seat, None, self.handle.clone(), Box::new(|a, _, e| a.key(e))).ok();
        }
        if c == Capability::Pointer && self.pointer.is_none() {
            let surface = self.compositor.create_surface(qh);
            self.pointer = self.seats.get_pointer_with_theme::<_, ()>(qh, &seat, self.shm.wl_shm(), surface, ThemeSpec::default()).ok();
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, c: Capability) {
        match c {
            Capability::Keyboard => drop(self.keyboard.take().map(|k| k.release())),
            Capability::Pointer => self.pointer = None,
            _ => {}
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}
impl CompositorHandler for Ask {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, scale: i32) {
        self.dirty |= self.scale != scale;
        self.scale = scale;
    }
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: u32) {}
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: &wl_output::WlOutput) {}
}
impl OutputHandler for Ask {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}
impl ShmHandler for Ask {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}
impl ProvidesRegistryState for Ask {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}
delegate_registry!(Ask);
delegate_dispatch2!(Ask);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn understands_the_helper() {
        assert_eq!(heard("PAM_PROMPT_ECHO_OFF Password: "), Some(Say::Prompt("Password:".into(), false)));
        assert_eq!(heard(r#"PAM_ERROR_MSG Le mot \"caf\303\251\"\n"#), Some(Say::Words(r#"Le mot "café""#.into())));
        assert_eq!((heard("SUCCESS"), heard("FAILURE\n"), heard("noise")), (Some(Say::End(true)), Some(Say::End(false)), None));
    }
    #[test]
    fn long_questions_stay_in_the_window() {
        let mut p = Painter::new();
        let lines = wrap(&mut p, &"Authentication is needed to do many things ".repeat(9), 372., 2);
        assert!(lines.len() == 2 && lines[1].ends_with('…') && lines.iter().all(|l| p.width(l, 14., 400) <= 372.));
    }
}
