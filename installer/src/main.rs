//! The installer of Fable OS: asks a few questions, then hands the answers to `fable-install`, which runs as root.
#[allow(dead_code)] // the settings use the rest
#[path = "../../settings/src/conf.rs"]
mod conf;
#[allow(dead_code)] // the part that runs as root uses the rest
mod plan;
#[allow(dead_code)]
#[path = "../../settings/src/wifi.rs"]
mod wifi;
/// What the Wi-Fi code of Fable Settings expects around it.
mod pages {
    pub type Done = Result<String, String>;
    pub fn run(args: &[&str]) -> Done {
        let o = std::process::Command::new(args[0]).env("LC_ALL", "C.UTF-8").args(&args[1..]).stdin(std::process::Stdio::null()).output().map_err(|e| format!("{}: {e}", args[0]))?;
        if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).trim().into()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().lines().last().unwrap_or("").into()) }
    }
}

use pages::run;
use plan::{Disk, MB, NEED, Part, Plan, Use, bytes, gaps, new_start, place};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{cell::RefCell, collections::HashMap, io::{BufRead, BufReader, Write}, process::{Command, Stdio}, rc::Rc};

slint::include_modules!();

#[derive(Default)]
struct State {
    plan: Plan,
    /// Everything on this page, and what the search left of it: code, title, second line, protected.
    all: Vec<(String, String, String, bool)>,
    shown: Vec<usize>,
    disks: Vec<Disk>,
    /// The partitions the person puts together, what the list shows of them (start, size, place in the table), and how small each can get.
    table: Vec<Part>,
    pieces: Vec<(u64, u64, Option<usize>)>,
    least: HashMap<String, u64>,
    /// The person has typed another login name than the one made from their name.
    own_login: String,
}
struct Ctx { ui: App, s: RefCell<State> }
thread_local! { static CTX: RefCell<Option<Rc<Ctx>>> = const { RefCell::new(None) }; }
fn on_ui(f: impl FnOnce(&Rc<Ctx>) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || { let c = CTX.with_borrow(|c| c.clone()); if let Some(c) = c { f(&c) } });
}

fn simple(l: Vec<(String, String)>) -> Vec<(String, String, String, bool)> { l.into_iter().map(|(a, b)| (a, b, String::new(), false)).collect() }
/// "Asha Rao" may log in as "asha".
fn login_of(name: &str) -> String {
    let first = name.split_whitespace().next().unwrap_or("").to_lowercase();
    first.chars().filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit()).skip_while(|c| c.is_ascii_digit()).take(32).collect()
}
fn disk_rows(disks: &[Disk]) -> Vec<(String, String, String, bool)> {
    disks.iter().flat_map(|d| {
        let holds = if d.parts.is_empty() { "It is empty.".to_owned() } else { format!("Erases {}", d.holds().join(", ")) };
        let whole = (d.size >= NEED).then(|| (format!("all {}", d.path), format!("The whole disk: {}, {}", d.model, bytes(d.size)), holds, false));
        let beside = d.beside().then(|| (format!("beside {}", d.path), format!("Next to what is there: {}", d.model), format!("Uses {} that no partition takes now. Everything else stays.", bytes(d.free())), false));
        let own = (new_start() && d.size >= NEED).then(|| (format!("own {}", d.path), format!("Choose partitions yourself: {}", d.model), if d.gpt || d.parts.is_empty() { "Make partitions smaller, delete them or add new ones.".into() } else { "This disk has an old partition table, so nothing on it can be kept.".to_owned() }, false));
        [beside, own, whole].into_iter().flatten()
    }).collect()
}

/// Whole and tenth gigabytes, as they are typed.
fn gb(n: u64) -> String { format!("{:.1}", (n as f64 / 1e8).floor() / 10.) }
/// What somebody typed, in whole megabytes between two sizes. The number shown for the largest size means all of it.
fn typed(t: &str, least: u64, most: u64) -> Result<u64, String> {
    let n = t.trim().replace(',', ".").parse::<f64>().ok().filter(|n| n.is_finite() && *n > 0.).ok_or("Type a size in GB, such as 60")?;
    let n = if gb(most).parse::<f64>().is_ok_and(|m| n == m) { most } else { (n * 1e9) as u64 / MB * MB };
    if n < least || n > most { return Err(format!("Choose a size between {} and {} GB", gb(least + 99_999_999), gb(most))) }
    Ok(n)
}

impl Ctx {
    fn disk(&self) -> Disk { let s = self.s.borrow(); s.disks.iter().find(|d| d.path == s.plan.disk).cloned().unwrap_or_default() }
    /// Shows the partitions, with the piece at this place on the disk chosen.
    fn draw(&self, at: Option<u64>) {
        let d = self.disk();
        let mut s = self.s.borrow_mut();
        let mut v: Vec<(u64, u64, Option<usize>)> = s.table.iter().enumerate().map(|(i, p)| (p.start, p.size, Some(i))).collect();
        v.extend(gaps(s.table.iter().map(|p| (p.start, p.size)).collect(), d.size).into_iter().filter(|g| g.1 >= 100 * MB).map(|g| (g.0, g.1, None)));
        v.sort();
        let look = |x: &(u64, u64, Option<usize>)| match x.2.map(|i| &s.table[i].what) {
            None => ("Free space".to_owned(), String::new(), 0),
            Some(Use::System) => ("Fable OS".into(), "New".into(), 3),
            Some(Use::Boot) => ("Start partition".into(), "New, the computer starts from it".into(), 2),
            Some(Use::Storage) => ("Storage".into(), "New, for files that Windows and other systems can read, too".into(), 2),
            Some(Use::Keep(path)) => {
                let o = d.parts.iter().find(|o| o.path == *path).cloned().unwrap_or_default();
                let now = if o.size > x.1 { format!("Gets smaller, from {}. ", bytes(o.size)) } else { String::new() };
                (o.title, format!("{now}{}{}{}", path.trim_start_matches("/dev/"), if o.fs.is_empty() { String::new() } else { format!(", {}", o.fs) }, if o.esp { ", computers start from it" } else { "" }), 1)
            }
        };
        let rows: Vec<Row> = v.iter().map(|x| { let (a, b, kind) = look(x); Row { title: format!("{a}, {}", bytes(x.1)).into(), sub: if b.is_empty() { "Nothing is here".into() } else { b.into() }, locked: false, kind, share: x.1 as f32 / d.size.max(1) as f32 } }).collect();
        let i = v.iter().position(|x| Some(x.0) == at).map_or(-1, |i| i as i32);
        s.pieces = v;
        drop(s);
        self.ui.set_rows(ModelRc::new(VecModel::from(rows)));
        self.pick(i);
    }
    /// Offers what can be done with the chosen piece.
    fn offer(&self, i: i32) {
        let d = self.disk();
        let s = self.s.borrow();
        let u = &self.ui;
        u.set_can_shrink(false);
        u.set_size_note("".into());
        let Some(&(_, size, part)) = s.pieces.get(i as usize) else { return u.set_piece(-1) };
        match part.map(|p| &s.table[p].what) {
            None => { u.set_piece(0); u.set_size(gb(size).into()); u.set_size_note(format!("up to {}", gb(size)).into()) }
            Some(Use::Keep(path)) => {
                u.set_piece(1);
                let old = d.parts.iter().find(|o| o.path == *path);
                match (old, s.least.get(path)) {
                    (Some(o), Some(&least)) if least < o.size => { u.set_can_shrink(true); u.set_size(gb(size).into()); u.set_size_note(format!("{} to {}", gb(least + 99_999_999), gb(o.size)).into()) }
                    (Some(o), _) => u.set_size_note(if self.ui.get_busy() { "Measuring how small it can get…" } else if o.shrinks() { "It cannot be made smaller. Windows has to be shut down completely first." } else { "This kind of partition cannot be made smaller here." }.into()),
                    _ => {}
                }
            }
            Some(_) => u.set_piece(2),
        }
    }
    /// Starts again from what is on the disk, and asks how small everything can get.
    fn start_table(&self) {
        let d = self.disk();
        { let mut s = self.s.borrow_mut(); s.table = d.table(); s.least.clear(); }
        let ask = d.gpt && d.parts.iter().any(|o| o.shrinks());
        self.ui.set_busy(ask);
        self.draw(None);
        if !ask { return }
        std::thread::spawn(move || {
            let out = Command::new("pkexec").arg("/usr/lib/fable-os/fable-install").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().and_then(|mut c| {
                c.stdin.take().map_or(Ok(()), |mut i| i.write_all(serde_json::json!({"look": d.path}).to_string().as_bytes()))?;
                c.wait_with_output()
            }).map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
            on_ui(move |c| {
                c.ui.set_busy(false);
                c.s.borrow_mut().least = out.lines().filter_map(|l| { let (p, n) = l.strip_prefix("least ")?.rsplit_once(' ')?; Some((p.into(), n.parse().ok()?)) }).collect();
                if c.ui.get_page() == 10 { c.offer(c.ui.get_picked()) }
            });
        });
    }
    /// One of the buttons under the list.
    fn change(&self, what: &str) {
        let d = self.disk();
        let Some(&(start, size, part)) = self.s.borrow().pieces.get(self.ui.get_picked() as usize) else { return };
        let words = self.ui.get_size();
        let mut t = self.s.borrow().table.clone();
        let ours = |p: &Part| !matches!(p.what, Use::System | Use::Boot);
        let r = (|| {
            match (what, part) {
                ("fable", None) => {
                    let n = typed(&words, NEED, size)?;
                    // An earlier choice for Fable OS makes way.
                    t.retain(ours);
                    t = place(&d, &t, start, n)?;
                }
                ("fable", Some(i)) => {
                    // The whole megabytes inside the partition.
                    let (from, to) = (start.div_ceil(MB) * MB, (start + size).min(d.size.saturating_sub(MB)) / MB * MB);
                    t.remove(i);
                    t.retain(ours);
                    t = place(&d, &t, from, to.saturating_sub(from))?;
                }
                ("storage", None) => { let n = typed(&words, 1000 * MB, size)?; t.push(Part { start, size: n, what: Use::Storage }) }
                ("smaller", Some(i)) => {
                    let Use::Keep(path) = &t[i].what else { return Ok(()) };
                    let (Some(o), Some(&least)) = (d.parts.iter().find(|o| o.path == *path), self.s.borrow().least.get(path).copied().as_ref()) else { return Ok(()) };
                    let n = typed(&words, least, o.size)?;
                    // Growing back must not run into something that is new behind it.
                    if t.iter().any(|p| p.start > start && p.start < start + n) { return Err("Remove the new partition behind it first".into()) }
                    t[i].size = n;
                }
                ("remove", Some(i)) => { let gone = t.remove(i); if gone.what == Use::System { t.retain(ours) } }
                _ => {}
            }
            Ok(())
        })();
        match r { Err(e) => { let e: String = e; self.ui.set_said(e.into()) } Ok(()) => { self.s.borrow_mut().table = t; self.draw(Some(start)) } }
    }
    fn open(&self, page: i32) {
        self.ui.set_said("".into());
        let all = match page { 0 => simple(plan::locales()), 1 => simple(plan::layouts()), 2 => { let mut l = simple(plan::zones().into_iter().map(|z| (z.1.clone(), z.1.replace('_', " "))).collect()); l.sort(); l } _ => vec![] };
        self.s.borrow_mut().all = all;
        self.ui.set_page(page);
        match page { 3 | 4 => self.look(), 6 => self.sum_up(), 10 => return self.draw(None), _ => {} }
        self.show("");
    }
    /// Fills the list with what fits the search. The choice stays while it is in the list.
    fn show(&self, find: &str) {
        let mut s = self.s.borrow_mut();
        let find = find.to_lowercase();
        s.shown = (0..s.all.len()).filter(|i| s.all[*i].1.to_lowercase().contains(&find) || s.all[*i].0.to_lowercase().starts_with(&find)).collect();
        let chosen = match self.ui.get_page() { 0 => s.plan.locale.clone(), 1 => s.plan.layout.clone(), 2 => s.plan.zone.clone(), 4 => format!("{} {}", if s.plan.beside { "beside" } else if self.ui.get_own() { "own" } else { "all" }, s.plan.disk), _ => String::new() };
        let at = s.shown.iter().position(|i| s.all[*i].0 == chosen).map_or(if find.is_empty() || s.shown.is_empty() { -1 } else { 0 }, |i| i as i32);
        let rows: Vec<Row> = s.shown.iter().map(|i| { let r = &s.all[*i]; Row { title: r.1.as_str().into(), sub: r.2.as_str().into(), locked: r.3, ..Default::default() } }).collect();
        drop(s);
        self.ui.set_rows(ModelRc::new(VecModel::from(rows)));
        self.pick(at);
    }
    fn pick(&self, i: i32) {
        self.ui.set_picked(i);
        self.ui.set_said("".into());
        if self.ui.get_page() == 10 { return self.offer(i) }
        let mut s = self.s.borrow_mut();
        let Some(code) = s.shown.get(i as usize).map(|k| s.all[*k].0.clone()) else { return };
        match self.ui.get_page() {
            0 => s.plan.locale = code,
            1 => { let mut k = conf::Keyboard::load(); k.layout = code.clone(); s.plan.layout = code; let _ = k.save(); }
            2 => s.plan.zone = code,
            4 => if let Some((how, path)) = code.split_once(' ') { (s.plan.beside, s.plan.disk) = (how == "beside", path.into()); self.ui.set_own(how == "own") },
            _ => {}
        }
    }
    fn look(&self) {
        if self.ui.get_page() == 4 {
            let d = plan::disks();
            { let mut s = self.s.borrow_mut(); s.all = disk_rows(&d); s.disks = d; }
            return self.show("");
        }
        std::thread::spawn(|| {
            let nets = wifi::parse(&run(&["nmcli", "-t", "-f", "ACTIVE,SIGNAL,SECURITY,SSID", "dev", "wifi", "list"]).unwrap_or_default());
            let wire = run(&["nmcli", "-t", "-f", "TYPE,STATE", "dev"]).unwrap_or_default().lines().any(|l| l == "ethernet:connected");
            on_ui(move |c| {
                if c.ui.get_page() != 3 { return }
                let on = nets.iter().find(|n| n.active).map(|n| format!("Connected to {}", n.ssid)).or(wire.then(|| "Connected by cable".into()));
                c.ui.set_joined(on.unwrap_or_default().into());
                c.s.borrow_mut().all = nets.into_iter().map(|n| (n.ssid.clone(), n.ssid, format!("{}{}", if n.active { "Connected, " } else { "" }, if n.security.is_empty() { "open to everybody".into() } else { format!("{}, signal {}%", n.security, n.signal) }), !n.security.is_empty() && !n.active)).collect();
                c.show("");
            });
        });
    }
    fn join(&self) {
        let Some((ssid, locked)) = ({ let s = self.s.borrow(); s.shown.get(self.ui.get_picked() as usize).map(|i| (s.all[*i].0.clone(), s.all[*i].3)) }) else { return };
        let password = self.ui.get_wifi_password().to_string();
        self.ui.set_busy(true);
        self.ui.set_said("".into());
        std::thread::spawn(move || {
            let end = if locked { zbus::blocking::Connection::system().map_err(|e| e.to_string()).and_then(|c| wifi::connect(&c, &ssid, wifi::Login { password: &password, ..Default::default() })) } else { run(&["nmcli", "dev", "wifi", "connect", &ssid]) };
            on_ui(move |c| {
                c.ui.set_busy(false);
                match end { Ok(_) => { c.ui.set_wifi_password("".into()); c.look() } Err(e) => c.ui.set_said(e.into()) }
            });
        });
    }
    fn next(&self) {
        let page = self.ui.get_page();
        match page {
            0 => {
                // A first guess for the next questions, from the country in "en_IN.UTF-8".
                let mut s = self.s.borrow_mut();
                let country = s.plan.locale.split(['_', '.', '@']).nth(1).unwrap_or("").to_owned();
                if let Some(z) = plan::zones().into_iter().find(|z| z.0 == country) { s.plan.zone = z.1 }
                let language = s.plan.locale.split('_').next().unwrap_or("").to_owned();
                let known = plan::layouts();
                let has = |c: &str| known.iter().any(|l| l.0 == c);
                // English is typed on the American layout nearly everywhere.
                let guess = if language == "en" && country != "GB" { "us".into() } else { country.to_lowercase() };
                s.plan.layout = if has(&guess) { guess } else if has(&language) { language } else { "us".into() };
            }
            4 if self.ui.get_picked() >= 0 => {
                self.s.borrow_mut().plan.table.clear();
                if self.ui.get_own() { self.open(10); return self.start_table() }
            }
            10 => {
                let d = self.disk();
                let mut s = self.s.borrow_mut();
                if let Err(e) = d.check_table(&s.table) { return self.ui.set_said(e.into()) }
                s.plan.table = s.table.clone();
                drop(s);
                return self.open(5);
            }
            5 => {
                let u = &self.ui;
                if u.get_password() != u.get_again() { return u.set_said("The two passwords are not the same".into()) }
                let mut s = self.s.borrow_mut();
                (s.plan.name, s.plan.login, s.plan.password, s.plan.host) = (u.get_person().trim().into(), u.get_login().into(), u.get_password().into(), u.get_host().into());
                if let Err(e) = s.plan.check_person() { return u.set_said(e.into()) }
            }
            6 => return self.install(),
            _ => if (0..5).contains(&page) && page != 3 && self.ui.get_picked() < 0 { return },
        }
        // The keyboard of the live system follows the first guess, too.
        if page == 0 { let mut k = conf::Keyboard::load(); k.layout = self.s.borrow().plan.layout.clone(); let _ = k.save(); }
        self.open(page + 1);
    }
    fn sum_up(&self) {
        let s = self.s.borrow();
        let p = &s.plan;
        let name = |l: Vec<(String, String)>, c: &str| l.into_iter().find(|x| x.0 == c).map_or(c.to_owned(), |x| x.1);
        let d = s.disks.iter().find(|d| d.path == p.disk).cloned().unwrap_or_default();
        let (changes, lost) = if p.table.is_empty() { (vec![], !p.beside && !d.parts.is_empty()) } else { d.changes(&p.table) };
        let disk = if !changes.is_empty() { format!("{} ({})\n   {}", d.model, d.path, changes.join("\n   ")) } else if p.beside { format!("Uses {} of free space on {} ({}). Everything else on it stays.", bytes(d.free()), d.model, d.path) } else if d.parts.is_empty() { format!("Uses all of {} ({}, {}), which is empty.", d.model, bytes(d.size), d.path) } else { format!("ERASES all of {} ({}, {}): {}.", d.model, bytes(d.size), d.path, d.holds().join(", ")) };
        self.ui.set_erases(lost);
        self.ui.set_summary(format!("Disk:  {disk}\n\nLanguage:  {}\nKeyboard:  {}\nTime zone:  {}\nAccount:  {} ({})\nComputer:  {}", name(plan::locales(), &p.locale), name(plan::layouts(), &p.layout), p.zone.replace('_', " "), if p.name.is_empty() { &p.login } else { &p.name }, p.login, p.host).into());
    }
    fn install(&self) {
        let text = self.s.borrow().plan.text();
        self.ui.set_page(7);
        self.ui.set_said("Starting".into());
        self.ui.set_done(0.);
        std::thread::spawn(move || {
            let log = std::fs::File::create(std::env::temp_dir().join("fable-install.log")).map_or(Stdio::null(), Stdio::from);
            let mut end = "The installer stopped. Its report is in /tmp/fable-install.log.".to_owned();
            // The plan holds the password, so it goes through a pipe and not on the command line.
            match Command::new("pkexec").arg("/usr/lib/fable-os/fable-install").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(log).spawn() {
                Err(e) => end = e.to_string(),
                Ok(mut c) => {
                    let _ = c.stdin.take().map(|mut i| i.write_all(text.as_bytes()));
                    for l in c.stdout.take().into_iter().flat_map(|o| BufReader::new(o).lines()).map_while(Result::ok) {
                        if l == "done" { end.clear() } else if let Some(e) = l.strip_prefix("failed ") { end = e.into() } else if let Some((n, what)) = l.split_once(' ') && let Ok(n) = n.parse::<f32>() {
                            let what = what.to_owned();
                            on_ui(move |c| { c.ui.set_done(n / 100.); c.ui.set_said(what.into()) });
                        }
                    }
                    let _ = c.wait();
                }
            }
            on_ui(move |c| { c.ui.set_page(if end.is_empty() { 8 } else { 9 }); c.ui.set_said(end.into()) });
        });
    }
}

fn main() -> Result<(), slint::PlatformError> {
    let ui = App::new()?;
    slint::set_xdg_app_id("fable-setup")?;
    ui.set_host("fable".into());
    let plan = Plan { locale: "en_US.UTF-8".into(), layout: "us".into(), zone: "America/New_York".into(), ..Default::default() };
    let ctx = Rc::new(Ctx { ui, s: RefCell::new(State { plan, ..Default::default() }) });
    CTX.set(Some(ctx.clone()));
    let ui = &ctx.ui;
    macro_rules! on { ($set:ident, |$c:ident $(, $a:ident)*| $body:expr) => {{ let w = Rc::downgrade(&ctx); ui.$set(move |$($a),*| if let Some($c) = w.upgrade() { $body }) }} }
    on!(on_search, |c, t| c.show(&t));
    on!(on_pick, |c, i| c.pick(i));
    on!(on_next, |c| c.next());
    on!(on_back, |c| c.open(match c.ui.get_page() { 9 | 10 => 4, 5 if c.ui.get_own() => 10, p => p - 1 }));
    on!(on_join, |c| c.join());
    on!(on_change, |c, what| c.change(&what));
    on!(on_start_over, |c| c.start_table());
    on!(on_look_again, |c| { if c.ui.get_page() == 3 { let _ = run(&["nmcli", "dev", "wifi", "rescan"]); } c.look() });
    on!(on_named, |c, t| {
        let old = std::mem::replace(&mut c.s.borrow_mut().own_login, login_of(&t));
        if c.ui.get_login() == old || c.ui.get_login().is_empty() { c.ui.set_login(c.s.borrow().own_login.as_str().into()) }
    });
    on!(on_restart, |_c| { let _ = run(&["systemctl", "reboot"]); });
    on!(on_quit, |_c| { let _ = slint::quit_event_loop(); });
    // Closing the window must not leave a half-written disk.
    let w = Rc::downgrade(&ctx);
    ui.window().on_close_requested(move || if w.upgrade().is_some_and(|c| c.ui.get_page() == 7) { slint::CloseRequestResponse::KeepWindowShown } else { slint::CloseRequestResponse::HideWindow });
    ctx.open(0);
    ui.run()?;
    CTX.set(None);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn makes_login_names() { assert_eq!([login_of("Asha Rao"), login_of("3é D"), login_of("")], ["asha", "", ""]); }
    #[test] fn reads_sizes() {
        let most = 123_456 * MB;
        assert_eq!(typed(&gb(most), MB, most), Ok(most), "the number shown means all of it");
        assert_eq!(typed(" 60,5 ", MB, most), Ok(60_500_000_000 / MB * MB));
        for bad in ["", "x", "-1", "NaN", "inf", "0", "1", "999"] { assert!(typed(bad, 2_000 * MB, most).is_err(), "{bad}") }
    }
    #[test] fn offers_disks() {
        let d = Disk { path: "/dev/sda".into(), model: "Big".into(), size: 500_000_000_000, parts: vec![plan::Old { title: "Windows".into(), size: 99_000_000_000, ..Default::default() }], ..Default::default() };
        let r = disk_rows(&[d.clone(), Disk { size: 1_000_000, ..d }]);
        assert_eq!(r.len(), 1 + usize::from(new_start()));
        assert!(r.last().is_some_and(|r| r.0 == "all /dev/sda" && r.2 == "Erases Windows (99 GB)"));
    }
}
