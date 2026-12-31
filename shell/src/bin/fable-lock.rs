//! The lock screen of Fable OS. `fable-lock` locks, and returns as soon as nothing can be seen any more.
//! The window manager keeps the session locked until this program says otherwise, even when it crashes; then it comes back.
//! `fable-lock login` is the login page: the same screen, but greetd checks the password and then starts the desktop.
#[allow(dead_code)] // the shell uses the rest
#[path = "../draw.rs"]
mod draw;
#[allow(dead_code)]
#[path = "../hw.rs"]
mod hw;
#[allow(dead_code)]
#[path = "../now.rs"]
mod now;
#[allow(dead_code)]
#[path = "../theme.rs"]
mod theme;

use draw::{At, Painter, Rect, Scene};
use now::{Now, until_next_minute};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_dispatch2, delegate_registry,
    output::{OutputHandler, OutputState},
    reexports::{
        calloop::{
            EventLoop, LoopHandle,
            channel::{Event, Sender, channel},
            timer::{TimeoutAction, Timer},
        },
        calloop_wayland_source::WaylandSource,
        client::{
            Connection, QueueHandle,
            globals::registry_queue_init,
            protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface::WlSurface},
        },
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers},
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
    },
    session_lock::{SessionLock, SessionLockHandler, SessionLockState, SessionLockSurface, SessionLockSurfaceConfigure},
    shm::{Shm, ShmHandler, slot::SlotPool},
};
use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    fmt::Write as _,
    io::{Read, Write as _},
    os::unix::process::CommandExt,
    process::{Command, Stdio, exit},
    time::{Duration, Instant},
};

const SERVICE: &str = "fable-lock";
/// How the program that draws the screen can end, besides unlocked (0) and crashed (anything else).
const NO_SCREEN: i32 = 3;
const REFUSED: i32 = 4;

fn main() {
    let me = || Command::new(std::env::current_exe().unwrap_or("fable-lock".into()));
    match std::env::args().nth(1).as_deref() {
        None => {
            // Without this file no password would ever be right.
            if !["/etc/pam.d", "/usr/lib/pam.d"].iter().any(|d| std::path::Path::new(d).join(SERVICE).exists()) {
                eprintln!("fable-lock: /etc/pam.d/{SERVICE} is missing, so the screen stays unlocked");
                exit(1)
            }
            let guard = me().arg("guard").stdin(Stdio::null()).stdout(Stdio::piped()).process_group(0).spawn();
            let Ok(Some(mut out)) = guard.map(|c| c.stdout) else {
                eprintln!("fable-lock: cannot start");
                exit(1)
            };
            // One byte means locked. The end without one means that something else has locked already, or nothing can.
            let _ = out.read(&mut [0]);
        }
        Some("guard") => {
            let mut crashed = 0;
            loop {
                let end = me().arg("screen").stdin(Stdio::null()).status().ok().and_then(|s| s.code());
                match end {
                    Some(0 | NO_SCREEN) => return,
                    // After a crash the window manager may need a moment to notice that the old one is gone.
                    Some(REFUSED) if !(1..=5).contains(&crashed) => return,
                    _ => crashed += 1,
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        }
        Some("screen") => screen(false),
        Some("login") => screen(true),
        Some(_) => {
            eprintln!("usage: fable-lock");
            exit(2)
        }
    }
}

/// The password while it is typed. It never moves in memory and is wiped afterwards.
struct Secret(Vec<u8>);
impl Secret {
    const MOST: usize = 500;
    fn new() -> Self {
        Secret(Vec::with_capacity(Self::MOST + 1))
    }
    fn push(&mut self, s: &str) {
        if !s.chars().any(char::is_control) && self.0.len() + s.len() <= Self::MOST {
            self.0.extend_from_slice(s.as_bytes());
        }
    }
    /// Takes away one letter, which can be several bytes.
    fn pop(&mut self) {
        while let Some(b) = self.0.pop() {
            // The byte is still there behind the end.
            self.0.push(0);
            self.0.pop();
            if b & 0xc0 != 0x80 {
                break;
            }
        }
    }
    fn letters(&self) -> usize {
        self.0.iter().filter(|b| **b & 0xc0 != 0x80).count()
    }
    fn wipe(&mut self) {
        for b in &mut self.0 {
            unsafe { std::ptr::write_volatile(b, 0) }
        }
        self.0.clear();
    }
}
impl Drop for Secret {
    fn drop(&mut self) {
        self.wipe()
    }
}

/// The system's own password check, as at login.
mod pam {
    use super::*;

    #[repr(C)]
    struct Message {
        style: c_int,
        text: *const c_char,
    }
    #[repr(C)]
    struct Response {
        text: *mut c_char,
        code: c_int,
    }
    #[repr(C)]
    struct Conv {
        talk: extern "C" fn(c_int, *const *const Message, *mut *mut Response, *mut c_void) -> c_int,
        data: *mut c_void,
    }
    #[link(name = "pam")]
    unsafe extern "C" {
        fn pam_start(service: *const c_char, user: *const c_char, conv: *const Conv, handle: *mut *mut c_void) -> c_int;
        fn pam_authenticate(handle: *mut c_void, flags: c_int) -> c_int;
        fn pam_setcred(handle: *mut c_void, flags: c_int) -> c_int;
        fn pam_end(handle: *mut c_void, status: c_int) -> c_int;
    }
    const SUCCESS: c_int = 0;
    const BUF_ERR: c_int = 5;
    const CONV_ERR: c_int = 19;
    const REFRESH_CRED: c_int = 0x10;

    struct Talk {
        secret: Secret,
        said: String,
    }

    extern "C" fn talk(n: c_int, messages: *const *const Message, answers: *mut *mut Response, data: *mut c_void) -> c_int {
        unsafe {
            let t = &mut *data.cast::<Talk>();
            // PAM frees the answers, and wipes them first.
            let list = libc::calloc(n.max(1) as usize, size_of::<Response>()).cast::<Response>();
            if list.is_null() {
                return BUF_ERR;
            }
            for i in 0..n.max(0) as usize {
                let m = &**messages.add(i);
                match m.style {
                    // A question with a hidden answer: the password. It ends with a zero.
                    1 => (*list.add(i)).text = libc::strdup(t.secret.0.as_ptr().cast()),
                    3 | 4 if !m.text.is_null() => t.said = format!("{} {}", t.said, CStr::from_ptr(m.text).to_string_lossy().trim()).trim().to_owned(),
                    3 | 4 => {}
                    // Nobody can answer other questions here.
                    _ => {
                        for j in 0..i {
                            libc::free((*list.add(j)).text.cast());
                        }
                        libc::free(list.cast());
                        return CONV_ERR;
                    }
                }
            }
            *answers = list;
            SUCCESS
        }
    }

    /// Whether the password is right, and what the system has to say about it.
    pub fn check(user: &CStr, mut secret: Secret) -> (bool, String) {
        secret.0.push(0);
        let mut t = Talk { secret, said: String::new() };
        let conv = Conv { talk, data: (&raw mut t).cast() };
        let service = CString::new(SERVICE).unwrap_or_default();
        let mut handle = std::ptr::null_mut();
        let fine = unsafe {
            if pam_start(service.as_ptr(), user.as_ptr(), &conv, &mut handle) != SUCCESS {
                return (false, "The password check does not work".into());
            }
            let r = pam_authenticate(handle, 0);
            if r == SUCCESS {
                // Renews network tickets where there are any.
                pam_setcred(handle, REFRESH_CRED);
            }
            pam_end(handle, r);
            r == SUCCESS
        };
        (fine, t.said)
    }
}

/// Talks to greetd, which runs as the system and starts the desktop. Only the login page does this.
mod greetd {
    use super::*;
    use serde_json::{Value, json};
    use std::{io, os::unix::net::UnixStream};

    const SESSION: &str = "/usr/bin/fable-session";

    fn ask(s: &mut (impl io::Read + io::Write), mut text: Vec<u8>) -> io::Result<Value> {
        let sent = s.write_all(&(text.len() as u32).to_ne_bytes()).and_then(|_| s.write_all(&text));
        // It may hold the password.
        text.iter_mut().for_each(|b| unsafe { std::ptr::write_volatile(b, 0) });
        sent?;
        let mut n = [0; 4];
        s.read_exact(&mut n)?;
        let mut answer = vec![0; (u32::from_ne_bytes(n) as usize).min(1 << 20)];
        s.read_exact(&mut answer)?;
        Ok(serde_json::from_slice(&answer)?)
    }
    /// The answer to a question, with the password written straight into bytes that `ask` wipes.
    fn reply(secret: &Secret) -> Vec<u8> {
        let mut b = Vec::with_capacity(secret.0.len() * 6 + 80);
        b.extend_from_slice(br#"{"type":"post_auth_message_response","response":""#);
        for c in &secret.0 {
            if matches!(c, b'"' | b'\\') {
                b.push(b'\\');
            }
            b.push(*c);
        }
        b.extend_from_slice(b"\"}");
        b
    }
    pub fn talk(s: &mut (impl io::Read + io::Write), user: &str, secret: Secret) -> io::Result<(bool, String)> {
        let text = |v: Value| v.to_string().into_bytes();
        let (mut a, mut said) = (ask(s, text(json!({"type": "create_session", "username": user})))?, String::new());
        // A password check asks a handful of things at most.
        for _ in 0..20 {
            let word = |k: &str| a[k].as_str().unwrap_or("").trim().to_owned();
            a = match (word("type").as_str(), word("auth_message_type").as_str()) {
                ("success", _) => {
                    let a = ask(s, text(json!({"type": "start_session", "cmd": [SESSION], "env": []})))?;
                    return Ok(if a["type"] == "success" { (true, String::new()) } else { (false, format!("The desktop did not start. {}", a["description"].as_str().unwrap_or(""))) });
                }
                ("auth_message", "secret") if !secret.0.is_empty() => ask(s, reply(&secret))?,
                ("auth_message", "info" | "error") => {
                    said = format!("{said} {}", word("auth_message")).trim().to_owned();
                    ask(s, text(json!({"type": "post_auth_message_response"})))?
                }
                (kind, _) => {
                    if kind == "error" && word("error_type") != "auth_error" {
                        said = word("description");
                    } else if kind == "auth_message" {
                        said = if secret.0.is_empty() { "Enter your password.".into() } else { "This account needs more than a password.".into() };
                    }
                    break;
                }
            };
        }
        ask(s, text(json!({"type": "cancel_session"})))?;
        Ok((false, said))
    }
    pub fn check(user: &CStr, secret: Secret) -> (bool, String) {
        let at = std::env::var_os("GREETD_SOCK").unwrap_or_default();
        UnixStream::connect(at).and_then(|mut s| talk(&mut s, &user.to_string_lossy(), secret)).unwrap_or_else(|e| (false, format!("The login service does not answer: {e}")))
    }
}

/// Who can log in: people, not services.
fn people() -> Vec<(CString, String)> {
    let mut all = vec![];
    unsafe {
        libc::setpwent();
        loop {
            let p = libc::getpwent();
            if p.is_null() {
                break;
            }
            let shell = CStr::from_ptr((*p).pw_shell).to_string_lossy();
            if (1000..60000).contains(&(*p).pw_uid) && !shell.ends_with("/nologin") && !shell.ends_with("/false") {
                all.push(names(p));
            }
        }
        libc::endpwent();
    }
    all
}
/// Who logged in last, in the login page's own folder.
fn last() -> std::path::PathBuf {
    theme::home().join("last-user")
}

/// Login name, and the name to show.
fn user() -> (CString, String) {
    unsafe {
        let p = libc::getpwuid(libc::getuid());
        if p.is_null() { Default::default() } else { names(p) }
    }
}
unsafe fn names(p: *const libc::passwd) -> (CString, String) {
    unsafe {
        let login = CStr::from_ptr((*p).pw_name).to_owned();
        let full = if (*p).pw_gecos.is_null() { String::new() } else { CStr::from_ptr((*p).pw_gecos).to_string_lossy().split(',').next().unwrap_or("").trim().to_owned() };
        let shown = if full.is_empty() { login.to_string_lossy().into_owned() } else { full };
        (login, shown)
    }
}

struct Screen {
    output: wl_output::WlOutput,
    surface: SessionLockSurface,
    size: (u32, u32),
    scale: i32,
    /// Wallpaper, glass, picture and name: everything that stays the same.
    still: Vec<u8>,
}

struct Lock {
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    compositor: CompositorState,
    shm: Shm,
    pool: SlotPool,
    qh: QueueHandle<Lock>,
    conn: Connection,
    handle: LoopHandle<'static, Lock>,
    lock: SessionLock,
    screens: Vec<Screen>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    paint: Painter,
    to: Sender<(bool, String)>,
    /// The login page and not the lock screen.
    greet: bool,
    people: Vec<(CString, String)>,
    who: usize,
    secret: Secret,
    checking: bool,
    caps: bool,
    said: String,
    clock: String,
    power: Option<(u8, bool)>,
    dirty: bool,
    exit: bool,
}

fn screen(greet: bool) {
    unsafe {
        libc::setlocale(libc::LC_ALL, c"".as_ptr());
        // Other programs of the same user cannot read the password from memory, and a crash does not write it to disk.
        libc::prctl(libc::PR_SET_DUMPABLE, 0);
    }
    let Ok(conn) = Connection::connect_to_env() else { exit(NO_SCREEN) };
    let Ok((globals, queue)) = registry_queue_init::<Lock>(&conn) else { exit(NO_SCREEN) };
    let qh = queue.handle();
    let Ok(lock) = SessionLockState::new(&globals, &qh).lock(&qh) else {
        eprintln!("fable-lock: this window manager cannot lock the screen");
        exit(NO_SCREEN)
    };
    let mut events: EventLoop<Lock> = EventLoop::try_new().expect("cannot create the event loop");
    let handle = events.handle();
    WaylandSource::new(conn.clone(), queue).insert(handle.clone()).expect("cannot listen to the window manager");
    let (to, answers) = channel();
    let _ = handle.insert_source(answers, |e, _, l| {
        if let Event::Msg(m) = e {
            l.answer(m)
        }
    });
    let _ = handle.insert_source(Timer::immediate(), |_, _, l| TimeoutAction::ToInstant(l.tick()));
    let shm = Shm::bind(&globals, &qh).expect("the window manager has no shared memory");
    let secret = Secret::new();
    // Keeps the password out of the swap file.
    unsafe { libc::mlock(secret.0.as_ptr().cast(), secret.0.capacity()) };
    let people = if greet { people() } else { vec![user()] };
    if people.is_empty() {
        eprintln!("fable-lock: nobody can log in here");
        exit(1)
    }
    let who = std::fs::read(last()).ok().filter(|_| greet).and_then(|l| people.iter().position(|p| p.0.as_bytes() == l)).unwrap_or(0);
    let mut l = Lock {
        registry: RegistryState::new(&globals),
        seats: SeatState::new(&globals, &qh),
        outputs: OutputState::new(&globals, &qh),
        compositor: CompositorState::bind(&globals, &qh).expect("the window manager has no compositor"),
        pool: SlotPool::new(1 << 20, &shm).expect("cannot allocate memory for pictures"),
        shm,
        qh,
        conn,
        handle,
        lock,
        screens: vec![],
        keyboard: None,
        pointer: None,
        paint: Painter::new(),
        to,
        greet,
        people,
        who,
        secret,
        checking: false,
        caps: false,
        said: String::new(),
        clock: String::new(),
        power: None,
        dirty: false,
        exit: false,
    };
    while !l.exit {
        if let Err(e) = events.dispatch(None, &mut l) {
            eprintln!("fable-lock: {e}");
            exit(1)
        }
        if std::mem::take(&mut l.dirty) {
            (0..l.screens.len()).for_each(|i| l.draw(i));
        }
    }
}

/// Places on a screen of this size, in points.
struct Plan {
    u: f32,
    time: Rect,
    face: Rect,
    field: Rect,
}
impl Plan {
    fn new(w: f32, h: f32) -> Self {
        let u = (h / 768.).clamp(0.7, 2.);
        let mid = |y: f32, a: f32, b: f32| Rect((w - a * u) / 2., y, a * u, b * u);
        Plan { u, time: mid(76. * u, 420., 150.), face: mid(h - 236. * u, 76., 76.), field: mid(h - 116. * u, 236., 38.) }
    }
    /// Shut Down and Restart, in the top left corner.
    fn power(&self) -> [Rect; 2] {
        [18., 98.].map(|x| Rect(x * self.u, 14. * self.u, 72. * self.u, 48. * self.u))
    }
    /// The arrows beside the picture.
    fn side(&self, way: f32) -> Rect {
        let d = 40. * self.u;
        Rect(self.face.0 + self.face.2 / 2. + way * 74. * self.u - d / 2., self.face.1 + self.face.3 / 2. - 15. * self.u, d, d)
    }
}

/// Bends the picture under a rounded piece of clear glass, most of all at its edge. All in pixels.
fn lens(px: &mut [u8], w: usize, h: usize, r: Rect) {
    let old = px.to_vec();
    let at = |x: f32, y: f32, c: usize| {
        let (x, y) = (x.clamp(0., w as f32 - 1.), y.clamp(0., h as f32 - 1.));
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1, fx, fy) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1), x.fract(), y.fract());
        let p = |x: usize, y: usize| old[(y * w + x) * 4 + c] as f32;
        (p(x0, y0) * (1. - fx) + p(x1, y0) * fx) * (1. - fy) + (p(x0, y1) * (1. - fx) + p(x1, y1) * fx) * fy
    };
    let round = r.3.min(r.2) / 2.;
    let (cx, cy, straight) = (r.0 + r.2 / 2., r.1 + r.3 / 2., (r.2 / 2. - round).max(0.));
    for y in (r.1.max(0.) as usize)..((r.1 + r.3).ceil() as usize).min(h) {
        for x in (r.0.max(0.) as usize)..((r.0 + r.2).ceil() as usize).min(w) {
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            // From the middle line of the pill to this pixel.
            let nx = dx - dx.clamp(-straight, straight);
            let far = nx.hypot(dy);
            let inside = round - far;
            let cover = (inside + 0.5).clamp(0., 1.);
            if cover == 0. {
                continue;
            }
            let (ux, uy) = if far > 0.01 { (nx / far, dy / far) } else { (0., 0.) };
            let bend = (1. - inside / round).clamp(0., 1.).powi(3) * round * 1.5;
            // Light falls from the top left; the rim catches it there and at the other end.
            let rim = (1. - (inside - 1.).abs() / 1.6).max(0.) * (0.25 + 0.55 * ((ux + uy) * std::f32::consts::FRAC_1_SQRT_2).abs());
            for c in 0..3 {
                let v = at(x as f32 - ux * bend, y as f32 - uy * bend, c);
                let v = v + (255. - v) * (0.1 + rim).min(1.);
                let i = (y * w + x) * 4 + c;
                px[i] = (old[i] as f32 * (1. - cover) + v * cover) as u8;
            }
        }
    }
}

/// Lays a drawing over a picture. Both have the size and byte order of the screen.
fn over(px: &mut [u8], top: &[u8]) {
    for (p, t) in px.chunks_exact_mut(4).zip(top.chunks_exact(4)).filter(|(_, t)| t[3] > 0) {
        let rest = 255 - t[3] as u32;
        for c in 0..3 {
            p[c] = (t[c] as u32 + (p[c] as u32 * rest + 127) / 255).min(255) as u8;
        }
    }
}

/// Dark words over a bright picture, white over a dark one, with a soft edge in the other colour.
fn ink(px: &[u8], w: usize, k: f32, r: Rect) -> (&'static str, &'static str) {
    let (mut sum, mut n) = (0u64, 1u64);
    for y in ((r.1 * k).max(0.) as usize..((r.1 + r.3) * k) as usize).step_by(4) {
        for x in ((r.0 * k).max(0.) as usize..(((r.0 + r.2) * k) as usize).min(w)).step_by(4) {
            if let Some(p) = px.get((y * w + x) * 4..(y * w + x) * 4 + 3) {
                sum += (p[0] as u64 * 7 + p[1] as u64 * 72 + p[2] as u64 * 21) / 100;
                n += 1;
            }
        }
    }
    if sum / n > 140 { ("#17181b", "#ffffff") } else { ("#ffffff", "#000000") }
}

impl Lock {
    fn add(&mut self, output: wl_output::WlOutput) {
        let surface = self.compositor.create_surface(&self.qh);
        let surface = self.lock.create_lock_surface(surface, &output, &self.qh);
        self.screens.push(Screen { output, surface, size: (0, 0), scale: 1, still: vec![] });
    }

    /// Returns when to look again. The clock stands still while the computer sleeps, so not only every minute.
    fn tick(&mut self) -> Instant {
        let now = Now::get();
        let (clock, power) = (now.clock(), hw::battery());
        self.dirty |= clock != self.clock || power != self.power;
        (self.clock, self.power) = (clock, power);
        until_next_minute(&now).min(Instant::now() + Duration::from_secs(5))
    }

    fn key(&mut self, e: KeyEvent) {
        if self.checking {
            return;
        }
        match e.keysym {
            Keysym::Return | Keysym::KP_Enter => return self.enter(),
            Keysym::Escape => self.secret.wipe(),
            Keysym::Tab | Keysym::Right | Keysym::Down => return self.next(1),
            Keysym::ISO_Left_Tab | Keysym::Left | Keysym::Up => return self.next(self.people.len() - 1),
            Keysym::BackSpace => self.secret.pop(),
            _ => match e.utf8.as_deref() {
                Some(s) if !s.is_empty() && !s.chars().any(char::is_control) => self.secret.push(s),
                _ => return,
            },
        }
        self.said.clear();
        self.dirty = true;
    }

    /// Somebody else logs in.
    fn next(&mut self, by: usize) {
        if self.people.len() > 1 && !self.checking {
            self.who = (self.who + by) % self.people.len();
            self.secret.wipe();
            self.said.clear();
            self.screens.iter_mut().for_each(|s| s.still.clear());
            self.dirty = true;
        }
    }

    fn click(&mut self, surface: &WlSurface, (x, y): (f64, f64)) {
        let Some(s) = self.screens.iter().find(|s| s.surface.wl_surface() == surface).filter(|_| self.greet) else { return };
        let (w, h) = (s.size.0 as f32, s.size.1 as f32);
        let plan = Plan::new(w, h);
        let hit = |r: Rect| (r.0..r.0 + r.2).contains(&(x as f32)) && (r.1..r.1 + r.3).contains(&(y as f32));
        let [off, again] = plan.power();
        if hit(off) || hit(again) {
            self.said = hw::out(if hit(off) { "systemctl poweroff" } else { "systemctl reboot" });
            self.dirty = true;
        } else if hit(plan.side(-1.)) {
            self.next(self.people.len() - 1);
        } else if hit(plan.side(1.)) || hit(plan.face) {
            self.next(1);
        }
    }

    fn enter(&mut self) {
        // Three wrong passwords block the account for a while, so an empty one only counts where the account has none.
        if self.secret.0.is_empty() && !self.greet && !hw::out("passwd -S").split_whitespace().nth(1).is_some_and(|s| s == "NP") {
            return;
        }
        let secret = std::mem::replace(&mut self.secret, Secret::new());
        unsafe { libc::mlock(self.secret.0.as_ptr().cast(), self.secret.0.capacity()) };
        let (login, to) = (self.people[self.who].0.clone(), self.to.clone());
        let check = if self.greet { greetd::check } else { pam::check };
        std::thread::spawn(move || to.send(check(&login, secret)));
        (self.checking, self.dirty) = (true, true);
        self.said.clear();
    }

    fn answer(&mut self, (fine, said): (bool, String)) {
        (self.checking, self.dirty) = (false, true);
        if fine && self.greet {
            let _ = std::fs::write(last(), self.people[self.who].0.as_bytes());
            // greetd waits for this program to end, and the window manager ends with it.
            exit(0)
        }
        if fine {
            self.lock.unlock();
            // The window manager has to hear it before this program ends.
            self.exit = self.conn.roundtrip().is_ok();
            return;
        }
        self.said = if said.is_empty() { "Wrong password. Try again.".into() } else { said };
    }

    /// Everything that stays the same, drawn once for each size.
    fn still(&mut self, w: u32, h: u32, k: f32) -> Vec<u8> {
        let (pw, ph) = (w * k as u32, h * k as u32);
        let (fw, fh) = (w as f32, h as f32);
        let plan = Plan::new(fw, fh);
        let mut px = vec![0; (pw * ph * 4) as usize];
        let mut s = Scene::<()>::default();
        s.rect(Rect(0., 0., fw, fh), 0., "#3b3550", 1.);
        let image = |s: &mut Scene<()>, p: &std::path::Path, r: Rect, more: &str| {
            let _ = write!(s.svg, r#"<image href="{}" x="{}" y="{}" width="{}" height="{}" preserveAspectRatio="xMidYMid slice"{more}/>"#, draw::escape(&p.to_string_lossy()), r.0, r.1, r.2, r.3);
        };
        if let Some(p) = theme::wallpaper() {
            image(&mut s, &p, Rect(0., 0., fw, fh), "");
        }
        self.paint.paint(&s, &mut px, pw, ph, k);
        let big = |r: Rect| Rect(r.0 * k, r.1 * k, r.2 * k, r.3 * k);
        lens(&mut px, pw as usize, ph as usize, big(plan.field));
        lens(&mut px, pw as usize, ph as usize, big(plan.face));

        let mut s = Scene::<()>::default();
        let Rect(x, y, d, _) = plan.face;
        let (login, name) = &self.people[self.who];
        let account = std::path::PathBuf::from("/var/lib/AccountsService/icons").join(login.to_string_lossy().as_ref());
        let face = [theme::home().join(".face"), theme::home().join(".face.icon"), account].into_iter().skip(if self.greet { 2 } else { 0 }).find(|p| p.is_file());
        let words = Rect(plan.field.0, y + d, plan.field.2, 40. * plan.u);
        let (color, edge) = ink(&px, pw as usize, k, words);
        if let Some(p) = face {
            let _ = write!(s.svg, r#"<clipPath id="f"><circle cx="{}" cy="{}" r="{}"/></clipPath>"#, x + d / 2., y + d / 2., d / 2. - 3.);
            image(&mut s, &p, plan.face, r#" clip-path="url(#f)""#);
        } else {
            let (color, _) = ink(&px, pw as usize, k, plan.face);
            s.glyph("person", x + d * 0.22, y + d * 0.2, d * 0.56, color, 0.95);
        }
        s.halo = Some((edge, 0.3));
        let name = self.paint.fit(name, 18. * plan.u, 700, fw * 0.6);
        s.text(At::Middle, fw / 2., y + d + 27. * plan.u, 18. * plan.u, 700, color, 1., &name);
        if self.greet {
            let mark = |s: &mut Scene<()>, r: Rect, name: &str, text: &str| {
                let (color, edge) = ink(&px, pw as usize, k, r);
                s.halo = Some((edge, 0.3));
                let size = 20. * plan.u;
                s.glyph(name, r.0 + (r.2 - size) / 2., r.1 + 5. * plan.u, size, color, 1.);
                s.text(At::Middle, r.0 + r.2 / 2., r.1 + 41. * plan.u, 12. * plan.u, 600, color, 1., text);
            };
            let [off, again] = plan.power();
            mark(&mut s, off, "power", "Shut Down");
            mark(&mut s, again, "restart", "Restart");
            if self.people.len() > 1 {
                mark(&mut s, plan.side(-1.), "left", "");
                mark(&mut s, plan.side(1.), "right", "");
            }
        }
        let mut top = vec![0; px.len()];
        self.paint.paint(&s, &mut top, pw, ph, k);
        over(&mut px, &top);
        px
    }

    fn draw(&mut self, i: usize) {
        let ((w, h), scale) = (self.screens[i].size, self.screens[i].scale);
        if w == 0 || h == 0 {
            return;
        }
        let k = scale as f32;
        let (pw, ph) = (w * scale as u32, h * scale as u32);
        if self.screens[i].still.len() != (pw * ph * 4) as usize {
            self.screens[i].still = self.still(w, h, k);
        }
        let (plan, fw) = (Plan::new(w as f32, h as f32), w as f32);
        let (u, mid, still) = (plan.u, fw / 2., &self.screens[i].still);
        let mut s = Scene::<()>::default();
        let ready = |s: &mut Scene<()>, r: Rect| {
            let (color, edge) = ink(still, pw as usize, k, r);
            s.halo = Some((edge, 0.3));
            color
        };
        let c = ready(&mut s, plan.time);
        s.text(At::Middle, mid, plan.time.1 + 24. * u, 23. * u, 600, c, 1., &Now::get().format(c"%A, %-d %B"));
        s.text(At::Middle, mid, plan.time.1 + 126. * u, 108. * u, 700, c, 1., self.clock.trim_end_matches(|c: char| !c.is_ascii_digit()));
        if let Some((p, charging)) = self.power {
            let c = ready(&mut s, Rect(fw - 90. * u, 10. * u, 80. * u, 24. * u));
            s.text(At::Right, fw - 20. * u, 28. * u, 14. * u, 600, c, 1., &format!("{p}%"));
            if charging {
                s.glyph("bolt", fw - 74. * u, 15. * u, 16. * u, c, 1.);
            }
        }
        let f = plan.field;
        let c = ready(&mut s, f);
        let n = self.secret.letters();
        if n == 0 {
            s.text(At::Middle, mid, f.1 + f.3 * 0.63, 14. * u, 500, c, 1., if self.checking { "Checking…" } else { "Enter password" });
        }
        // More letters than fit do not show.
        let (shown, step) = (n.min(14), 14.5 * u);
        for j in 0..shown {
            let _ = write!(s.svg, r#"<circle cx="{}" cy="{}" r="{}" fill="{c}"/>"#, mid + (j as f32 - (shown - 1) as f32 / 2.) * step, f.1 + f.3 / 2., 4.2 * u);
        }
        let said = [self.said.as_str(), if self.caps { "Caps Lock is on." } else { "" }].join(" ");
        if !self.checking && !said.trim().is_empty() {
            let c = ready(&mut s, Rect(mid - 150. * u, f.1 + f.3, 300. * u, 34. * u));
            let said = self.paint.fit(said.trim(), 14. * u, 600, fw * 0.8);
            s.text(At::Middle, mid, f.1 + f.3 + 25. * u, 14. * u, 600, c, 1., &said);
        }
        let Ok((buffer, canvas)) = self.pool.create_buffer(pw as i32, ph as i32, pw as i32 * 4, wl_shm::Format::Xrgb8888) else {
            return eprintln!("fable-lock: no memory to draw");
        };
        let mut top = vec![0; self.screens[i].still.len()];
        self.paint.paint(&s, &mut top, pw, ph, k);
        canvas.copy_from_slice(&self.screens[i].still);
        over(canvas, &top);
        let surface = self.screens[i].surface.wl_surface();
        surface.set_buffer_scale(scale);
        surface.damage_buffer(0, 0, pw as i32, ph as i32);
        if buffer.attach_to(surface).is_ok() {
            surface.commit();
        }
    }
}

impl SessionLockHandler for Lock {
    fn locked(&mut self, _: &Connection, _: &QueueHandle<Self>, _: SessionLock) {
        let _ = std::io::stdout().write_all(b"1").and_then(|_| std::io::stdout().flush());
    }
    fn finished(&mut self, _: &Connection, _: &QueueHandle<Self>, _: SessionLock) {
        exit(REFUSED)
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: SessionLockSurface, c: SessionLockSurfaceConfigure, _: u32) {
        if let Some(s) = self.screens.iter_mut().find(|s| s.surface.wl_surface() == surface.wl_surface()) {
            s.size = c.new_size;
            s.still.clear();
            self.dirty = true;
        }
    }
}

impl KeyboardHandler for Lock {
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

impl PointerHandler for Lock {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, p: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for e in events {
            match e.kind {
                // On the lock screen there is nothing to click, so the arrow stays out of sight.
                PointerEventKind::Enter { serial } if !self.greet => p.set_cursor(serial, None, 0, 0),
                PointerEventKind::Press { button: 0x110, .. } => self.click(&e.surface, e.position),
                _ => {}
            }
        }
    }
}

impl SeatHandler for Lock {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, c: Capability) {
        if c == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self.seats.get_keyboard_with_repeat(qh, &seat, None, self.handle.clone(), Box::new(|l, _, e| l.key(e))).ok();
        }
        if c == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seats.get_pointer(qh, &seat).ok();
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, c: Capability) {
        match c {
            Capability::Keyboard => drop(self.keyboard.take().map(|k| k.release())),
            Capability::Pointer => drop(self.pointer.take().map(|p| p.release())),
            _ => {}
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl CompositorHandler for Lock {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &WlSurface, scale: i32) {
        if let Some(s) = self.screens.iter_mut().find(|s| s.surface.wl_surface() == surface) {
            self.dirty |= s.scale != scale;
            s.scale = scale;
        }
    }
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: u32) {}
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for Lock {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.add(output)
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.screens.retain(|s| s.output != output);
    }
}

impl ShmHandler for Lock {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}
impl ProvidesRegistryState for Lock {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}
delegate_registry!(Lock);
delegate_dispatch2!(Lock);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_and_wipes_the_password() {
        let mut s = Secret::new();
        let place = s.0.as_ptr();
        ["a", "é", "€", "\n"].iter().for_each(|t| s.push(t));
        assert_eq!((s.letters(), s.0.len()), (3, 6));
        s.pop();
        assert_eq!(s.0, "aé".as_bytes());
        s.push(&"x".repeat(Secret::MOST));
        assert_eq!(s.letters(), 2, "too long is not taken");
        (0..5).for_each(|_| s.pop());
        assert_eq!(s.letters(), 0);
        s.push("secret");
        s.wipe();
        assert_eq!(unsafe { std::slice::from_raw_parts(place, 6) }, [0; 6]);
        assert_eq!(s.0.as_ptr(), place, "it never moved");
    }
    /// Asks the real password check: `FABLE_USER=… FABLE_PASSWORD=… cargo test -- --ignored`. Meant for a throwaway user.
    #[test]
    #[ignore]
    fn system_check() {
        let var = |n| std::env::var(n).unwrap();
        let ask = |p: &str| {
            let mut s = Secret::new();
            s.push(p);
            unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0) };
            pam::check(&CString::new(var("FABLE_USER")).unwrap(), s)
        };
        assert!(!ask("certainly wrong").0);
        assert!(ask(&var("FABLE_PASSWORD")).0);
        // Three mistakes block the account, and the system says so.
        let said: Vec<_> = (0..4).map(|_| ask("certainly wrong")).collect();
        println!("{said:?}");
        assert!(!ask(&var("FABLE_PASSWORD")).0);
        assert!(said[3].1.contains("account is locked"));
    }
    #[test]
    fn talks_to_greetd() {
        use std::{io::Read, os::unix::net::UnixStream};
        // What greetd says in turn, what it should hear, and how that ends.
        let run = |says: &[&str], password: &str| {
            let (mut here, mut there) = UnixStream::pair().unwrap();
            let says: Vec<String> = says.iter().map(|s| s.to_string()).collect();
            let greetd = std::thread::spawn(move || {
                says.iter().map(|s| {
                    let mut n = [0; 4];
                    there.read_exact(&mut n).unwrap();
                    let mut b = vec![0; u32::from_ne_bytes(n) as usize];
                    there.read_exact(&mut b).unwrap();
                    there.write_all(&(s.len() as u32).to_ne_bytes()).unwrap();
                    there.write_all(s.as_bytes()).unwrap();
                    serde_json::from_slice::<serde_json::Value>(&b).unwrap()
                }).collect::<Vec<_>>()
            });
            let mut s = Secret::new();
            s.push(password);
            let end = greetd::talk(&mut here, "asha", s).unwrap();
            (end, greetd.join().unwrap())
        };
        let (ok, ask) = (r#"{"type":"success"}"#, r#"{"type":"auth_message","auth_message_type":"secret","auth_message":"Password:"}"#);
        let (end, heard) = run(&[ok.replace("success", "auth_message").replace('}', r#","auth_message_type":"info","auth_message":"Hi"}"#).as_str(), ask, ok, ok], r#"a"\é"#);
        assert!(end.0);
        assert_eq!((heard[0]["username"].as_str(), heard[2]["response"].as_str(), heard[3]["type"].as_str()), (Some("asha"), Some(r#"a"\é"#), Some("start_session")));
        let (end, heard) = run(&[ask, r#"{"type":"error","error_type":"auth_error","description":"AUTH_ERR"}"#, ok], "no");
        assert_eq!((end, heard[2]["type"].as_str()), ((false, String::new()), Some("cancel_session")));
        // Nothing typed is no wrong password.
        let (end, heard) = run(&[ask, ok], "");
        assert_eq!((end.0, heard[1]["type"].as_str()), (false, Some("cancel_session")));
    }
    #[test]
    fn glass_stays_in_the_picture() {
        let mut px = vec![100; 60 * 40 * 4];
        lens(&mut px, 60, 40, Rect(-5., 10., 80., 38.));
        assert_eq!(px[0], 100);
        assert!(px[(30 * 60 + 30) * 4] > 100);
    }
}
