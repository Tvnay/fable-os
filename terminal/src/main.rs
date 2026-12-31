//! Trident, the terminal of Fable OS. alacritty_terminal reads what programs print; this file is the window around it.
mod draw;
mod keys;

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop as Pump, EventLoopSender, Msg};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Boundary, Column, Direction, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{cell::Flags, search::RegexSearch, Config, Term, TermDamage, TermMode};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::CursorShape;
use draw::{colour, faint, glass, solid, Canvas, Fonts, CREAM, GOLD, INK};
use smithay_client_toolkit::reexports::client::{
    backend::{Backend, ObjectId}, globals::{registry_queue_init, GlobalListContents}, protocol::{wl_registry, wl_shm, wl_surface::WlSurface}, Connection, Dispatch, EventQueue, Proxy, QueueHandle,
};
use smithay_client_toolkit::shm::{slot::SlotPool, Shm, ShmHandler};
use smithay_clipboard::Clipboard;
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::platform::{modifier_supplement::KeyEventExtModifierSupplement, wayland::WindowAttributesExtWayland};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use winit::window::{CursorIcon, Window, WindowId};

type Res<T> = Result<T, Box<dyn std::error::Error>>;
const PAD: i32 = 10;
const SIZES: std::ops::RangeInclusive<f32> = 6.0..=48.0;
const NORMAL: f32 = 14.0;

/// Tells the window which tab something happened in.
#[derive(Clone)]
struct Say(u64, EventLoopProxy<(u64, Event)>);
impl EventListener for Say { fn send_event(&self, e: Event) { let _ = self.1.send_event((self.0, e)); } }

struct Tab { id: u64, term: Arc<FairMutex<Term<Say>>>, tx: EventLoopSender, title: String, shell: i32, tty: OwnedFd, over: bool }
impl Tab {
    fn write(&self, b: impl Into<std::borrow::Cow<'static, [u8]>>) { let _ = self.tx.send(Msg::Input(b.into())); }
    /// The program in front, if it is not the shell itself.
    fn busy(&self) -> Option<String> {
        let front = unsafe { libc::tcgetpgrp(self.tty.as_raw_fd()) };
        (!self.over && front > 0 && front != self.shell).then(|| std::fs::read_to_string(format!("/proc/{front}/comm")).map_or("A program".into(), |s| s.trim().into()))
    }
    fn folder(&self) -> Option<PathBuf> { std::fs::read_link(format!("/proc/{}/cwd", self.shell)).ok().filter(|p| p.is_dir()) }
}

struct Size { lines: usize, columns: usize }
impl Dimensions for Size {
    fn total_lines(&self) -> usize { self.lines }
    fn screen_lines(&self) -> usize { self.lines }
    fn columns(&self) -> usize { self.columns }
}

/// The window's memory, shared with the window manager. winit owns the window; this only hands it pictures.
struct Screen { queue: EventQueue<Memory>, memory: Memory, pool: SlotPool, surface: WlSurface }
struct Memory(Shm);
impl ShmHandler for Memory { fn shm_state(&mut self) -> &mut Shm { &mut self.0 } }
smithay_client_toolkit::delegate_shm!(Memory);
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Memory {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
impl Screen {
    fn new(window: &Window) -> Res<Screen> {
        let (RawDisplayHandle::Wayland(d), RawWindowHandle::Wayland(s)) = (window.display_handle()?.as_raw(), window.window_handle()?.as_raw()) else { return Err("this is not a Wayland session".into()) };
        // Both belong to winit's window, which lives until the program ends.
        let c = Connection::from_backend(unsafe { Backend::from_foreign_display(d.display.as_ptr().cast()) });
        let surface = WlSurface::from_id(&c, unsafe { ObjectId::from_ptr(WlSurface::interface(), s.surface.as_ptr().cast()) }?)?;
        let (globals, queue) = registry_queue_init::<Memory>(&c)?;
        let memory = Memory(Shm::bind(&globals, &queue.handle())?);
        let pool = SlotPool::new(1024 * 1024, &memory.0)?;
        Ok(Screen { queue, memory, pool, surface })
    }
    fn show(&mut self, w: i32, h: i32, changed: &[(i32, i32, i32, i32)], paint: impl FnOnce(&mut Canvas)) -> Res<()> {
        self.queue.dispatch_pending(&mut self.memory)?;
        let (buffer, bytes) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888)?;
        let (_, px, _) = unsafe { bytes.align_to_mut::<u32>() }; // the pool hands out memory in steps of 64 bytes
        paint(&mut Canvas { px, w, h });
        buffer.attach_to(&self.surface)?;
        for &(x, y, w, h) in changed { self.surface.damage_buffer(x, y, w, h) }
        self.surface.commit();
        Ok(())
    }
}

#[derive(Default)]
struct Start { folder: Option<PathBuf>, hold: bool, run: Option<Vec<String>> }
struct App {
    start: Start, proxy: EventLoopProxy<(u64, Event)>, window: Option<Arc<Window>>, screen: Option<Screen>, clipboard: Option<Clipboard>,
    fonts: Fonts, size: f32, scale: f32, tabs: Vec<Tab>, at: usize, next: u64,
    keys: ModifiersState, mouse: (i32, i32), pressed: Option<MouseButton>, clicks: (u8, Instant, Point), wheel: f64,
    search: Option<String>, note: String, typing: String, focused: bool, all: bool,
}

impl App {
    fn wh(&self) -> (i32, i32) { self.window.as_ref().map_or((800, 500), |w| { let s = w.inner_size(); (s.width.max(1) as i32, s.height.max(1) as i32) }) }
    fn bar(&self) -> i32 { if self.tabs.len() > 1 { self.fonts.ch + 12 } else { 0 } }
    fn foot(&self) -> i32 { if self.search.is_some() || !self.note.is_empty() { self.fonts.ch + 12 } else { 0 } }
    fn grid(&self) -> WindowSize {
        let ((w, h), f) = (self.wh(), &self.fonts);
        WindowSize { num_cols: ((w - 2 * PAD) / f.cw).max(2) as u16, num_lines: ((h - 2 * PAD - self.bar() - self.foot()) / f.ch).max(1) as u16, cell_width: f.cw as u16, cell_height: f.ch as u16 }
    }
    fn redraw(&mut self) { self.all = true; if let Some(w) = &self.window { w.request_redraw() } }
    fn fit(&mut self) {
        let g = self.grid();
        for t in &self.tabs {
            let mut term = t.term.lock();
            if (term.columns(), term.screen_lines()) == (g.num_cols as usize, g.num_lines as usize) { continue }
            term.resize(Size { lines: g.num_lines as usize, columns: g.num_cols as usize });
            let _ = t.tx.send(Msg::Resize(g));
        }
        self.redraw();
    }
    fn say(&mut self, note: String) { if self.note != note { self.note = note; self.fit() } }

    fn open(&mut self, folder: Option<PathBuf>, run: Option<Vec<String>>) -> Res<()> {
        self.next += 1;
        let (id, g, say) = (self.next, self.grid(), Say(self.next, self.proxy.clone()));
        let shell = run.and_then(|r| r.split_first().map(|(p, a)| tty::Shell::new(p.clone(), a.to_vec())));
        let folder = folder.or_else(|| std::env::var_os("HOME").map(PathBuf::from)).filter(|p| p.is_dir());
        let env = [("TERM", "xterm-256color"), ("COLORTERM", "truecolor"), ("TERM_PROGRAM", "Trident")].map(|(k, v)| (k.to_string(), v.to_string())).into();
        let pty = tty::new(&tty::Options { shell, working_directory: folder, drain_on_exit: true, env }, g, id)?;
        let term = Term::new(Config { scrolling_history: 10_000, ..Default::default() }, &Size { lines: g.num_lines as usize, columns: g.num_cols as usize }, say.clone());
        let term = Arc::new(FairMutex::new(term));
        let (shell, tty) = (pty.child().id() as i32, pty.file().try_clone()?.into());
        let pump = Pump::new(term.clone(), say, pty, true, false)?;
        let tx = pump.channel();
        pump.spawn();
        self.tabs.push(Tab { id, term, tx, title: "Trident".into(), shell, tty, over: false });
        self.at = self.tabs.len() - 1;
        self.turn(self.at);
        Ok(())
    }
    fn turn(&mut self, to: usize) {
        self.at = to.min(self.tabs.len().saturating_sub(1));
        if let (Some(w), Some(t)) = (&self.window, self.tabs.get(self.at)) { w.set_title(&t.title) }
        self.fit();
    }
    /// Closing twice is needed while something still runs, so that a long job is not lost to a wrong click.
    fn may_close(&mut self, which: Option<usize>) -> bool {
        let busy = self.tabs.iter().enumerate().filter(|(i, _)| which.is_none_or(|w| w == *i)).find_map(|(_, t)| t.busy());
        let Some(name) = busy else { return true };
        let note = format!("{name} is still running. Close again to stop it.");
        if self.note == note { return true }
        self.say(note);
        false
    }
    fn close(&mut self, i: usize, l: &ActiveEventLoop) {
        if i >= self.tabs.len() { return }
        let _ = self.tabs.remove(i).tx.send(Msg::Shutdown);
        self.note.clear();
        if self.tabs.is_empty() { return l.exit() }
        self.turn(if self.at > i { self.at - 1 } else { self.at });
    }
    fn zoom(&mut self, size: f32) {
        self.size = size.clamp(*SIZES.start(), *SIZES.end());
        self.fonts.resize(self.size * self.scale);
        let file = size_file();
        let _ = file.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(file, self.size.to_string());
        self.fit();
    }
    fn scroll(&mut self, s: Scroll) { if let Some(t) = self.tabs.get(self.at) { t.term.lock().scroll_display(s) } self.redraw(); }
    fn type_in(&mut self, b: Vec<u8>) {
        let Some(t) = self.tabs.get(self.at) else { return };
        { let mut term = t.term.lock(); term.scroll_display(Scroll::Bottom); term.selection = None }
        t.write(b);
        self.redraw();
    }
    fn paste(&mut self, primary: bool) {
        let Some(s) = self.clipboard.as_ref().and_then(|c| if primary { c.load_primary() } else { c.load() }.ok()) else { return };
        if let Some(q) = &mut self.search { q.extend(s.chars().filter(|c| !c.is_control())); return self.redraw() }
        let bracketed = self.tabs.get(self.at).is_some_and(|t| t.term.lock().mode().contains(TermMode::BRACKETED_PASTE));
        self.type_in(keys::paste(&s, bracketed).into_bytes());
    }
    fn copy(&self, primary: bool) {
        let s = self.tabs.get(self.at).and_then(|t| t.term.lock().selection_to_string()).filter(|s| !s.is_empty());
        if let (Some(c), Some(s)) = (&self.clipboard, s) { if primary { c.store_primary(s) } else { c.store(s) } }
    }
    /// Marks the next match, upwards by default because the newest text is at the bottom.
    fn find(&mut self, d: Direction) {
        let (Some(q), Some(t)) = (&self.search, self.tabs.get(self.at)) else { return };
        let mut term = t.term.lock();
        if q.is_empty() { term.selection = None; drop(term); return self.redraw() }
        let literal: String = q.chars().flat_map(|c| (!c.is_alphanumeric() && c.is_ascii() && c != ' ').then_some('\\').into_iter().chain([c])).collect();
        let Ok(mut re) = RegexSearch::new(&literal) else { return };
        let now = term.selection.as_ref().and_then(|s| s.to_range(&*term));
        let from = match (now, d) {
            (Some(r), Direction::Left) => r.start.sub(&*term, Boundary::None, 1),
            (Some(r), Direction::Right) => r.end.add(&*term, Boundary::None, 1),
            _ => Point::new(term.bottommost_line(), term.last_column()),
        };
        if let Some(m) = term.search_next(&mut re, from, d, d, None) {
            let mut s = Selection::new(SelectionType::Simple, *m.start(), Side::Left);
            s.update(*m.end(), Side::Right);
            term.selection = Some(s);
            term.scroll_to_point(*m.start());
        } else { term.selection = None }
        drop(term);
        self.redraw();
    }

    fn key(&mut self, e: KeyEvent, l: &ActiveEventLoop) {
        if e.state != ElementState::Pressed { return }
        let m = self.keys;
        let plain = e.key_without_modifiers();
        let had_note = !self.note.is_empty();
        if let Key::Named(k) = &plain && m.shift_key() && !m.control_key() {
            let s = match k { NamedKey::PageUp => Some(Scroll::PageUp), NamedKey::PageDown => Some(Scroll::PageDown), NamedKey::Home => Some(Scroll::Top), NamedKey::End => Some(Scroll::Bottom), _ => None };
            if let Some(s) = s { return self.scroll(s) }
        }
        if m.control_key() {
            let (n, last) = (self.at, self.tabs.len() - 1);
            let step = |back: bool| if back { if n == 0 { last } else { n - 1 } } else if n == last { 0 } else { n + 1 };
            match &plain {
                Key::Named(NamedKey::Tab) => return self.turn(step(m.shift_key())),
                Key::Named(NamedKey::PageUp) => return self.turn(step(true)),
                Key::Named(NamedKey::PageDown) => return self.turn(step(false)),
                Key::Character(c) => match (c.to_lowercase().as_str(), m.shift_key()) {
                    ("c", true) => return self.copy(false),
                    ("v", true) => return self.paste(false),
                    ("t", true) => { let f = self.tabs[n].folder(); if let Err(e) = self.open(f, None) { self.say(format!("Could not open a tab: {e}")) } return }
                    ("n", true) => {
                        let mut c = std::process::Command::new(std::env::current_exe().unwrap_or("trident".into()));
                        if let Some(f) = self.tabs[n].folder() { c.arg("--workdir").arg(f); }
                        if let Ok(mut child) = c.spawn() { std::thread::spawn(move || child.wait()); }
                        return;
                    }
                    ("w", true) => { if self.may_close(Some(n)) { self.close(n, l) } return }
                    ("f", true) => { self.note.clear(); self.search = if self.search.is_some() { None } else { Some(String::new()) }; return self.fit() }
                    ("=" | "+", _) => return self.zoom(self.size + 1.0),
                    ("-", _) => return self.zoom(self.size - 1.0),
                    ("0", _) => return self.zoom(NORMAL),
                    _ => {}
                },
                _ => {}
            }
        }
        if let Some(q) = &mut self.search {
            match &e.logical_key {
                Key::Named(NamedKey::Escape) => { self.search = None; return self.fit() }
                Key::Named(NamedKey::Enter) => return self.find(if m.shift_key() { Direction::Right } else { Direction::Left }),
                Key::Named(NamedKey::Backspace) => { q.pop(); }
                _ => if let Some(t) = e.text.as_ref().filter(|t| !m.control_key() && !t.chars().any(char::is_control)) { q.push_str(t) } else { return },
            }
            if let Some(t) = self.tabs.get(self.at) { t.term.lock().selection = None }
            return self.find(Direction::Left);
        }
        if self.tabs[self.at].over { if plain == Key::Named(NamedKey::Enter) { self.close(self.at, l) } return }
        let app = self.tabs[self.at].term.lock().mode().contains(TermMode::APP_CURSOR);
        if let Some(b) = keys::bytes(&e.logical_key, e.text_with_all_modifiers(), m, app) {
            if had_note { self.say(String::new()) }
            self.type_in(b)
        }
    }

    fn cell(&self) -> Option<(Point, Side)> {
        let (t, f) = (self.tabs.get(self.at)?.term.lock(), &self.fonts);
        let (x, y) = (self.mouse.0 - PAD, self.mouse.1 - PAD - self.bar());
        let column = (x / f.cw).clamp(0, t.columns() as i32 - 1);
        let line = y.div_euclid(f.ch).clamp(0, t.screen_lines() as i32 - 1);
        Some((Point::new(Line(line - t.grid().display_offset() as i32), Column(column as usize)), if x - column * f.cw < f.cw / 2 { Side::Left } else { Side::Right }))
    }
    /// For programs that use the mouse themselves, such as htop. Shift keeps the mouse for selecting.
    fn report(&self, button: u8, down: bool) -> bool {
        let Some((t, (p, _))) = self.tabs.get(self.at).zip(self.cell()) else { return false };
        let mode = *t.term.lock().mode();
        if self.keys.shift_key() || !mode.intersects(TermMode::MOUSE_MODE) { return false }
        let b = button + 8 * self.keys.alt_key() as u8 + 16 * self.keys.control_key() as u8;
        let (x, y) = (p.column.0 + 1, p.line.0.max(0) as usize + 1);
        if mode.contains(TermMode::SGR_MOUSE) { t.write(format!("\x1b[<{b};{x};{y}{}", if down { 'M' } else { 'm' }).into_bytes()) }
        else if x < 224 && y < 224 { t.write(vec![27, b'[', b'M', 32 + if down { b } else { b | 3 }, 32 + x as u8, 32 + y as u8]) }
        true
    }
    fn press(&mut self, button: MouseButton, down: bool, l: &ActiveEventLoop) {
        let code = match button { MouseButton::Left => 0, MouseButton::Middle => 1, MouseButton::Right => 2, _ => return };
        if down && self.mouse.1 < self.bar() {
            let i = (self.mouse.0 / (self.wh().0 / self.tabs.len() as i32).max(1)).clamp(0, self.tabs.len() as i32 - 1) as usize;
            let cross = self.mouse.0 >= (i as i32 + 1) * (self.wh().0 / self.tabs.len() as i32) - 3 * self.fonts.cw;
            if button == MouseButton::Middle || button == MouseButton::Left && cross { if self.may_close(Some(i)) { self.close(i, l) } } else { self.turn(i) }
            return;
        }
        self.pressed = down.then_some(button);
        if self.report(code, down) { return }
        match (button, down) {
            (MouseButton::Left, true) => {
                let Some((p, side)) = self.cell() else { return };
                let again = self.clicks.1.elapsed() < Duration::from_millis(400) && self.clicks.2 == p;
                self.clicks = (if again { self.clicks.0 % 3 + 1 } else { 1 }, Instant::now(), p);
                let kind = match self.clicks.0 { 1 if self.keys.control_key() => SelectionType::Block, 1 => SelectionType::Simple, 2 => SelectionType::Semantic, _ => SelectionType::Lines };
                self.tabs[self.at].term.lock().selection = Some(Selection::new(kind, p, side));
                self.redraw();
            }
            (MouseButton::Left, false) => self.copy(true),
            (MouseButton::Middle, true) => self.paste(true),
            _ => {}
        }
    }
    fn drag(&mut self) {
        let Some(b) = self.pressed else { return };
        let mode = *self.tabs[self.at].term.lock().mode();
        if mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) && self.report(32 + match b { MouseButton::Left => 0, MouseButton::Middle => 1, _ => 2 }, true) { return }
        if b != MouseButton::Left { return }
        let top = PAD + self.bar();
        let out = if self.mouse.1 < top { 1 } else if self.mouse.1 > self.wh().1 - PAD - self.foot() { -1 } else { 0 };
        if out != 0 { self.tabs[self.at].term.lock().scroll_display(Scroll::Delta(out)) }
        if let Some((p, side)) = self.cell() && let Some(s) = &mut self.tabs[self.at].term.lock().selection { s.update(p, side) }
        self.redraw();
    }
    fn roll(&mut self, d: MouseScrollDelta) {
        self.wheel += match d { MouseScrollDelta::LineDelta(_, y) => y as f64 * 3.0, MouseScrollDelta::PixelDelta(p) => p.y / self.fonts.ch as f64 };
        let n = self.wheel.trunc() as i32;
        self.wheel -= n as f64;
        if n == 0 { return }
        if self.keys.control_key() { return self.zoom(self.size + n.signum() as f32) }
        let mode = *self.tabs[self.at].term.lock().mode();
        if mode.intersects(TermMode::MOUSE_MODE) && !self.keys.shift_key() { for _ in 0..n.abs() { self.report(if n > 0 { 64 } else { 65 }, true); } }
        else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) { self.tabs[self.at].write((if n > 0 { "\x1bOA" } else { "\x1bOB" }).repeat(n.unsigned_abs() as usize).into_bytes()) }
        else { self.scroll(Scroll::Delta(n)) }
    }

    fn paint(&mut self) {
        let ((w, h), bar, foot) = (self.wh(), self.bar(), self.foot());
        let App { screen: Some(screen), fonts, tabs, at, search, note, typing, focused, all, window: Some(window), .. } = self else { return };
        let Some(tab) = tabs.get(*at) else { return };
        let (cw, ch, top) = (fonts.cw, fonts.ch, PAD + bar);
        let mut term = tab.term.lock();
        let mut changed = vec![(0, 0, w, h)];
        if !*all && let TermDamage::Partial(lines) = term.damage() { changed = lines.map(|l| (0, top + l.line as i32 * ch, w, ch)).collect() }
        term.reset_damage();
        *all = false;
        if changed.is_empty() { return }
        window.pre_present_notify();
        let done = screen.show(w, h, &changed, |c| {
            c.fill((0, 0, w, h), glass(INK));
            let r = term.renderable_content();
            let place = |p: Point| (PAD + p.column.0 as i32 * cw, top + (p.line.0 + r.display_offset as i32) * ch);
            let cursor = r.cursor;
            // Letters of Indian scripts join, so neighbours of one look are drawn as one word.
            let mut word: Option<(Point, Vec<char>, i32, u8, alacritty_terminal::vte::ansi::Rgb)> = None;
            let flush = |c: &mut Canvas, fonts: &mut Fonts, w: Option<(Point, Vec<char>, i32, u8, _)>| if let Some((p, s, n, style, ink)) = w { let (x, y) = place(p); fonts.cell(c, x, y, s[0], Some(&s[1..]), n, style, ink) };
            for cell in r.display_iter {
                let f = cell.flags;
                if f.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) { continue }
                let ((x, y), wide) = (place(cell.point), 1 + f.contains(Flags::WIDE_CHAR) as i32);
                let (mut ink, mut back) = (colour(cell.fg, r.colors), colour(cell.bg, r.colors));
                let mut clear = draw::is_background(cell.bg);
                if f.contains(Flags::DIM) { ink = faint(ink) }
                if f.contains(Flags::INVERSE) { (ink, back, clear) = (back, ink, false) }
                if r.selection.is_some_and(|s| s.contains(cell.point)) { (ink, back, clear) = (INK, GOLD, false) }
                let area = (x, y, cw * wide, ch);
                if !clear { c.fill(area, solid(back)) }
                if cursor.point == cell.point {
                    let gold = colour(alacritty_terminal::vte::ansi::Color::Named(alacritty_terminal::vte::ansi::NamedColor::Cursor), r.colors);
                    match cursor.shape {
                        CursorShape::Hidden => {}
                        _ if !*focused => c.frame(area, solid(gold)),
                        CursorShape::Block => { c.fill(area, solid(gold)); ink = INK }
                        CursorShape::Beam => c.fill((x, y, (cw / 5).max(2), ch), solid(gold)),
                        CursorShape::Underline => c.fill((x, y + ch - 2, area.2, 2), solid(gold)),
                        CursorShape::HollowBlock => c.frame(area, solid(gold)),
                    }
                }
                let style = f.contains(Flags::BOLD) as u8 + 2 * f.contains(Flags::ITALIC) as u8;
                let joins = ('\u{900}'..='\u{dff}').contains(&cell.c) && !f.contains(Flags::HIDDEN);
                if !joins || !word.as_ref().is_some_and(|(p, _, n, s, i)| p.line == cell.point.line && p.column.0 + *n as usize == cell.point.column.0 && (*s, *i) == (style, ink)) { flush(c, fonts, word.take()) }
                if joins {
                    let (_, s, n, ..) = word.get_or_insert((cell.point, vec![], 0, style, ink));
                    s.push(cell.c);
                    s.extend(cell.zerowidth().into_iter().flatten());
                    *n += wide;
                } else if !f.contains(Flags::HIDDEN) { fonts.cell(c, x, y, cell.c, cell.zerowidth(), wide, style, ink) }
                if f.intersects(Flags::ALL_UNDERLINES) { c.fill((x, y + ch - 2, area.2, 1), solid(ink)) }
                if f.contains(Flags::STRIKEOUT) { c.fill((x, y + ch / 2, area.2, 1), solid(ink)) }
            }
            flush(c, fonts, word);
            if !typing.is_empty() {
                let ((x, y), n) = (place(cursor.point), typing.chars().count() as i32);
                c.fill((x, y, n * cw, ch), solid(INK));
                fonts.text(c, x, y, typing, GOLD);
                c.fill((x, y + ch - 2, n * cw, 1), solid(GOLD));
            }
            let (back, seen) = (term.history_size() as i32, term.screen_lines() as i32);
            if r.display_offset > 0 {
                let room = h - bar - foot;
                let tall = (room * seen / (back + seen)).max(24);
                c.tint((w - 6, bar + (room - tall) * (back - r.display_offset as i32) / back, 4, tall), GOLD, 150);
            }
            if bar > 0 {
                let each = w / tabs.len() as i32;
                c.tint((0, 0, w, bar), CREAM, 16);
                for (i, t) in tabs.iter().enumerate() {
                    let x = i as i32 * each;
                    if i == *at { c.tint((x, 0, each, bar), GOLD, 40); c.fill((x, bar - 2, each, 2), solid(GOLD)) }
                    let ink = if i == *at { CREAM } else { faint(CREAM) };
                    fonts.text(c, x + PAD, 6, &short(&t.title, ((each - PAD) / cw - 4).max(0) as usize), ink);
                    fonts.text(c, x + each - 2 * cw, 6, "×", ink);
                }
            }
            if foot > 0 {
                c.tint((0, h - foot, w, foot), GOLD, 40);
                let s = match search { Some(q) if note.is_empty() => format!("Find: {q}▏  Enter: older   Shift+Enter: newer   Esc: close"), _ => note.clone() };
                fonts.text(c, PAD, h - foot + 6, &short(&s, ((w - 2 * PAD) / cw) as usize), CREAM);
            }
        });
        if let Err(e) = done { eprintln!("trident: could not draw: {e}") }
    }
}

fn short(s: &str, room: usize) -> String { if s.chars().count() <= room { s.into() } else { s.chars().take(room.saturating_sub(1)).chain(['…']).collect() } }
fn size_file() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")).join("fable-os/terminal-size")
}

impl ApplicationHandler<(u64, Event)> for App {
    fn resumed(&mut self, l: &ActiveEventLoop) {
        if self.window.is_some() { return }
        let size = winit::dpi::LogicalSize::new(820.0, 520.0);
        let ready = (|| -> Res<()> {
            let window = Arc::new(l.create_window(Window::default_attributes().with_title("Trident").with_name("trident", "").with_inner_size(size).with_transparent(true).with_blur(true))?);
            window.set_ime_allowed(true);
            window.set_cursor(CursorIcon::Text);
            if let RawDisplayHandle::Wayland(d) = window.display_handle()?.as_raw() { self.clipboard = Some(unsafe { Clipboard::new(d.display.as_ptr()) }) }
            self.scale = window.scale_factor() as f32;
            self.fonts.resize(self.size * self.scale);
            self.screen = Some(Screen::new(&window)?);
            self.window = Some(window);
            let s = std::mem::take(&mut self.start);
            self.start.hold = s.hold;
            self.open(s.folder, s.run)
        })();
        if let Err(e) = ready { eprintln!("trident: {e}"); std::process::exit(1) }
    }
    fn user_event(&mut self, l: &ActiveEventLoop, (id, e): (u64, Event)) {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else { return };
        let g = self.grid();
        let t = &mut self.tabs[i];
        match e {
            Event::Wakeup => if i == self.at && let Some(w) = &self.window { w.request_redraw() },
            Event::PtyWrite(s) => t.write(s.into_bytes()),
            Event::Title(_) | Event::ResetTitle => {
                t.title = if let Event::Title(s) = e { s.chars().filter(|c| !c.is_control()).take(200).collect() } else { "Trident".into() };
                if i == self.at && let Some(w) = &self.window { w.set_title(&t.title) }
                if self.tabs.len() > 1 { self.redraw() }
            }
            Event::ColorRequest(n, f) => { let c = t.term.lock().colors()[n].unwrap_or_else(|| draw::standard(n)); t.write(f(c).into_bytes()) }
            Event::TextAreaSizeRequest(f) => t.write(f(g).into_bytes()),
            Event::ClipboardStore(_, s) => if let Some(c) = &self.clipboard { c.store(s) },
            Event::Bell => if !self.focused && let Some(w) = &self.window { w.request_user_attention(Some(winit::window::UserAttentionType::Informational)) },
            Event::ChildExit(_) | Event::Exit => if self.start.hold { if !t.over { t.over = true; self.say("Finished. Press Enter to close.".into()) } } else { self.close(i, l) },
            _ => {}
        }
    }
    fn window_event(&mut self, l: &ActiveEventLoop, _: WindowId, e: WindowEvent) {
        if self.tabs.is_empty() { return }
        match e {
            WindowEvent::CloseRequested => if self.may_close(None) { l.exit() },
            WindowEvent::Resized(_) => self.fit(),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => { self.scale = scale_factor as f32; self.fonts.resize(self.size * self.scale); self.fit() }
            WindowEvent::RedrawRequested => self.paint(),
            WindowEvent::Focused(on) => {
                self.focused = on;
                let t = &self.tabs[self.at];
                let wants = t.term.lock().mode().contains(TermMode::FOCUS_IN_OUT);
                if wants { t.write(if on { &b"\x1b[I"[..] } else { &b"\x1b[O"[..] }) }
                self.redraw();
            }
            WindowEvent::ModifiersChanged(m) => self.keys = m.state(),
            WindowEvent::KeyboardInput { event, .. } => self.key(event, l),
            WindowEvent::Ime(Ime::Preedit(s, _)) => { self.typing = s; self.redraw() }
            WindowEvent::Ime(Ime::Commit(s)) => { self.typing.clear(); if let Some(q) = &mut self.search { q.push_str(&s); self.find(Direction::Left) } else { self.type_in(s.into_bytes()) } }
            WindowEvent::CursorMoved { position, .. } => { self.mouse = (position.x as i32, position.y as i32); self.drag() }
            WindowEvent::MouseInput { state, button, .. } => self.press(button, state == ElementState::Pressed, l),
            WindowEvent::MouseWheel { delta, .. } => self.roll(delta),
            _ => {}
        }
    }
}

fn arguments(mut a: impl Iterator<Item = String>) -> Result<Start, String> {
    let mut s = Start::default();
    while let Some(x) = a.next() {
        match x.as_str() {
            "--workdir" | "--working-directory" => s.folder = Some(a.next().ok_or("--workdir needs a folder")?.into()),
            "--hold" => s.hold = true,
            "-e" => { s.run = Some(a.collect()); if s.run.as_ref().is_some_and(|r| r.is_empty()) { return Err("-e needs a command".into()) } break }
            _ => return Err("Usage: trident [--workdir FOLDER] [--hold] [-e COMMAND ...]".into()),
        }
    }
    Ok(s)
}

fn main() {
    let start = arguments(std::env::args().skip(1)).unwrap_or_else(|e| { eprintln!("{e}"); std::process::exit(2) });
    let size = std::fs::read_to_string(size_file()).ok().and_then(|s| s.trim().parse().ok()).filter(|s| SIZES.contains(s)).unwrap_or(NORMAL);
    let run = || -> Res<()> {
        let l = EventLoop::with_user_event().build()?;
        let proxy = l.create_proxy();
        let mut app = App {
            start, proxy, window: None, screen: None, clipboard: None, fonts: Fonts::new(size), size, scale: 1.0, tabs: vec![], at: 0, next: 0,
            keys: ModifiersState::empty(), mouse: (0, 0), pressed: None, clicks: (0, Instant::now(), Point::new(Line(0), Column(0))), wheel: 0.0,
            search: None, note: String::new(), typing: String::new(), focused: true, all: true,
        };
        l.run_app(&mut app)?;
        app.clipboard = None; // before the connection it uses goes away
        app.screen = None;
        Ok(())
    };
    if let Err(e) = run() { eprintln!("trident: {e}"); std::process::exit(1) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn reads_arguments() {
        let a = |s: &str| arguments(s.split(' ').map(String::from));
        let s = a("--workdir /tmp --hold -e sh -c --hold").unwrap();
        assert_eq!((s.folder.unwrap().to_str().unwrap(), s.hold, s.run.unwrap().join(" ")), ("/tmp", true, "sh -c --hold".into()));
        assert!(a("-e").is_err() && a("--what").is_err());
    }
    #[test] fn shortens() { assert_eq!((short("abc", 3), short("abcd", 3)), ("abc".into(), "ab…".into())); }
}
