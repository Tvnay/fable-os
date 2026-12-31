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
use plan::{Disk, NEED, Plan, bytes};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{cell::RefCell, io::{BufRead, BufReader, Write}, process::{Command, Stdio}, rc::Rc};

slint::include_modules!();

#[derive(Default)]
struct State {
    plan: Plan,
    /// Everything on this page, and what the search left of it: code, title, second line, protected.
    all: Vec<(String, String, String, bool)>,
    shown: Vec<usize>,
    disks: Vec<Disk>,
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
        let holds = if d.holds.is_empty() { "It is empty.".to_owned() } else { format!("Erases {}", d.holds.join(", ")) };
        let whole = (d.size >= NEED).then(|| (format!("all {}", d.path), format!("The whole disk: {}, {}", d.model, bytes(d.size)), holds, false));
        let beside = d.beside().then(|| (format!("beside {}", d.path), format!("Next to what is there: {}", d.model), format!("Uses {} that no partition takes now. Everything else stays.", bytes(d.free())), false));
        [beside, whole].into_iter().flatten()
    }).collect()
}

impl Ctx {
    fn open(&self, page: i32) {
        self.ui.set_said("".into());
        let all = match page { 0 => simple(plan::locales()), 1 => simple(plan::layouts()), 2 => { let mut l = simple(plan::zones().into_iter().map(|z| (z.1.clone(), z.1.replace('_', " "))).collect()); l.sort(); l } _ => vec![] };
        self.s.borrow_mut().all = all;
        self.ui.set_page(page);
        match page { 3 | 4 => self.look(), 6 => self.sum_up(), _ => {} }
        self.show("");
    }
    /// Fills the list with what fits the search. The choice stays while it is in the list.
    fn show(&self, find: &str) {
        let mut s = self.s.borrow_mut();
        let find = find.to_lowercase();
        s.shown = (0..s.all.len()).filter(|i| s.all[*i].1.to_lowercase().contains(&find) || s.all[*i].0.to_lowercase().starts_with(&find)).collect();
        let chosen = match self.ui.get_page() { 0 => s.plan.locale.clone(), 1 => s.plan.layout.clone(), 2 => s.plan.zone.clone(), 4 => format!("{} {}", if s.plan.beside { "beside" } else { "all" }, s.plan.disk), _ => String::new() };
        let at = s.shown.iter().position(|i| s.all[*i].0 == chosen).map_or(if find.is_empty() || s.shown.is_empty() { -1 } else { 0 }, |i| i as i32);
        let rows: Vec<Row> = s.shown.iter().map(|i| { let r = &s.all[*i]; Row { title: r.1.as_str().into(), sub: r.2.as_str().into(), locked: r.3 } }).collect();
        drop(s);
        self.ui.set_rows(ModelRc::new(VecModel::from(rows)));
        self.pick(at);
    }
    fn pick(&self, i: i32) {
        self.ui.set_picked(i);
        self.ui.set_said("".into());
        let mut s = self.s.borrow_mut();
        let Some(code) = s.shown.get(i as usize).map(|k| s.all[*k].0.clone()) else { return };
        match self.ui.get_page() {
            0 => s.plan.locale = code,
            1 => { let mut k = conf::Keyboard::load(); k.layout = code.clone(); s.plan.layout = code; let _ = k.save(); }
            2 => s.plan.zone = code,
            4 => if let Some((how, path)) = code.split_once(' ') { (s.plan.beside, s.plan.disk) = (how == "beside", path.into()) },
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
        let disk = if p.beside { format!("Uses {} of free space on {} ({}). Everything else on it stays.", bytes(d.free()), d.model, d.path) } else if d.holds.is_empty() { format!("Uses all of {} ({}, {}), which is empty.", d.model, bytes(d.size), d.path) } else { format!("ERASES all of {} ({}, {}): {}.", d.model, bytes(d.size), d.path, d.holds.join(", ")) };
        self.ui.set_erases(!p.beside && !d.holds.is_empty());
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
    on!(on_back, |c| c.open(match c.ui.get_page() { 9 => 4, p => p - 1 }));
    on!(on_join, |c| c.join());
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
    #[test] fn offers_disks() {
        let d = Disk { path: "/dev/sda".into(), model: "Big".into(), size: 500_000_000_000, holds: vec!["Windows (99 GB)".into()], ..Default::default() };
        let r = disk_rows(&[d.clone(), Disk { size: 1_000_000, ..d }]);
        assert_eq!(r.len(), 1);
        assert!(r[0].0 == "all /dev/sda" && r[0].2 == "Erases Windows (99 GB)");
    }
}
