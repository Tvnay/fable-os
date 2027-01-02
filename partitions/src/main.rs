//! Fable Partition Manager: every disk as a bar, and what can be done with each piece of it.
mod disks;
#[path = "../../kit/frame.rs"]
mod frame;

use disks::{Disk, Done, FORMATS, MB, Part};
use slint::{Color, ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::{cell::RefCell, process::{Command, Stdio}, rc::Rc, sync::mpsc, time::Duration};
use zbus::blocking::Connection;

slint::include_modules!();

enum Job { Look, Open(String), Change { what: &'static str, id: String, answer: String, format: usize } }
struct State { disks: Vec<Disk>, disk: String, piece: u64 }
struct Ctx { ui: App, to: mpsc::Sender<Job>, s: RefCell<State> }
thread_local! { static CTX: RefCell<Option<Rc<Ctx>>> = const { RefCell::new(None) }; }
fn on_ui(f: impl FnOnce(&Rc<Ctx>) + Send + 'static) { let _ = slint::invoke_from_event_loop(move || { let ctx = CTX.with_borrow(|c| c.clone()); if let Some(c) = ctx { f(&c) } }); }

fn worker(rx: mpsc::Receiver<Job>) {
    let bus = Connection::system();
    for job in rx {
        let bus = match &bus { Ok(b) => b, Err(e) => { let e = e.to_string(); on_ui(move |c| c.said(&Err(e))); continue } };
        let said = match job {
            Job::Look => None,
            Job::Open(path) => Some(disks::open(bus, &path).and_then(|folder| {
                let mut c = Command::new("fable-files").arg(folder).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| format!("fable-files: {e}"))?;
                std::thread::spawn(move || c.wait());
                Ok(String::new())
            })),
            Job::Change { what, id, answer, format } => Some(disks::change(bus, what, &id, &answer, FORMATS[format.min(FORMATS.len() - 1)].1)),
        };
        let all = disks::disks(bus);
        on_ui(move |c| {
            if let Some(r) = &said { c.said(r) }
            match all { Ok(d) => { c.s.borrow_mut().disks = d; c.paint() } Err(e) => c.said(&Err(e)) }
        });
    }
}

fn gb(b: u64) -> String { if b >= 1_000_000_000 { format!("{:.1} GB", b as f64 / 1e9) } else { format!("{} MB", b / 1_000_000) } }
fn kind(p: &Part) -> String { FORMATS.iter().find(|f| f.1 == p.fs).map_or_else(|| p.fs.clone(), |f| f.0.to_owned()) }
/// Free space is grey.
fn tone(n: usize) -> Color {
    const ALL: [u32; 6] = [0x0a6fe8, 0x1f9c90, 0xd97f0a, 0xd9486a, 0x4a7ec8, 0x7a828c];
    Color::from_argb_encoded(0xff00_0000 | ALL[n % ALL.len()])
}
fn id(d: &Disk, p: &Part) -> String { format!("{}|{}|{}", if p.free() { &d.path } else { &p.path }, p.start, p.size) }
fn can(d: &Disk, p: &Part) -> Can {
    let (ours, table) = (p.fixed.is_empty() && !p.free(), !d.table.is_empty());
    let f = |b: u64| (b as f64 / 1e9) as f32;
    let (least, most) = if p.free() { (8 * MB, p.size) } else { (p.least(), p.size + p.room) };
    Can {
        new: p.free() && table, open: ours && ["ext4", "btrfs", "ntfs", "vfat", "exfat"].contains(&p.fs.as_str()), size: table && p.bends() && least < most, name: ours && FORMATS.iter().any(|f| f.1 == p.fs),
        erase: ours, delete: ours && table, whole: !d.fixed(), least: f(least), most: f(most), now: f(p.size),
    }
}
fn note(d: &Disk, p: &Part) -> String {
    if p.fixed == disks::OURS && p.bends() { return "Fable OS runs from here. You can make it smaller while you work, to get room for another partition, and bigger again later.".into() }
    if !p.fixed.is_empty() { return format!("{}, so it stays as it is.", p.fixed) }
    if d.table.is_empty() && !p.free() { return "This disk is one single piece. Erase the disk to divide it.".into() }
    String::new()
}

impl Ctx {
    fn said(&self, r: &Done) {
        self.ui.set_busy(false);
        self.ui.set_failed(r.is_err());
        self.ui.set_status(match r { Ok(t) | Err(t) => t.as_str() }.into());
    }
    fn now<R>(&self, f: impl FnOnce(&Disk, &Part) -> R) -> Option<R> {
        let s = self.s.borrow();
        let d = s.disks.iter().find(|d| d.path == s.disk)?;
        Some(f(d, d.parts.iter().find(|p| p.start == s.piece)?))
    }
    fn paint(&self) {
        let mut s = self.s.borrow_mut();
        let s = &mut *s;
        let at = s.disks.iter().position(|d| d.path == s.disk).unwrap_or(0);
        let Some(d) = s.disks.get(at) else { self.ui.set_drives(Default::default()); return self.ui.set_pieces(Default::default()) };
        s.disk = d.path.clone();
        // The biggest piece is usually the one somebody came for.
        let piece = d.parts.iter().position(|p| p.start == s.piece).or_else(|| (0..d.parts.len()).max_by_key(|&i| d.parts[i].size)).unwrap_or(0);
        self.ui.set_drives(ModelRc::new(VecModel::from_iter(s.disks.iter().map(|d| Drive { name: d.name.as_str().into(), sub: gb(d.size).into(), usb: d.usb }))));
        self.ui.set_drive(at as i32);
        // Small pieces get a width that can still be seen and hit; the others share what is left.
        let least = 0.03;
        let share = |p: &Part| (p.size as f64 / d.size.max(1) as f64).max(least);
        let (all, mut from, mut colour) = (d.parts.iter().map(share).sum::<f64>().max(1e-9), 0., 0);
        self.ui.set_piece(piece as i32);
        self.ui.set_pieces(ModelRc::new(VecModel::from_iter(d.parts.iter().map(|p| {
            let (at, share) = (from, share(p) / all);
            from += share;
            if !p.free() { colour += 1 }
            Piece { name: p.name.as_str().into(), sub: gb(p.size).into(), at: at as f32, share: share as f32, used: p.used.map_or(-1., |u| (u as f64 / p.size.max(1) as f64) as f32), tone: tone(colour.max(1) - 1), free: p.free(), locked: !p.free() && !p.fixed.is_empty() }
        }))));
        let whole = Can { whole: !d.fixed(), ..Default::default() };
        let Some(p) = d.parts.get(piece) else { self.ui.set_can(whole); return self.ui.set_note("".into()) };
        s.piece = p.start;
        let fact = |name: &str, value: String| Fact { name: name.into(), value: value.into() };
        let mut facts = vec![fact("Size", gb(p.size))];
        if !p.free() { facts.insert(0, fact("Made for", if p.fs.is_empty() { "Unknown".into() } else { kind(p) })) }
        if let Some(u) = p.used { facts.push(fact("Used", gb(u))); facts.push(fact("Free", gb(p.size.saturating_sub(u)))) }
        if !p.free() { facts.push(fact("Device", p.path.rsplit('/').next().unwrap_or("").into())) }
        self.ui.set_facts(ModelRc::new(VecModel::from(facts)));
        self.ui.set_note(note(d, p).into());
        self.ui.set_can(can(d, p));
    }
    fn act(&self, sheet: i32, name: &str, format: i32, size: &str) {
        let what = match sheet { 1 => "part-new", 2 => "part-size", 3 => "part-name", 4 => "part-erase", 5 => "part-delete", 6 => "disk-erase", _ => return };
        let whole = { let s = self.s.borrow(); s.disks.iter().find(|d| d.path == s.disk).map(|d| format!("{}|0|{}", d.path, d.size)) };
        let Some(id) = (if sheet == 6 { whole } else { self.now(id) }) else { return };
        // The biggest size on the slider means all of it, to the last byte.
        let all = self.now(can).is_some_and(|c| size.trim().replace(',', ".").parse::<f32>().is_ok_and(|v| v + 0.051 >= c.most));
        let most = self.now(|_, p| (p.size + p.room) as f64 / 1e9).unwrap_or(0.);
        let size = if all { format!("{most:.9}") } else { size.to_owned() };
        let answer = match sheet { 1 => format!("{name}\n{size}"), 2 => size, _ => name.to_owned() };
        self.ui.set_busy(true);
        self.ui.set_status("".into());
        let _ = self.to.send(Job::Change { what, id, answer, format: format.max(0) as usize });
    }
}

fn main() -> Result<(), slint::PlatformError> {
    let ui = App::new()?;
    slint::set_xdg_app_id("fable-partitions")?;
    frame::frame!(ui);
    ui.set_formats(ModelRc::new(VecModel::from_iter(FORMATS.map(|f| SharedString::from(f.0)))));
    let (to, rx) = mpsc::channel();
    let ctx = Rc::new(Ctx { ui, to, s: RefCell::new(State { disks: vec![], disk: String::new(), piece: u64::MAX }) });
    CTX.set(Some(ctx.clone()));
    std::thread::spawn(move || worker(rx));
    let ui = &ctx.ui;
    macro_rules! on { ($set:ident, |$c:ident $(, $a:ident)*| $body:expr) => {{ let w = Rc::downgrade(&ctx); ui.$set(move |$($a),*| if let Some($c) = w.upgrade() { $body }) }} }
    on!(on_pick_drive, |c, i| { { let mut s = c.s.borrow_mut(); if let Some(p) = s.disks.get(i as usize).map(|d| d.path.clone()) { s.disk = p; s.piece = u64::MAX } } c.ui.set_status("".into()); c.paint() });
    on!(on_pick, |c, i| { { let mut s = c.s.borrow_mut(); let at = s.disks.iter().find(|d| d.path == s.disk).and_then(|d| d.parts.get(i as usize)).map(|p| p.start); if let Some(at) = at { s.piece = at } } c.paint() });
    on!(on_open_files, |c| if let Some(p) = c.now(|_, p| p.path.clone()) { c.ui.set_busy(true); let _ = c.to.send(Job::Open(p)); });
    on!(on_do, |c, sheet, name, format, size| c.act(sheet, &name, format, &size));
    let _ = ctx.to.send(Job::Look);
    // Sticks come and go.
    let (tick, w) = (Timer::default(), Rc::downgrade(&ctx));
    tick.start(TimerMode::Repeated, Duration::from_secs(3), move || if let Some(c) = w.upgrade() { if !c.ui.get_busy() && c.ui.get_sheet() == 0 { let _ = c.to.send(Job::Look); } });
    ui.run()?;
    CTX.set(None);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offers_only_what_works() {
        let p = |path: &str, fs: &str, fixed| Part { path: path.into(), fs: fs.into(), fixed, size: 100 << 30, used: Some(10 << 30), ..Default::default() };
        let (ours, usb, start, free) = (p("/a", "btrfs", disks::OURS), p("/b", "exfat", ""), p("/c", "vfat", disks::START), p("", "", ""));
        let d = Disk { table: "gpt".into(), parts: vec![ours.clone()], ..Default::default() };
        let all = |p: &Part| { let c = can(&d, p); [c.new, c.open, c.size, c.name, c.erase, c.delete, c.whole] };
        assert_eq!(all(&ours), [false, false, true, false, false, false, false], "the running system only changes its size");
        assert_eq!(all(&usb), [false, true, false, true, true, true, false]);
        assert_eq!(all(&start), [false; 7]);
        assert_eq!(all(&free), [true, false, false, false, false, false, false]);
    }
}
