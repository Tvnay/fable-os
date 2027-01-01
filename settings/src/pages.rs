//! What each page shows, and what happens when something on it is changed.
//! A page is a list of rows. Everything here runs on the worker thread and may be slow.
use crate::{bluetooth, conf::{self, Field}, doors, drivers, drives, hw, mic::{self, Mic}, radio, theme::{self, data_dirs}, places};
pub use crate::radio::{Done, run};
use serde_json::Value;
use std::{fs, path::{Path, PathBuf}, process::{Command, Stdio}, sync::Mutex, time::Duration};
use zbus::{blocking::{Connection, Proxy}, zvariant::{ObjectPath, OwnedObjectPath}};

pub const PAGES: [(&str, &str); 18] = [
    ("wifi", "Wi-Fi"), ("bluetooth", "Bluetooth"), ("appearance", "Appearance"), ("island", "Dynamic Island"), ("animations", "Animations"), ("display", "Display"), ("sound", "Sound"), ("notifications", "Notifications"),
    ("battery", "Battery"), ("input", "Keyboard & Mouse"), ("access", "Accessibility"), ("apps", "Default Apps"), ("users", "Users"), ("firewall", "Firewall"), ("drives", "Drives"), ("datetime", "Date & Language"), ("updates", "Updates"), ("about", "About"),
];
/// What the search finds besides the names of the pages: page, setting, and other words for it.
const FIND: [(&str, &str, &str); 60] = [
    ("wifi", "Join a network", "internet password connect wireless hotspot"), ("wifi", "Forget a network", "internet remove"),
    ("wifi", "Hidden network", "join name internet"), ("bluetooth", "Pair a device", "headphones earbuds mouse connect"),
    ("appearance", "Theme", "colour color accent dark"), ("appearance", "Wallpaper", "background picture desktop photo"), ("appearance", "Dock size", "icons bigger smaller taskbar"),
    ("appearance", "Widgets", "clock calendar desktop"), ("appearance", "Put widgets back", "move position reset"), ("appearance", "Weather", "city forecast temperature"),
    ("island", "Glass style", "clear frosted black transparent notch"), ("island", "Blackness", "opacity transparent dark notch"), ("island", "While sound plays", "music wave bars visualiser audio"),
    ("island", "Show charging", "battery notch"), ("island", "Show calls", "microphone phone meeting notch"), ("island", "Timer", "alarm minutes countdown"),
    ("animations", "Jelly windows", "wobble wiggle move effect"), ("animations", "Minimise", "genie pour dock effect minimize"), ("animations", "Maximise", "effect maximize fullscreen"),
    ("animations", "Open and close windows", "effect launch"), ("animations", "Speed", "slow fast effect"), ("animations", "Welcome writing", "hello login fable start"),
    ("display", "Brightness", "light screen dim"), ("display", "Resolution", "screen monitor size refresh rate hz"), ("display", "Scale", "bigger text zoom"), ("display", "Rotation", "turn screen"),
    ("display", "Night light", "warm blue eyes sleep yellow evening"),
    ("sound", "Volume", "speaker loud mute headphones output"), ("sound", "Microphone", "input mute"), ("sound", "Clear voice", "echo cancelling background noise suppression microphone call"), ("sound", "Hear yourself", "microphone test record"),
    ("notifications", "Focus", "do not disturb silent quiet"),
    ("battery", "Power mode", "saver balanced plus ultra performance speed"), ("battery", "Lock the screen", "timeout idle minutes password"), ("battery", "Battery health", "capacity charge"),
    ("input", "Keyboard layout", "language typing"), ("input", "Key repeat", "delay speed typing"), ("input", "Touchpad", "tap click scrolling gestures"), ("input", "Mouse", "pointer speed left handed scrolling"),
    ("access", "Screen reader", "blind read aloud speak voice orca"), ("access", "Reading speed", "voice slow fast"), ("access", "Zoom", "magnify bigger"),
    ("apps", "Default browser", "web links open"), ("apps", "Open files with", "pdf photos music video documents word docx excel xlsx spreadsheet powerpoint presentation office"),
    ("users", "Password", "account change login"), ("users", "Add an account", "person family user"),
    ("firewall", "Fable Firewall", "security block ufw network protection"), ("firewall", "Let an app in", "port allow open door server"),
    ("drives", "Fable Partition Manager", "disk hard drive ssd usb stick"), ("drives", "Erase a USB stick", "format clean drive"), ("drives", "New partition", "divide disk"), ("drives", "Change the size of a partition", "resize shrink grow bigger smaller"),
    ("about", "Graphics driver", "nvidia card video"), ("about", "Wi-Fi driver", "broadcom"),
    ("datetime", "Time zone", "clock city region"), ("datetime", "Set the time by itself", "clock internet automatic"), ("datetime", "Language", "locale region format translate"),
    ("updates", "Check for updates", "upgrade new version packages undo go back"),
    ("about", "Computer name", "host rename"), ("about", "Memory and processor", "ram cpu version system info"),
];
/// Place in `PAGES` and what to call it, best first.
pub fn search(query: &str) -> Vec<(usize, &'static str)> {
    let q = query.trim().to_lowercase();
    let words: Vec<&str> = q.split_whitespace().collect();
    if words.is_empty() { return vec![] }
    let place = |id: &str| PAGES.iter().position(|p| p.0 == id);
    let all = PAGES.iter().map(|p| (p.0, p.1, "")).chain(FIND);
    let mut hits: Vec<(u8, usize, &str)> = all.filter_map(|(id, name, more)| {
        let i = place(id)?;
        let (low, more) = (name.to_lowercase(), format!("{} {more}", PAGES[i].1.to_lowercase()));
        if !words.iter().all(|w| low.contains(w) || more.split(' ').any(|m| m.starts_with(w))) { return None }
        Some((if low.starts_with(&q) { 0 } else if words.iter().all(|w| low.contains(w)) { 1 } else { 2 }, i, name))
    }).collect();
    hits.sort_by_key(|h| h.0);
    hits.into_iter().map(|h| (h.1, h.2)).take(14).collect()
}

/// Settings with a list to pick from: file, and each choice with what is written for it. The first is the usual one.
const PICKS: [(&str, &[(&str, &str)]); 6] = [
    ("island-glass", &[("Black", ""), ("Clear glass", "clear"), ("Frosted glass", "frosted")]),
    ("island-wave", &[("Flowing wave", "wave"), ("Bars", "bars"), ("Nothing", "off")]),
    ("minimise-effect", &[("Pour into the dock", "genie"), ("Shrink", "scale"), ("None", "off")]),
    ("speak-speed", &[("Normal", "175"), ("Slow", "130"), ("Fast", "260"), ("Very fast", "360")]),
    ("night-hours", &[("8 pm to 6 am", "20-6"), ("10 pm to 7 am", "22-7"), ("Always", "0-24")]),
    ("animation-speed", &[("Normal", "normal"), ("Slow", "slow"), ("Fast", "fast")]),
];
fn pick(file: &str, title: &str, sub: &str) -> Row {
    let list = PICKS.iter().find(|p| p.0 == file).map_or(&[][..], |p| p.1);
    let now = conf::text(file);
    choice(&format!("pick|{file}"), title, sub, list.iter().map(|l| l.0), list.iter().position(|l| l.1 == now).unwrap_or(0))
}
fn switch(file: &str, title: &str, sub: &str) -> Row { toggle(&format!("switch|{file}"), title, sub, conf::flag(file, true)) }

fn island() -> Rows {
    vec![
        pick("island-glass", "Glass style", "Clear glass bends what is behind it, frosted glass blurs it").head("Look"),
        slider("island-opacity", "Blackness", conf::text("island-opacity").parse::<f32>().unwrap_or(100.) / 100.),
        pick("island-wave", "While sound plays", ""),
        switch("island-charging", "Show charging", "When the charger is plugged in").head("What it shows"),
        switch("island-calls", "Show calls", "While an app uses the microphone"),
        button("timer", "Timer", "You can also click the island to start one", "Start…").head("Timer").ask("How many minutes?".into(), "", "Start", Some("5"), false),
    ]
}
fn animations() -> Rows {
    vec![
        switch("jelly", "Jelly windows", "Windows wobble when you move them").head("Windows"),
        pick("minimise-effect", "Minimise", "How a window goes to its icon in the dock, and comes back"),
        switch("maximise-effect", "Maximise", "Windows glide to their new size"),
        switch("open-effect", "Open and close windows", "Windows grow into place and fade away"),
        pick("animation-speed", "Speed", ""),
        switch("welcome", "Welcome writing", "Writes “fable” in glass over your wallpaper after you log in").head("Login"),
    ]
}

/// Pages where things change by themselves: devices come and go, volume keys are pressed.
pub fn is_live(page: usize) -> bool { matches!(PAGES[page].0, "wifi" | "bluetooth" | "display" | "sound" | "battery" | "updates" | "firewall") }

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kind { #[default] Info, Toggle, Slider, Choice, Button }
/// A question before a button does its work. The answer becomes the button's value; with a `name`, a line asked first, it has two lines.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ask { pub title: String, pub text: String, pub button: String, pub field: Option<String>, pub secret: bool, pub name: &'static str }
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub id: String, pub head: String, pub title: String, pub sub: String, pub kind: Kind, pub on: bool, pub value: f32,
    pub choices: Vec<String>, pub pick: usize, pub button: String, pub ask: Option<Ask>, pub second: String, pub second_ask: Option<Ask>, pub third: String, pub third_ask: Option<Ask>,
    /// A colour in front of the title, and a bar above the row: where each piece starts, its share, colour and name.
    pub dot: usize, pub bar: Vec<(f32, f32, usize, String)>,
}
type Rows = Vec<Row>;

fn info(title: &str, sub: &str) -> Row { Row { title: title.into(), sub: sub.into(), ..Default::default() } }
fn toggle(id: &str, title: &str, sub: &str, on: bool) -> Row { Row { id: id.into(), title: title.into(), sub: sub.into(), kind: Kind::Toggle, on, ..Default::default() } }
/// `value` is 0..1.
fn slider(id: &str, title: &str, value: f32) -> Row { Row { id: id.into(), title: title.into(), kind: Kind::Slider, value: value.clamp(0., 1.), ..Default::default() } }
fn choice<S: Into<String>>(id: &str, title: &str, sub: &str, choices: impl IntoIterator<Item = S>, pick: usize) -> Row { Row { id: id.into(), title: title.into(), sub: sub.into(), kind: Kind::Choice, choices: choices.into_iter().map(Into::into).collect(), pick, ..Default::default() } }
fn button(id: &str, title: &str, sub: &str, button: &str) -> Row { Row { id: id.into(), title: title.into(), sub: sub.into(), kind: Kind::Button, button: button.into(), ..Default::default() } }
impl Row {
    fn head(mut self, head: &str) -> Self { self.head = head.into(); self }
    fn ask(mut self, title: String, text: &str, button: &str, field: Option<&str>, secret: bool) -> Self { self.ask = Some(Ask { title, text: text.into(), button: button.into(), field: field.map(Into::into), secret, name: "" }); self }
    fn name(mut self, label: &'static str) -> Self { if let Some(a) = &mut self.ask { a.name = label } self }
    fn second(mut self, button: &str, title: String, text: &str) -> Self { self.second = button.into(); self.second_ask = Some(Ask { title, text: text.into(), button: button.into(), ..Default::default() }); self }
}
fn head_first(mut rows: Rows, head: &str) -> Rows { if let Some(r) = rows.first_mut() { r.head = head.into() } rows }

/// Runs a program without a shell and gives back what it printed, or why it failed.
fn get(args: &[&str]) -> String { run(args).unwrap_or_default() }
/// Starts a program that stays open after this one.
fn open(args: &[&str]) -> Done {
    let mut c = Command::new(args[0]).args(&args[1..]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| format!("{}: {e}", args[0]))?;
    std::thread::spawn(move || c.wait());
    Ok(String::new())
}
fn done(r: Done) -> Done { r.map(|_| String::new()) }
/// Tells the shell to read its files again. Outside the Fable session there is none, and that is fine.
fn tell_shell(words: &[&str]) { let _ = run(&[&["fable-shell"], words].concat()); }
fn on(v: &str) -> bool { v == "1" }

pub struct Sys { pub system: Option<Connection>, cities: Vec<[String; 3]>, format: usize }
static UPDATES: Mutex<Option<Result<Vec<String>, String>>> = Mutex::new(None);

impl Sys {
    pub fn new() -> Self { Sys { system: Connection::system().ok(), cities: vec![], format: 0 } }
    fn bus(&self) -> Result<&Connection, String> { self.system.as_ref().ok_or_else(|| "The system bus cannot be reached".into()) }

    pub fn read(&self, page: usize) -> Rows {
        match PAGES[page].0 {
            "wifi" => wifi_page(),
            "bluetooth" => bluetooth(),
            "appearance" => self.appearance(),
            "island" => island(),
            "animations" => animations(),
            "display" => display(),
            "sound" => sound(),
            "notifications" => vec![
                toggle("focus", "Focus", "Notifications stay away until you turn this off", conf::flag("focus", false)),
                button("test", "Test", "Shows a notification in the Dynamic Island", "Show"),
            ],
            "battery" => self.battery(),
            "input" => input(),
            "access" => vec![
                toggle("switch|screen-reader", "Screen reader", "Reads aloud what you are on. Super Alt S turns it on and off anywhere", conf::flag("screen-reader", false)).head("Hearing the screen"),
                pick("speak-speed", "Reading speed", ""),
                info("Zoom", "Super and + or − make everything bigger or smaller").head("Seeing the screen"),
            ],
            "apps" => apps(),
            "users" => self.users(),
            "firewall" => firewall(),
            "drives" => self.drives(),
            "datetime" => datetime(),
            "updates" => updates(),
            _ => about(),
        }
    }

    /// `v` is "1" or "0" for a switch, 0..1 for a slider, the place in the list for a choice, and the answer for a button.
    pub fn act(&mut self, id: &str, v: &str) -> Done {
        let (id, x) = id.split_once('|').unwrap_or((id, ""));
        let percent = || format!("{}%", (v.parse::<f32>().unwrap_or(0.) * 100.).round());
        let pick = v.parse::<usize>().unwrap_or(0);
        match id {
            "wifi" => done(run(&["nmcli", "radio", "wifi", if on(v) { "on" } else { "off" }])),
            "wifi-look" => { let _ = run(&["nmcli", "dev", "wifi", "rescan"]); Ok(String::new()) }
            "wifi-up" => done(run(&["nmcli", "--wait", "30", "con", "up", "uuid", x])),
            "wifi-down" => done(run(&["nmcli", "con", "down", "uuid", x])),
            "wifi-forget" => done(run(&["nmcli", "con", "delete", "uuid", x])),
            "wifi-open" => done(run(&["nmcli", "--wait", "30", "dev", "wifi", "connect", x])),
            "wifi-new" => radio::connect(self.bus()?, x, radio::Login { password: v, ..Default::default() }),
            "wifi-work" => {
                let (user, password) = v.split_once('\n').unwrap_or((v, ""));
                if user.trim().is_empty() || password.is_empty() { return Err("This network needs a user name and a password".into()) }
                radio::connect(self.bus()?, x, radio::Login { user: user.trim(), password, hidden: false })
            }
            "wifi-hidden" => { let (name, password) = v.split_once('\n').unwrap_or((v, "")); radio::connect(self.bus()?, name, radio::Login { password, hidden: true, ..Default::default() }) }

            "bt" => {
                if on(v) { let _ = run(&["rfkill", "unblock", "bluetooth"]); }
                done(run(&["bluetoothctl", "power", if on(v) { "on" } else { "off" }]))
            }
            "bt-scan" => { let _ = run(&["bluetoothctl", "--timeout", "8", "scan", "on"]); Ok(String::new()) }
            "bt-up" => done(run(&["bluetoothctl", "connect", x])).map_err(|_| "It did not answer. Is it switched on and close by?".into()),
            "bt-down" => done(run(&["bluetoothctl", "disconnect", x])),
            "bt-forget" => done(run(&["bluetoothctl", "remove", x])),
            "bt-pair" => bluetooth::pair(x),

            "picture" => { conf::save("wallpaper", x)?; tell_shell(&["wallpaper", x]); Ok(String::new()) }
            // A theme brings its own wallpaper; without one of one's own the shell shows that.
            "theme" => { conf::save("theme", x)?; conf::save("wallpaper", "")?; tell_shell(&["reload"]); Ok(String::new()) }
            "picture-pick" => {
                // Cancel is an answer too.
                let Ok(f) = run_long(&["fable-files", "--pick", "open", "--title", "Choose a wallpaper", "--button", "Use", "--suit", "image/png image/jpeg", &pictures_dir().to_string_lossy()]).map(|f| f.trim_end_matches('\0').to_owned()) else { return Ok(String::new()) };
                if f.is_empty() { Ok(f) } else { self.act(&format!("picture|{f}"), "") }
            }
            "dock" => { conf::save("dock-size", &format!("{}", (DOCK.0 + v.parse::<f32>().unwrap_or(0.5) * (DOCK.1 - DOCK.0)).round()))?; tell_shell(&["reload"]); Ok(String::new()) }
            "widgets" => { conf::save("widgets", if on(v) { "on" } else { "off" })?; tell_shell(&["reload"]); Ok(String::new()) }
            "widgets-home" => { conf::save("widget-places", "")?; tell_shell(&["reload"]); Ok(String::new()) }
            "switch" => { conf::save(x, if on(v) { "on" } else { "off" })?; tell_shell(&["reload"]); Ok(String::new()) }
            "pick" => {
                let p = PICKS.iter().find(|p| p.0 == x).ok_or("Unknown setting")?;
                conf::save(x, p.1[pick.min(p.1.len() - 1)].1)?;
                // Glass cannot be seen through black, and black should be black.
                if x == "island-glass" { conf::save("island-opacity", if pick == 0 { "100" } else { "25" })? }
                tell_shell(&["reload"]);
                Ok(String::new())
            }
            "night-light" => { conf::save(id, if on(v) { "on" } else { "off" })?; tell_shell(&["reload"]); Ok(String::new()) }
            "night-warmth" => { conf::save(id, percent().trim_end_matches('%'))?; tell_shell(&["reload"]); Ok(String::new()) }
            "island-opacity" => { conf::save(id, &format!("{}", (v.parse::<f32>().unwrap_or(1.).clamp(0., 1.) * 100.).round()))?; tell_shell(&["reload"]); Ok(String::new()) }
            "timer" => match v.trim().parse::<u32>() {
                Ok(m @ 1..=1440) => { run(&["fable-shell", "timer", &m.to_string()]).map_err(|_| "The timer needs the Fable desktop".to_owned())?; Ok(format!("The timer rings in {m} min")) }
                _ => Err("Type a number of minutes, up to 1440".into()),
            },
            "city-find" => {
                if v.trim().is_empty() { self.cities.clear(); return Ok(String::new()) }
                let text = run(&["curl", "-sfG", "-m", "15", "--data-urlencode", &format!("name={}", v.trim()), "https://geocoding-api.open-meteo.com/v1/search?count=6&format=json"]).map_err(|_| "The list of cities could not be reached".to_owned())?;
                self.cities = cities(&text);
                if self.cities.is_empty() { Err(format!("No city called {} was found", v.trim())) } else { Ok(String::new()) }
            }
            "city" => {
                let Some(c) = self.cities.get(x.parse::<usize>().unwrap_or(99)) else { return Ok(String::new()) };
                conf::save("weather", &format!("{}\n{}\n{}", c[0].split(',').next().unwrap_or(""), c[1], c[2]))?;
                self.cities.clear();
                tell_shell(&["reload"]);
                Ok(String::new())
            }

            "bright" => { hw::set_bright(self.bus()?, v.parse::<f32>().unwrap_or(1.).max(0.02)); Ok(String::new()) }
            "mode" => { let m = modes(&screens()?, x).into_iter().nth(pick).ok_or("The screen is gone")?; done(run(&["wlr-randr", "--output", x, "--mode", &m.1])) }
            "scale" => done(run(&["wlr-randr", "--output", x, "--scale", SCALES[pick.min(SCALES.len() - 1)].1])),
            "turn" => done(run(&["wlr-randr", "--output", x, "--transform", TURNS[pick.min(3)].1])),

            "out" => { let l = devices("sinks"); done(run(&["pactl", "set-default-sink", &l.get(pick).ok_or("It is gone")?.0])) }
            "in" => {
                let from = microphones().into_iter().nth(pick).ok_or("It is gone")?.0;
                match Mic::load() { Some(m) => done(Mic { from, ..m }.save()), None => done(run(&["pactl", "set-default-source", &from])) }
            }
            "mic" => match Mic::load() {
                Some(m) => done(m.off()),
                None => done(Mic { from: get(&["pactl", "get-default-source"]), noise: true, level: false }.save()),
            },
            "mic-noise" => { let m = Mic::load().ok_or("Clear voice is off")?; done(Mic { noise: on(v), ..m }.save()) }
            "mic-level" => { let m = Mic::load().ok_or("Clear voice is off")?; done(Mic { level: on(v), ..m }.save()) }
            "mic-try" => done(mic::try_it()),
            "out-vol" => done(run(&["pactl", "set-sink-volume", x, &percent()])),
            "in-vol" => done(run(&["pactl", "set-source-volume", x, &percent()])),
            "out-mute" => done(run(&["pactl", "set-sink-mute", "@DEFAULT_SINK@", v])),
            "in-mute" => done(run(&["pactl", "set-source-mute", "@DEFAULT_SOURCE@", v])),

            "focus" => { conf::save("focus", if on(v) { "on" } else { "off" })?; tell_shell(&["reload"]); Ok(String::new()) }
            "test" => done(run(&["notify-send", "-a", "Fable Settings", "-i", "fable-settings", "Hello from Fable OS", "This is what a notification looks like."])),

            "power" => { hw::set_mode(self.system.as_ref(), hw::Mode::ALL[pick.min(2)]); if hw::mode(self.system.as_ref()) == hw::Mode::ALL[pick.min(2)] { Ok(String::new()) } else { Err("The power mode did not change".into()) } }
            "lock" => {
                conf::save("lock-minutes", LOCKS[pick.min(LOCKS.len() - 1)].1)?;
                // The session starts it again with the new time.
                let _ = run(&["pkill", "-x", "-u", &uid().to_string(), "swayidle"]);
                Ok(String::new())
            }

            "layout" => { let l = places::layouts(); let mut k = conf::Keyboard::load(); k.layout = l.get(pick).ok_or("Unknown layout")?.0.clone(); k.save() }
            "delay" => { let mut k = conf::Keyboard::load(); k.delay = (200. + v.parse::<f32>().unwrap_or(0.5) * 800.) as u32; k.save() }
            "rate" => { let mut k = conf::Keyboard::load(); k.rate = (10. + v.parse::<f32>().unwrap_or(0.4) * 50.) as u32; k.save() }
            "pad-natural" => conf::set_pointer(true, Field::Natural(on(v))),
            "pad-tap" => conf::set_pointer(true, Field::Tap(on(v))),
            "pad-typing" => conf::set_pointer(true, Field::Typing(on(v))),
            "pad-speed" => conf::set_pointer(true, Field::Speed(v.parse::<f64>().unwrap_or(0.5) * 2. - 1.)),
            "mouse-natural" => conf::set_pointer(false, Field::Natural(on(v))),
            "mouse-left" => conf::set_pointer(false, Field::Left(on(v))),
            "mouse-speed" => conf::set_pointer(false, Field::Speed(v.parse::<f64>().unwrap_or(0.5) * 2. - 1.)),

            "app" => {
                let c = CLASSES.iter().find(|c| c.0 == x).ok_or("Unknown kind of file")?;
                let app = offered(c.1[0], &installed()).into_iter().nth(pick).ok_or("The app is gone")?;
                if app.is_empty() { return Ok(String::new()) }
                for kind in c.1 { run(&["gio", "mime", kind, &app])?; }
                Ok(String::new())
            }

            "name" => {
                let v = v.trim();
                if v.is_empty() { return Err("A name needs at least one letter".into()) }
                self.account(&format!("/org/freedesktop/Accounts/User{}", uid()))?.call::<_, _, ()>("SetRealName", &(v,)).map_err(why)?;
                Ok(String::new())
            }
            "password" => open(&["trident", "--hold", "-e", "passwd"]),
            "user-new" => {
                let v = v.trim();
                if !valid_user(v) { return Err("Use small letters, digits, - and _ only, starting with a letter".into()) }
                let p = Proxy::new(self.bus()?, "org.freedesktop.Accounts", "/org/freedesktop/Accounts", "org.freedesktop.Accounts").map_err(why)?;
                // 0 is an ordinary account, 1 an administrator.
                let _: OwnedObjectPath = p.call("CreateUser", &(v, v, 0i32)).map_err(why)?;
                open(&["trident", "--hold", "-e", "pkexec", "passwd", v])?;
                Ok(format!("{v} was added. Type a password for it in the terminal; the account cannot be used before that."))
            }

            "fw" => doors::switch(on(v)),
            "fw-open" => { let (ports, name) = x.split_once('|').unwrap_or((x, "")); doors::open(ports, name) }
            "fw-close" => doors::close(x),
            "fw-new" => { let (name, port) = v.split_once('\n').unwrap_or(("", v)); doors::open(port.trim(), name.trim()) }

            "drive-format" => { self.format = pick; Ok(String::new()) }
            "part-new" | "part-erase" | "part-delete" | "part-size" | "disk-erase" => drives::change(self.bus()?, id, x, v, drives::FORMATS[self.format.min(drives::FORMATS.len() - 1)].1),
            "driver" => open(&["fable-store", "show", "r", x]),

            "ntp" => done(run_long(&["timedatectl", "set-ntp", if on(v) { "true" } else { "false" }])),
            "zone" => done(run_long(&["timedatectl", "set-timezone", &zones().get(pick).ok_or("Unknown time zone")?.0])).inspect(|_| tell_shell(&["reload"])),
            "clock" => done(run_long(&["timedatectl", "set-time", v.trim()])).map_err(|_| "Write the time like 2027-01-31 18:05".into()),
            "language-new" if pick == 0 => Ok(String::new()),
            "language" | "language-new" => {
                let pick = if id == "language" { pick } else { pick - 1 };
                let l = places::locales();
                let me = std::env::current_exe().map_err(|e| e.to_string())?;
                run_long(&["pkexec", &me.to_string_lossy(), "--language", &l.get(pick).ok_or("Unknown language")?.0])?;
                Ok("Log out and in again to see everything in the new language.".into())
            }

            "look" => { look_for_updates(); Ok(String::new()) }
            "store" => open(&["fable-store", "updates"]),
            "undo-keep" => done(run_long(&["pkexec", "/usr/lib/fable-os/fable-undo", "keep"])).map(|_| "Done. Restart to use it as the normal system.".into()),
            "host" => {
                let v = v.trim();
                if v.is_empty() || v.len() > 63 || v.starts_with('-') || !v.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') { return Err("Use letters, digits and - only".into()) }
                done(run_long(&["hostnamectl", "set-hostname", v]))
            }
            _ => Err(format!("Nothing to do for {id}")),
        }
    }

    fn appearance(&self) -> Rows {
        let mut r = vec![
            button("picture-pick", "Another picture", "PNG or JPEG", "Choose…"),
            slider("dock", "Dock size", (conf::text("dock-size").parse().unwrap_or(42.) - DOCK.0) / (DOCK.1 - DOCK.0)).head("Desktop"),
            toggle("widgets", "Widgets", "Clock, calendar and weather on the desktop. Drag one to move it", conf::flag("widgets", true)),
            button("widgets-home", "Put widgets back", "To the top left corner", "Put back"),
        ];
        let place = conf::text("weather").lines().next().unwrap_or("").to_owned();
        r.push(button("city-find", "Weather", if place.is_empty() { "No city yet" } else { &place }, "Change…").head("Weather")
            .ask("Which city?".into(), "The name is looked up at open-meteo.com, which also sends the forecast.", "Search", Some(""), false));
        r.extend(self.cities.iter().enumerate().map(|(i, c)| button(&format!("city|{i}"), &c[0], "", "Use")));
        r
    }

    fn battery(&self) -> Rows {
        let mut r = vec![];
        if let Some((p, charging)) = hw::battery() {
            let up = get(&["sh", "-c", "upower -i $(upower -e | grep -m1 BAT)"]);
            let f = |k: &str| up.lines().find_map(|l| l.trim().strip_prefix(k)?.strip_prefix(':')).map(|v| v.trim().to_owned());
            let state = match (f("time to empty"), f("time to full")) { (Some(t), _) => format!("{t} left"), (_, Some(t)) => format!("Full in {t}"), _ if charging => "Plugged in".into(), _ => "On battery".into() };
            r.push(info(&format!("{p}%"), &state));
            if let Some(h) = f("capacity") { r.push(info("Health", &format!("Holds {h} of what it held when new{}", f("charge-cycles").filter(|c| c != "N/A").map_or(String::new(), |c| format!(", after {c} charges"))))) }
        }
        let m = hw::mode(self.system.as_ref());
        r.push(choice("power", "Power mode", "Plus Ultra is fastest, Power saver lasts longest", hw::Mode::ALL.map(|m| m.name()), m as usize).head("Power"));
        let now = conf::text("lock-minutes");
        r.push(choice("lock", "Lock the screen", "When you have not touched anything for a while", LOCKS.map(|l| l.0), LOCKS.iter().position(|l| l.1 == now).unwrap_or(2)));
        r
    }

    fn account<'a>(&'a self, path: &str) -> Result<Proxy<'a>, String> {
        Proxy::new(self.bus()?, "org.freedesktop.Accounts", ObjectPath::try_from(path.to_owned()).map_err(|e| e.to_string())?, "org.freedesktop.Accounts.User").map_err(why)
    }
    fn users(&self) -> Rows {
        let list = || -> Result<Vec<(u64, String, String, bool)>, String> {
            let p = Proxy::new(self.bus()?, "org.freedesktop.Accounts", "/org/freedesktop/Accounts", "org.freedesktop.Accounts").map_err(why)?;
            // The service only lists people who have logged in or were made with it; the own account always counts.
            let _: Result<OwnedObjectPath, _> = p.call("FindUserById", &(uid() as i64,));
            let l: Vec<OwnedObjectPath> = p.call("ListCachedUsers", &()).map_err(why)?;
            l.iter().map(|u| {
                let u = self.account(u.as_str())?;
                Ok((u.get_property("Uid").map_err(why)?, u.get_property("UserName").map_err(why)?, u.get_property("RealName").unwrap_or_default(), u.get_property::<i32>("AccountType").unwrap_or(0) == 1))
            }).collect()
        };
        let all = match list() { Ok(l) => l, Err(e) => return vec![info("Accounts cannot be read", &e)] };
        let label = |admin: bool| if admin { "Administrator" } else { "Ordinary account" };
        let mut r = vec![];
        if let Some((_, user, real, admin)) = all.iter().find(|u| u.0 == uid() as u64) {
            let real = if real.is_empty() { user } else { real };
            r.push(button("name", real, &format!("{user}, {}", label(*admin).to_lowercase()), "Rename…").head("You").ask("Your name".into(), "Shown on the login screen. The account itself keeps its name.", "Save", Some(real), false));
            r.push(button("password", "Password", "Opens a terminal that asks for the old and the new one", "Change…"));
        }
        let others: Rows = all.iter().filter(|u| u.0 != uid() as u64).map(|(_, user, real, admin)| info(if real.is_empty() { user } else { real }, &format!("{user}, {}", label(*admin).to_lowercase()))).collect();
        r.extend(head_first(others, "Other people"));
        r.push(button("user-new", "Another person", "Gets a home folder and settings of their own", "Add…").head(if all.len() < 2 { "Other people" } else { "" }).ask("Add an account".into(), "A short name in small letters. You then type a password for it in a terminal.", "Add", Some(""), false));
        r
    }
}

/// The dialogs of other programs wait for a person, so there is no time limit.
fn run_long(args: &[&str]) -> Done {
    let o = Command::new(args[0]).args(&args[1..]).stdin(Stdio::null()).output().map_err(|e| format!("{}: {e}", args[0]))?;
    if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).trim().into()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().lines().last().unwrap_or("Cancelled").into()) }
}
fn why(e: zbus::Error) -> String {
    match e { zbus::Error::MethodError(name, text, _) => if name.contains("PermissionDenied") || name.contains("NotAuthorized") { "This needs an administrator".into() } else { text.unwrap_or_else(|| name.to_string()) }, e => e.to_string() }
}
fn uid() -> u32 { unsafe { libc::getuid() } }
fn valid_user(s: &str) -> bool { s.len() <= 32 && s.starts_with(|c: char| c.is_ascii_lowercase()) && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_') }

const DOCK: (f32, f32) = (30., 60.);
const LOCKS: [(&str, &str); 6] = [("After 2 minutes", "2"), ("After 5 minutes", "5"), ("After 10 minutes", "10"), ("After 30 minutes", "30"), ("After 1 hour", "60"), ("Never", "0")];
const SCALES: [(&str, &str); 5] = [("100%", "1"), ("125%", "1.25"), ("150%", "1.5"), ("175%", "1.75"), ("200%", "2")];
const TURNS: [(&str, &str); 4] = [("Normal", "normal"), ("Turned right", "90"), ("Upside down", "180"), ("Turned left", "270")];
/// The first kind decides which apps are offered first; the choice counts for all of them.
const CLASSES: [(&str, &[&str]); 11] = [
    ("Web browser", &["x-scheme-handler/https", "x-scheme-handler/http", "text/html"]), ("Mail", &["x-scheme-handler/mailto"]), ("Files", &["inode/directory"]),
    ("Pictures", &["image/jpeg", "image/png", "image/webp", "image/gif"]), ("Video", &["video/mp4", "video/x-matroska", "video/webm", "video/quicktime"]),
    ("Music", &["audio/mpeg", "audio/flac", "audio/ogg", "audio/mp4"]), ("Text", &["text/plain"]), ("PDF", &["application/pdf"]),
    ("Documents", &["application/vnd.openxmlformats-officedocument.wordprocessingml.document", "application/msword", "application/vnd.oasis.opendocument.text", "application/rtf", "text/rtf"]),
    ("Spreadsheets", &["application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "application/vnd.ms-excel", "application/vnd.oasis.opendocument.spreadsheet", "text/csv"]),
    ("Presentations", &["application/vnd.openxmlformats-officedocument.presentationml.presentation", "application/vnd.ms-powerpoint", "application/vnd.oasis.opendocument.presentation"]),
];

fn wifi_page() -> Rows {
    let state = get(&["nmcli", "-t", "-f", "WIFI-HW,WIFI", "g"]);
    let mut r = vec![];
    if get(&["nmcli", "-t", "-f", "TYPE,STATE", "dev"]).lines().any(|l| l.starts_with("ethernet:connected")) { r.push(info("Cable", "Connected").head("Network")) }
    if state.is_empty() || state.starts_with("missing") { r.push(info("Wi-Fi", "This computer has no Wi-Fi, or its driver is missing").head("Wi-Fi")); return r }
    let on = state.ends_with(":enabled");
    r.push(toggle("wifi", "Wi-Fi", "", on));
    if !on { return r }
    let nets = radio::nets();
    if nets.is_empty() { r.push(info("Looking for networks…", "").head("Networks")) }
    let nets: Rows = nets.into_iter().map(|(n, id)| {
        let signal = match n.signal { 75.. => "Strong", 45.. => "Good", _ => "Weak" };
        let (does, b) = match (&id, n.active) {
            (Some(id), true) => (format!("wifi-down|{id}"), "Disconnect"),
            (Some(id), false) => (format!("wifi-up|{id}"), "Connect"),
            _ if n.security.contains("802.1X") => (format!("wifi-work|{}", n.ssid), "Connect"),
            _ => (format!("{}|{}", if n.security.is_empty() { "wifi-open" } else { "wifi-new" }, n.ssid), "Connect"),
        };
        let mut row = button(&does, &n.ssid, &format!("{signal} signal{}{}", if n.active { ", connected" } else { "" }, if n.security.is_empty() { ", not protected" } else { "" }), b);
        if does.starts_with("wifi-new") { row = row.ask(format!("Password for {}", n.ssid), "", "Connect", Some(""), true) }
        if does.starts_with("wifi-work") { row = row.ask(format!("Log in to {}", n.ssid), "With your company or school account. Whether the network is really theirs cannot be checked, so only do this in a place you know.", "Connect", Some(""), true).name("User name") }
        if id.is_some() { row = row.second("Forget", format!("Forget {}?", n.ssid), "You will need its password to connect again.") }
        row
    }).collect();
    r.extend(head_first(nets, "Networks"));
    r.push(button("wifi-look", "Not in the list?", "", "Search again"));
    r.push(button("wifi-hidden", "Hidden network", "One that does not show its name", "Join…").ask("Join a hidden network".into(), "Leave the password empty if it has none.", "Connect", Some(""), true).name("Name of the network"));
    r
}

fn bluetooth() -> Rows {
    let show = get(&["bluetoothctl", "--timeout", "3", "show"]);
    if !show.contains("Powered:") { return vec![info("Bluetooth", "This computer has no Bluetooth, or it is switched off by a key")] }
    let on = show.contains("Powered: yes");
    let mut r = vec![toggle("bt", "Bluetooth", "", on)];
    if !on { return r }
    let (mut mine, mut near) = (vec![], vec![]);
    for radio::Device { mac, name, paired, connected, charge } in radio::devices() {
        if paired {
            let charge = charge.map_or(String::new(), |c| format!(", battery {c}%"));
            let (id, sub, b) = if connected { ("bt-down", format!("Connected{charge}"), "Disconnect") } else { ("bt-up", "Not connected".into(), "Connect") };
            mine.push(button(&format!("{id}|{mac}"), &name, &sub, b).second("Forget", format!("Forget {name}?"), "It has to be paired again before you can use it."));
        } else { near.push(button(&format!("bt-pair|{mac}"), &name, "", "Pair")) }
    }
    r.extend(head_first(mine, "My devices"));
    r.extend(head_first(near, "Nearby"));
    r.push(button("bt-scan", "Look for devices", "Put the device in pairing mode first. This takes a few seconds.", "Search"));
    r
}

fn screens() -> Result<Vec<Value>, String> {
    let t = run(&["wlr-randr", "--json"])?;
    Ok(serde_json::from_str::<Value>(&t).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default())
}
/// Label and wlr-randr name of each mode, best first, and whether it is the one in use.
fn modes(screens: &[Value], name: &str) -> Vec<(String, String, bool)> {
    let Some(s) = screens.iter().find(|s| s["name"] == name) else { return vec![] };
    let mut l: Vec<(i64, i64, f64, bool)> = s["modes"].as_array().into_iter().flatten().filter_map(|m| Some((m["width"].as_i64()?, m["height"].as_i64()?, m["refresh"].as_f64()?, m["current"] == true))).collect();
    l.sort_by(|a, b| (b.0 * b.1, b.2).partial_cmp(&(a.0 * a.1, a.2)).unwrap_or(std::cmp::Ordering::Equal));
    l.into_iter().map(|(w, h, hz, now)| (format!("{w} × {h}, {} Hz", (hz * 100.).round() / 100.), format!("{w}x{h}@{hz}Hz"), now)).collect()
}
fn display() -> Rows {
    let mut r = vec![];
    if let Some((_, now, max)) = hw::backlight() { r.push(slider("bright", "Brightness", now / max)) }
    let night = conf::flag("night-light", false);
    r.push(toggle("night-light", "Night light", "Warmer colours in the evening are easier on the eyes", night).head("Night light"));
    if night { r.extend([pick("night-hours", "When", ""), slider("night-warmth", "Warmth", conf::text("night-warmth").parse().unwrap_or(50.) / 100.)]) }
    let all = match screens() {
        Ok(v) if !v.is_empty() => v,
        _ => { r.push(info("Resolution and size", "Can only be changed in the Fable session")); return r }
    };
    for s in all.iter().filter(|s| s["enabled"] == true) {
        let name = s["name"].as_str().unwrap_or("");
        let m = modes(&all, name);
        let title = if name.starts_with("eDP") { "Built-in screen".into() } else { [&s["make"], &s["model"]].iter().filter_map(|v| v.as_str()).filter(|v| *v != "Unknown").collect::<Vec<_>>().join(" ") };
        r.push(choice(&format!("mode|{name}"), "Resolution", "", m.iter().map(|m| m.0.clone()), m.iter().position(|m| m.2).unwrap_or(0)).head(if title.is_empty() { name } else { &title }));
        let scale = s["scale"].as_f64().unwrap_or(1.);
        let near = |t: &str| (t.parse::<f64>().unwrap_or(1.) - scale).abs();
        r.push(choice(&format!("scale|{name}"), "Size of everything", "", SCALES.map(|x| x.0), (0..SCALES.len()).min_by(|a, b| near(SCALES[*a].1).total_cmp(&near(SCALES[*b].1))).unwrap_or(0)));
        r.push(choice(&format!("turn|{name}"), "Rotation", "", TURNS.map(|x| x.0), TURNS.iter().position(|t| s["transform"] == t.1).unwrap_or(0)));
    }
    r
}

/// Name, description, volume and mute of every output or input.
fn devices(kind: &str) -> Vec<(String, String, f32, bool)> {
    let v: Value = serde_json::from_str(&get(&["pactl", "-f", "json", "list", kind])).unwrap_or_default();
    v.as_array().into_iter().flatten().filter_map(|d| {
        let name = d["name"].as_str()?;
        if name.ends_with(".monitor") { return None }
        let volume = d["volume"].as_object().and_then(|v| v.values().next()).and_then(|c| c["value_percent"].as_str()?.trim_end_matches('%').parse::<f32>().ok()).unwrap_or(0.);
        Some((name.into(), d["description"].as_str().unwrap_or(name).into(), volume / 100., d["mute"] == true))
    }).collect()
}
fn microphones() -> Vec<(String, String, f32, bool)> { devices("sources").into_iter().filter(|d| d.0 != mic::NAME).collect() }
fn sound() -> Rows {
    let mut r = vec![];
    for (kind, id, ask, head, none) in [("sinks", "out", "get-default-sink", "Output", "No speakers were found"), ("sources", "in", "get-default-source", "Input", "No microphone was found")] {
        let (mut l, mut now) = (devices(kind), get(&["pactl", ask]));
        // Fable Microphone stands for the real one: only the keyboard's mute button belongs to it.
        let muted = l.iter().any(|d| d.0 == now && d.3);
        let clear = if id == "in" { l = microphones(); Mic::load() } else { None };
        if let Some(m) = &clear { now = m.from.clone() }
        let Some(at) = l.iter().position(|d| d.0 == now).or(if l.is_empty() { None } else { Some(0) }) else { r.push(info(none, "").head(head)); continue };
        r.push(choice(id, if id == "out" { "Play sound on" } else { "Record with" }, "", l.iter().map(|d| d.1.clone()), at).head(head));
        r.push(slider(&format!("{id}-vol|{}", l[at].0), "Volume", l[at].2));
        r.push(toggle(&format!("{id}-mute"), "Mute", "", muted));
        if id == "out" { continue }
        r.push(toggle("mic", "Clear voice", "In calls, others no longer hear themselves from your speakers", clear.is_some()).head("Microphone"));
        if let Some(m) = &clear {
            r.push(toggle("mic-noise", "Take out background noise", "Fans, keyboards and the street", m.noise));
            r.push(toggle("mic-level", "Keep your voice at one loudness", "Near or far from the microphone", m.level));
        }
        r.push(button("mic-try", "Hear yourself", "Records 4 seconds and plays them back. Nothing is kept.", "Record"));
    }
    r
}

/// Time zones by name, with how they are shown.
fn zones() -> Vec<(String, String)> {
    let mut l: Vec<_> = places::zones().into_iter().map(|z| { let show = z.1.replace('_', " ").replace('/', " / "); (z.1, show) }).collect();
    l.extend([("UTC".into(), "UTC".into())]);
    l.sort_by(|a, b| a.1.cmp(&b.1));
    l
}
fn datetime() -> Rows {
    let t = get(&["timedatectl", "show"]);
    let f = |k: &str| t.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).unwrap_or("").to_owned();
    let (zone, auto) = (f("Timezone"), f("NTP") == "yes");
    let l = zones();
    let mut r = vec![
        toggle("ntp", "Set the time by itself", "Asks a time server on the internet", auto).head("Date and time"),
        choice("zone", "Time zone", "", l.iter().map(|z| z.1.clone()), l.iter().position(|z| z.0 == zone).unwrap_or(0)),
    ];
    if !auto { let now = get(&["date", "+%Y-%m-%d %H:%M"]); r.push(button("clock", "Date and time", &now, "Set…").ask("Date and time".into(), "Year-month-day, then hours and minutes", "Set", Some(&now), false)) }
    let l = places::locales();
    let now = get(&["localectl", "status"]).lines().find_map(|l| l.split_once("LANG=")).map_or(String::new(), |x| x.1.trim().replace(".utf8", ".UTF-8"));
    match l.iter().position(|x| x.0 == now) {
        Some(at) => r.push(choice("language", "Language", "Also decides how dates and numbers look. Fable's own apps speak English for now", l.iter().map(|x| x.1.clone()), at).head("Language")),
        None => {
            let names = std::iter::once(if now.is_empty() { "Not set".to_owned() } else { now }).chain(l.iter().map(|x| x.1.clone()));
            r.push(choice("language-new", "Language", "Also decides how dates and numbers look. Fable's own apps speak English for now", names, 0).head("Language"));
        }
    }
    r
}
/// Runs as administrator: makes the language ready and turns it on for everybody.
pub fn set_language(code: &str) -> Result<(), String> {
    if !places::locales().iter().any(|l| l.0 == code) { return Err(format!("{code} is not a language of this system")) }
    let (file, line) = ("/etc/locale.gen", format!("{code} UTF-8"));
    let old = fs::read_to_string(file).unwrap_or_default();
    if !old.lines().any(|l| l.trim() == line) { fs::write(file, format!("{}\n{line}\n", old.trim_end())).map_err(|e| format!("{file}: {e}"))? }
    run_long(&["locale-gen"])?;
    run_long(&["localectl", "set-locale", &format!("LANG={code}")]).map(|_| ())
}
fn input() -> Rows {
    let (k, l) = (conf::Keyboard::load(), places::layouts());
    let (pad, mouse) = (conf::Pointer::load(true), conf::Pointer::load(false));
    vec![
        choice("layout", "Layout", "", l.iter().map(|x| x.1.clone()), l.iter().position(|x| x.0 == k.layout).unwrap_or(0)).head("Keyboard"),
        slider("delay", "Wait before a held key repeats", (k.delay as f32 - 200.) / 800.),
        slider("rate", "Speed of repeating", (k.rate as f32 - 10.) / 50.),
        slider("pad-speed", "Pointer speed", (pad.speed as f32 + 1.) / 2.).head("Touchpad"),
        toggle("pad-tap", "Tap to click", "", pad.tap),
        toggle("pad-natural", "Natural scrolling", "What you see follows your fingers, as on a phone", pad.natural),
        toggle("pad-typing", "Ignore while typing", "", pad.typing),
        slider("mouse-speed", "Pointer speed", (mouse.speed as f32 + 1.) / 2.).head("Mouse"),
        toggle("mouse-natural", "Natural scrolling", "", mouse.natural),
        toggle("mouse-left", "Left-handed", "Swaps the two buttons", mouse.left),
    ]
}

/// The apps for a kind of file. The one in use comes first.
fn openers(kind: &str) -> Vec<String> {
    let mut l: Vec<String> = vec![];
    for w in get(&["gio", "mime", kind]).split_whitespace().filter(|w| w.ends_with(".desktop")) { if !l.iter().any(|x| x == w) { l.push(w.into()) } }
    l
}
/// The apps with a place in the menu, by name.
fn installed() -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = vec![];
    for f in data_dirs().iter().filter_map(|d| fs::read_dir(d.join("applications")).ok()).flatten().flatten() {
        let id = f.file_name().to_string_lossy().into_owned();
        if !id.ends_with(".desktop") || all.iter().any(|a| a.0 == id) { continue }
        let name = fs::read_to_string(f.path()).ok().and_then(|t| shown_name(&t)).unwrap_or_default();
        all.push((id, name));
    }
    // One that hides itself also hides the one with the same id further back.
    all.retain(|a| !a.1.is_empty());
    all.sort_by_cached_key(|a| a.1.to_lowercase());
    all
}
fn shown_name(entry: &str) -> Option<String> {
    let main: Vec<&str> = entry.split("\n[").next()?.lines().collect();
    let hides = ["NoDisplay=true", "Hidden=true"].iter().any(|h| main.contains(h));
    main.iter().find_map(|l| l.strip_prefix("Name=")).filter(|_| !hides && main.contains(&"Type=Application")).map(Into::into)
}
/// The apps for a kind of file: the one that opens it now, others made for it, then all the rest. "" stands first while none does.
fn offered(kind: &str, installed: &[(String, String)]) -> Vec<String> {
    let mut l = openers(kind);
    if l.is_empty() { l.push(String::new()) }
    l.extend(installed.iter().filter(|a| !l.contains(&a.0)).map(|a| a.0.clone()).collect::<Vec<_>>());
    l
}
fn app_name(id: &str) -> String {
    if id.is_empty() { return "Choose an app…".into() }
    let file = data_dirs().into_iter().map(|d| d.join("applications").join(id)).find(|p| p.is_file());
    let text = file.and_then(|f| fs::read_to_string(f).ok()).unwrap_or_default();
    text.lines().find_map(|l| l.strip_prefix("Name=")).unwrap_or(id.trim_end_matches(".desktop")).into()
}
fn apps() -> Rows {
    let all = installed();
    CLASSES.iter().map(|(name, kinds)| choice(&format!("app|{name}"), name, "", offered(kinds[0], &all).iter().map(|a| app_name(a)), 0)).collect()
}

/// Asks the servers on a thread of its own: this can take a while, and the other pages should not wait.
fn look_for_updates() {
    *UPDATES.lock().unwrap() = None;
    std::thread::spawn(|| {
        let o = Command::new("timeout").args(["90", "checkupdates", "--nocolor"]).stdin(Stdio::null()).output();
        let system = match o {
            // 2 means that there is nothing new.
            Ok(o) if matches!(o.status.code(), Some(0 | 2)) => Ok(String::from_utf8_lossy(&o.stdout).lines().map(Into::into).collect()),
            Ok(_) => Err("The update servers could not be reached".into()),
            Err(e) => Err(format!("checkupdates: {e}")),
        };
        *UPDATES.lock().unwrap() = Some(system);
    });
}
fn updates() -> Rows {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(look_for_updates);
    let state = UPDATES.lock().unwrap().clone();
    let flat = "Apps from Flathub and the AUR are in Fable Store";
    // Only filled when an older system was chosen in the boot menu.
    let old = get(&["/usr/lib/fable-os/fable-undo", "state"]);
    let old = (!old.trim().is_empty()).then(|| button("undo-keep", &format!("This is the system from {}", old.trim()), "The next start brings the newer one back. Your files are the same in both.", "Keep this one"));
    let news = match state {
        None => vec![info("Checking for updates…", "")],
        Some(Err(e)) => vec![button("look", &e, "Check your internet connection", "Try again")],
        Some(Ok(l)) if l.is_empty() => vec![button("look", "The system is up to date", flat, "Check again")],
        Some(Ok(l)) => {
            let mut r = vec![button("store", &if l.len() == 1 { "1 update".into() } else { format!("{} updates", l.len()) }, flat, "Update in Fable Store")];
            r.extend(head_first(l.iter().take(60).map(|u| { let (n, v) = u.split_once(' ').unwrap_or((u, "")); info(n, &v.replace("->", "→")) }).collect(), "What is new"));
            if l.len() > 60 { r.push(info(&format!("and {} more", l.len() - 60), "")) }
            r
        }
    };
    old.into_iter().chain(news).collect()
}

fn firewall() -> Rows {
    let mut r = vec![toggle("fw", "Firewall", "Keeps other devices away from this computer, except from what you allow here", doors::on())];
    if !doors::on() { return r }
    r.extend(head_first(doors::kept_out().iter().map(|(name, ports)| button(&format!("fw-open|{ports}|{name}"), name, &format!("Waits for other devices on {}, but nobody gets through", said(ports)), "Allow")).collect(), "Kept away"));
    let (mut mine, mut fixed): (Vec<(String, String)>, Rows) = (vec![], vec![]);
    for d in doors::doors() {
        if d.special { fixed.push(info(&d.name, &d.ports)); continue }
        match mine.iter_mut().find(|m| m.0 == d.name && !d.name.is_empty()) { Some(m) => m.1 += &format!(",{}", d.ports), None => mine.push((d.name, d.ports)) }
    }
    let mine: Rows = mine.iter().map(|(name, ports)| button(&format!("fw-close|{ports}"), if name.is_empty() { "Without a name" } else { name }, &said(ports), "Close")).collect();
    r.extend(head_first(mine.into_iter().chain(fixed).collect(), "Other devices can reach"));
    r.push(button("fw-new", "Something else", "For a program that tells you which port it needs", "Allow…").head("More").ask("Allow a port".into(), "The program's help says which one it needs, like 8080, 8080/udp or 5000:5010/tcp.", "Allow", Some(""), false).name("What is it for?"));
    r
}
/// "1716:1764/tcp,1716:1764/udp" for people.
fn said(ports: &str) -> String {
    let mut all: Vec<String> = ports.split(',').map(|p| p.split('/').next().unwrap_or(p).replace(':', " to ")).collect();
    all.dedup();
    format!("port {}", all.join(", "))
}

const LOST: &str = "All files on it are lost for good. This cannot be undone.";
impl Sys {
    fn drives(&self) -> Rows {
        let disks = match self.bus().and_then(drives::disks) { Ok(d) => d, Err(e) => return vec![info("The disks cannot be read", &e)] };
        let kind = drives::FORMATS[self.format.min(drives::FORMATS.len() - 1)];
        let mut r = vec![choice("drive-format", "Format", "What new and erased partitions are made for", drives::FORMATS.map(|f| f.0), self.format)];
        for d in &disks { r.extend(head_first(disk_rows(d, kind.0), &format!("{}, {}", d.name, size(d.size)))) }
        r
    }
}
fn size(b: u64) -> String { gb(b as f64 / 1024.) }
fn disk_rows(d: &drives::Disk, kind: &str) -> Rows {
    let made = format!("It is made for: {kind}.");
    let mut colour = 1;
    let mut bar = vec![];
    let mut r: Rows = d.parts.iter().map(|p| {
        let of = format!("{}|{}|{}", if p.free() { &d.path } else { &p.path }, p.start, p.size);
        let dot = if p.free() { 1 } else { colour += 1; colour };
        bar.push((p.start as f32 / d.size.max(1) as f32, p.size as f32 / d.size.max(1) as f32, dot, p.name.clone()));
        let big = format!("{:.1}", p.size as f64 / 1e9);
        let mut row = if p.free() {
            button(&format!("part-new|{of}"), &p.name, &size(p.size), "New partition…").ask("New partition".into(), &format!("{made} Write how many GB it gets."), "Create", Some(&big), false).name("Name")
        } else {
            let more = if p.fixed.is_empty() { String::new() } else { format!(". {}", p.fixed) };
            button(&format!("part-erase|{of}"), &p.name, &format!("{}{}{}{more}", size(p.size), if p.fs.is_empty() { "" } else { ", " }, p.fs), if p.fixed.is_empty() { "Erase…" } else { "" })
                .ask(format!("Erase {}, {}?", p.name, size(p.size)), &format!("{LOST} {made} Write a new name for it."), "Erase", Some(""), false)
        };
        if !p.free() && p.fixed.is_empty() && !d.table.is_empty() { row = row.second("Delete…", format!("Delete {}, {}?", p.name, size(p.size)), LOST); row.second_ask.as_mut().unwrap().button = "Delete".into() }
        if p.bends() && !d.table.is_empty() {
            row.third = "Size…".into();
            row.third_ask = Some(Ask { title: format!("How many GB for {}?", p.name), text: format!("Up to {:.1} GB fit here. Its files stay, but copy important ones somewhere else first: a power cut in the middle can damage them.", (p.size + p.room) as f64 / 1e9), button: "Change".into(), field: Some(big), ..Default::default() });
        }
        row.dot = dot;
        row
    }).collect();
    if !d.fixed() { r.push(button(&format!("disk-erase|{}|0|{}", d.path, d.size), "The whole disk", "Makes one new partition of it", "Erase…").ask(format!("Erase all of {}, {}?", d.name, size(d.size)), &format!("{LOST} {made} Write a name for it."), "Erase", Some(""), false)) }
    if let Some(f) = r.first_mut() { f.bar = bar }
    r
}

fn gb(kb: f64) -> String { format!("{:.1} GB", kb * 1024. / 1e9) }
fn about() -> Rows {
    let read = |f: &str| fs::read_to_string(f).unwrap_or_default();
    let find = |t: &str, k: &str| t.lines().find_map(|l| l.strip_prefix(k)).map(|v| v.trim_start_matches([' ', '\t', ':', '=']).trim_matches('"').to_owned()).unwrap_or_default();
    let host = read("/proc/sys/kernel/hostname").trim().to_owned();
    let version = get(&["pacman", "-Q", "fable-session"]);
    let gpu: Value = serde_json::from_str(&get(&["fastfetch", "-c", "none", "-s", "gpu", "--format", "json"])).unwrap_or_default();
    let gpu: Vec<&str> = gpu[0]["result"].as_array().into_iter().flatten().filter_map(|g| g["name"].as_str()).collect();
    let mem = find(&read("/proc/meminfo"), "MemTotal").trim_end_matches(" kB").parse().unwrap_or(0.);
    let disk = get(&["df", "-k", "--output=size,avail", "/"]);
    let disk: Vec<f64> = disk.lines().last().unwrap_or("").split_whitespace().filter_map(|n| n.parse().ok()).collect();
    let [maker, product] = [read("/sys/class/dmi/id/sys_vendor"), read("/sys/class/dmi/id/product_name")].map(|s| s.trim().to_owned());
    let model = if product.starts_with(&maker) { product } else { format!("{maker} {product}") };
    let mut r = vec![
        info("Fable OS", &version.split_once(' ').map_or("Not installed as a package".into(), |v| format!("Version {}", v.1))),
        info("Based on", &Some(find(&read("/etc/os-release"), "PRETTY_NAME")).filter(|n| n != "Fable OS").unwrap_or("Arch Linux".into())),
        info("Kernel", read("/proc/sys/kernel/osrelease").trim()),
        button("host", "Name", &host, "Rename…").head("This computer").ask("Name of this computer".into(), "Other devices see it on the network.", "Save", Some(&host), false),
        info("Model", &model), info("Processor", &find(&read("/proc/cpuinfo"), "model name")), info("Graphics", &gpu.join(", ")), info("Memory", &gb(mem)),
    ];
    if let [size, free] = disk[..] { r.push(info("Storage", &format!("{} free of {}", gb(free), gb(size)))) }
    r.retain(|x| x.kind != Kind::Info || !x.sub.trim().is_empty());
    r.extend(head_first(drivers::missing().iter().map(|(name, sub, package)| button(&format!("driver|{package}"), name, sub, "Get the driver")).collect(), "Drivers"));
    r
}

/// "Name, region, country", latitude and longitude.
fn cities(json: &str) -> Vec<[String; 3]> {
    let v: Value = serde_json::from_str(json).unwrap_or_default();
    v["results"].as_array().into_iter().flatten().filter_map(|c| {
        let name: Vec<&str> = ["name", "admin1", "country"].iter().filter_map(|k| c[k].as_str()).collect();
        Some([name.join(", "), c["latitude"].as_f64()?.to_string(), c["longitude"].as_f64()?.to_string()])
    }).collect()
}

fn pictures_dir() -> PathBuf {
    let t = fs::read_to_string(conf::dir().parent().unwrap_or(Path::new("/")).join("user-dirs.dirs")).unwrap_or_default();
    let own = t.lines().find_map(|l| l.strip_prefix("XDG_PICTURES_DIR=\"")?.strip_suffix('"')).map(|v| v.strip_prefix("$HOME/").map_or(PathBuf::from(v), |r| conf::home().join(r)));
    own.unwrap_or_else(|| conf::home().join("Pictures"))
}
/// The wallpapers to offer: the theme's own, the one in use, then the newest pictures. The flag marks the one in use.
pub fn wallpapers() -> Vec<(PathBuf, bool)> {
    let (shipped, now) = (theme::picture(theme::current()), theme::wallpaper());
    let mut own: Vec<_> = fs::read_dir(pictures_dir()).into_iter().flatten().flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| ["png", "jpg", "jpeg"].contains(&x.to_string_lossy().to_lowercase().as_str())) && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("Screenshot")))
        .collect();
    own.sort_by_key(|p| std::cmp::Reverse(p.metadata().and_then(|m| m.modified()).ok()));
    let mut l: Vec<PathBuf> = vec![];
    for p in shipped.into_iter().chain(now.clone()).chain(own) { if !l.contains(&p) { l.push(p) } }
    l.truncate(9);
    l.into_iter().map(|p| { let here = Some(&p) == now.as_ref(); (p, here) }).collect()
}

/// Seconds between two looks at a page that changes by itself.
pub const LOOK: Duration = Duration::from_secs(4);


#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_page_has_its_icon() {
        let ui = include_str!("../ui/app.slint");
        let list = |name: &str| ui.split_once(name).unwrap().1.split(']').next().unwrap();
        assert_eq!((list("tiles: [").matches('#').count(), list("glyphs: [").matches('"').count() / 2), (PAGES.len(), PAGES.len()));
    }
    #[test] fn lists_modes_best_first() {
        let v: Vec<Value> = serde_json::from_str(r#"[{"name":"eDP-1","modes":[{"width":800,"height":600,"refresh":60.0,"current":false},{"width":1366,"height":768,"refresh":60.059,"current":true}]}]"#).unwrap();
        assert_eq!(modes(&v, "eDP-1"), [("1366 × 768, 60.06 Hz".into(), "1366x768@60.059Hz".into(), true), ("800 × 600, 60 Hz".into(), "800x600@60Hz".into(), false)]);
        assert!(modes(&v, "x").is_empty());
    }
    #[test] fn offers_every_app_that_shows_itself() {
        let entry = |more: &str| format!("[Desktop Entry]\nType=Application\nName=Word\n{more}\n[Desktop Action new]\nName=New\nNoDisplay=true\n");
        assert_eq!(shown_name(&entry("Exec=word %F")).as_deref(), Some("Word"));
        assert_eq!(shown_name(&entry("NoDisplay=true")), None);
        let all = [("a.desktop".to_string(), "A".to_string()), ("b.desktop".to_string(), "B".to_string())];
        assert_eq!(offered("no/such-kind", &all), ["", "a.desktop", "b.desktop"]);
    }
    #[test] fn finds_settings() {
        for f in FIND { assert!(PAGES.iter().any(|p| p.0 == f.0), "{}", f.0) }
        let first = |q: &str| search(q).first().map(|h| (PAGES[h.0].0, h.1));
        assert_eq!(first("wall"), Some(("appearance", "Wallpaper")));
        assert_eq!(first("wiggle"), Some(("animations", "Jelly windows")));
        assert_eq!(first("Island opacity"), Some(("island", "Blackness")));
        assert_eq!((first("  "), first("zzz")), (None, None));
    }
    #[test] fn reads_cities() {
        assert_eq!(cities(r#"{"results":[{"name":"Paris","admin1":"Ile-de-France","country":"France","latitude":48.5,"longitude":2.25}]}"#), [["Paris, Ile-de-France, France".to_owned(), "48.5".into(), "2.25".into()]]);
        assert!(cities("no").is_empty());
    }
    #[test] fn checks_account_names() {
        assert!(valid_user("asha_2"));
        for bad in ["", "Asha", "2a", "-x", "a b", "a;b", "root:x"] { assert!(!valid_user(bad), "{bad}") }
    }
    #[test] fn reports_failures() {
        assert_eq!(run(&["sh", "-c", "echo a >&2; echo 'Error: b' >&2; exit 1"]), Err("b".into()));
        assert_eq!(run(&["echo", "a b"]), Ok("a b".into()));
        assert!(run(&["no-such-program"]).is_err());
    }
}
