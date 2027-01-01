//! Takes a picture of an area, a window or the whole screen.
//! `fable-shot [screen] [x,y,w,h]…`: the shell passes the places of the open windows, the front one first.
//! The screen stands still while one chooses, so menus and moving things can be caught.
#[allow(dead_code)] // the shell uses the rest
#[path = "../draw.rs"]
mod draw;
#[allow(dead_code)]
#[path = "../theme.rs"]
mod theme;

use draw::{At, Painter, Rect, Scene};
use resvg::tiny_skia::{IntRect, Pixmap};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, FrameCallbackData},
    delegate_dispatch2, delegate_registry,
    output::{OutputHandler, OutputState},
    reexports::client::{
        Connection, QueueHandle,
        globals::registry_queue_init,
        protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface::WlSurface},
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
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
    },
    shm::{Shm, ShmHandler, slot::SlotPool},
};
use std::{path::PathBuf, process::Command};

#[derive(Clone, Copy, PartialEq, Debug)]
enum How { Area, Window, Screen }
const HOWS: [(How, &str); 3] = [(How::Area, "Area"), (How::Window, "Window"), (How::Screen, "Whole screen")];
const TILE: f32 = 116.;

struct Shot {
    registry: RegistryState, outputs: OutputState, seats: SeatState, shm: Shm, pool: SlotPool, compositor: CompositorState,
    layer: Option<LayerSurface>, pointer: Option<ThemedPointer>, keyboard: Option<wl_keyboard::WlKeyboard>, painter: Painter,
    /// The whole screen as it was, in its own pixels.
    still: Pixmap,
    /// The same for the screen: what will be in the picture, and darker, what will not. Last, what is drawn on top.
    clear: Vec<u8>, dark: Vec<u8>, over: Vec<u8>,
    /// Something changed, and the last drawing has not reached the screen yet. The mouse moves far more often than that.
    dirty: bool, waiting: bool,
    windows: Vec<Rect>, accent: String,
    size: (u32, u32), how: How, at: (f32, f32), from: Option<(f32, f32)>, area: Option<Rect>, exit: Option<Option<Rect>>,
}

/// The rectangle between two corners, whichever way it was drawn, inside the screen.
fn between(a: (f32, f32), b: (f32, f32), size: (u32, u32)) -> Rect {
    let fit = |v: f32, m: u32| v.clamp(0., m as f32);
    let (x0, x1, y0, y1) = (fit(a.0.min(b.0), size.0), fit(a.0.max(b.0), size.0), fit(a.1.min(b.1), size.1), fit(a.1.max(b.1), size.1));
    Rect(x0, y0, x1 - x0, y1 - y0)
}
/// The same place in the pixels of the picture. Never empty and never outside.
fn pixels(r: Rect, k: f32, w: u32, h: u32) -> Option<IntRect> {
    let (x, y) = ((r.0 * k).round().max(0.) as i32, (r.1 * k).round().max(0.) as i32);
    let (x1, y1) = ((((r.0 + r.2) * k).round() as i32).min(w as i32), (((r.1 + r.3) * k).round() as i32).min(h as i32));
    IntRect::from_ltrb(x, y, x1, y1)
}
fn read_rect(s: &str) -> Option<Rect> {
    let mut n = s.split(',').map(|n| n.parse::<f32>().ok().filter(|n| n.is_finite()));
    Some(Rect(n.next()??, n.next()??, n.next()??, n.next()??))
}

/// The picture in the screen's order of colours, `light` parts of 255 as bright.
fn shade(rgba: &[u8], light: u32) -> Vec<u8> {
    let dim = |v: u8| (v as u32 * light / 255) as u8;
    rgba.chunks_exact(4).flat_map(|p| [dim(p[2]), dim(p[1]), dim(p[0]), 255]).collect()
}

impl Shot {
    fn bar(&self) -> Rect { Rect((self.size.0 as f32 - TILE * 3. - 12.) / 2., self.size.1 as f32 - 180., TILE * 3. + 12., 50.) }
    fn tile(&self, p: (f32, f32)) -> Option<How> {
        let b = self.bar();
        (0..3).find(|i| Rect(b.0 + 6. + TILE * *i as f32, b.1, TILE, b.3).has(p)).map(|i| HOWS[i].0)
    }
    /// What would be taken now.
    fn chosen(&self) -> Option<Rect> {
        match self.how {
            How::Area => self.area.filter(|r| r.2 >= 4. && r.3 >= 4.),
            How::Window => self.windows.iter().find(|w| w.has(self.at)).map(|w| between((w.0, w.1), (w.0 + w.2, w.1 + w.3), self.size)),
            How::Screen => Some(Rect(0., 0., self.size.0 as f32, self.size.1 as f32)),
        }
    }
    fn draw(&mut self, qh: &QueueHandle<Self>) {
        if self.size.0 == 0 || !self.dirty || self.waiting { return }
        self.dirty = false;
        let (w, h) = (self.still.width(), self.still.height());
        let k = w as f32 / self.size.0 as f32;
        let mut s = Scene::<()>::default();
        let sw = self.size.0 as f32;
        let r = self.chosen();
        if let Some(r) = r {
            s.svg += &format!(r##"<rect x="{}" y="{}" width="{}" height="{}" fill="none" stroke="#ffffff" stroke-width="1.5"/>"##, r.0, r.1, r.2, r.3);
            if self.from.is_some() { s.text(At::Middle, (r.0 + r.2 / 2.).clamp(50., sw - 50.), if r.1 > 24. { r.1 - 8. } else { r.1 + 20. }, 12.5, 600, "#ffffff", 1., &format!("{} × {}", (r.2 * k).round(), (r.3 * k).round())) }
        }
        if self.from.is_none() {
            let b = self.bar();
            s.rect(b, 16., "#1e1e21", 0.92);
            for (i, (how, name)) in HOWS.iter().enumerate() {
                let x = b.0 + 6. + TILE * i as f32;
                if *how == self.how { s.rect(Rect(x, b.1 + 6., TILE, b.3 - 12.), 11., &self.accent, 1.) }
                s.text(At::Middle, x + TILE / 2., b.1 + 30., 13., 600, "#ffffff", 1., name);
            }
            let hint = match self.how { How::Area => "Draw a frame around what you want", How::Window => "Click a window", How::Screen => "Click anywhere" };
            s.text(At::Middle, sw / 2., b.1 + 72., 12.5, 500, "#ffffff", 0.95, &format!("{hint}. Tab changes, Esc stops."));
        }
        let Ok((buffer, canvas)) = self.pool.create_buffer(w as i32, h as i32, w as i32 * 4, wl_shm::Format::Xrgb8888) else { self.exit = Some(None); return };
        canvas.copy_from_slice(&self.dark);
        if let Some(p) = r.and_then(|r| pixels(r, k, w, h)) {
            let (x, long, row) = (p.x() as usize * 4, p.width() as usize * 4, w as usize * 4);
            for from in (p.top() as usize..p.bottom() as usize).map(|y| y * row + x) { canvas[from..from + long].copy_from_slice(&self.clear[from..from + long]) }
        }
        self.painter.paint(&s, &mut self.over, w, h, k);
        for (c, o) in canvas.chunks_exact_mut(4).zip(self.over.chunks_exact(4)).filter(|(_, o)| o[3] > 0) {
            let a = 255 - o[3] as u32;
            for i in 0..3 { c[i] = (o[i] as u32 + c[i] as u32 * a / 255).min(255) as u8 }
        }
        let Some(layer) = &self.layer else { return };
        let surface = layer.wl_surface();
        surface.set_buffer_scale((k.round() as i32).max(1));
        surface.damage_buffer(0, 0, w as i32, h as i32);
        if buffer.attach_to(surface).is_ok() {
            surface.frame(qh, FrameCallbackData(surface.clone()));
            layer.commit();
            self.waiting = true;
        }
    }
    fn take(&mut self) { if let Some(r) = self.chosen() { self.exit = Some(Some(r)) } }
    fn turn(&mut self, how: How) { (self.how, self.area, self.from, self.dirty) = (how, None, None, true) }
}

fn folder() -> PathBuf {
    let o = Command::new("xdg-user-dir").arg("PICTURES").output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned()).filter(|s| !s.is_empty());
    o.map(PathBuf::from).filter(|p| p.is_dir()).unwrap_or_else(|| std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default())
}
fn run() -> Result<(), String> {
    let e = |e: &dyn std::fmt::Display| e.to_string();
    let windows = std::env::args().skip(1).filter_map(|a| read_rect(&a)).collect();
    let conn = Connection::connect_to_env().map_err(|x| e(&x))?;
    // The first word is the screen; without it, the first one there is.
    let name = std::env::args().nth(1).filter(|a| !a.is_empty() && read_rect(a).is_none());
    let mut grim = Command::new("grim");
    if let Some(n) = &name { grim.args(["-o", n]); }
    let taken = grim.args(["-t", "png", "-l", "0", "-"]).output().map_err(|x| format!("grim: {x}"))?;
    let still = Pixmap::decode_png(&taken.stdout).map_err(|x| format!("Could not take the picture: {x}"))?;
    let (globals, mut queue) = registry_queue_init::<Shot>(&conn).map_err(|x| e(&x))?;
    let qh = queue.handle();
    let compositor = CompositorState::bind(&globals, &qh).map_err(|x| e(&x))?;
    let layers = LayerShell::bind(&globals, &qh).map_err(|x| e(&x))?;
    let shm = Shm::bind(&globals, &qh).map_err(|x| e(&x))?;
    let pool = SlotPool::new(1 << 20, &shm).map_err(|x| e(&x))?;
    let (clear, dark) = (shade(still.data(), 255), shade(still.data(), 140));
    let mut s = Shot { registry: RegistryState::new(&globals), outputs: OutputState::new(&globals, &qh), seats: SeatState::new(&globals, &qh), shm, pool, compositor, layer: None, pointer: None, keyboard: None, painter: Painter::new(), over: vec![0; clear.len()], still, clear, dark, dirty: false, waiting: false, windows, accent: format!("#{:06x}", theme::current().accent), size: (0, 0), how: How::Area, at: (-1., -1.), from: None, area: None, exit: None };
    queue.roundtrip(&mut s).map_err(|x| e(&x))?;
    let output = s.outputs.outputs().find(|o| name.is_some() && s.outputs.info(o).and_then(|i| i.name) == name);
    let layer = layers.create_layer_surface(&qh, s.compositor.create_surface(&qh), Layer::Overlay, Some("fable-shot"), output.as_ref());
    layer.set_anchor(Anchor::all());
    layer.set_exclusive_zone(-1);
    layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
    layer.commit();
    s.layer = Some(layer);
    let answer = loop {
        queue.blocking_dispatch(&mut s).map_err(|x| e(&x))?;
        if let Some(a) = s.exit { break a }
        s.draw(&qh);
    };
    // The screen is free again at once, saving takes a moment.
    s.layer = None;
    let _ = conn.flush();
    let Some(r) = answer else { return Ok(()) };
    let k = s.still.width() as f32 / s.size.0 as f32;
    let place = pixels(r, k, s.still.width(), s.still.height()).ok_or("Nothing was chosen")?;
    let picture = s.still.clone_rect(place).ok_or("Nothing was chosen")?.encode_png().map_err(|x| e(&x))?;
    let now = Command::new("date").arg("+%F %H-%M-%S").output().map_err(|x| e(&x))?;
    let file = folder().join(format!("Screenshot {}.png", String::from_utf8_lossy(&now.stdout).trim()));
    std::fs::write(&file, &picture).map_err(|x| format!("{}: {x}", file.display()))?;
    // Ready to paste, too.
    if let Ok(f) = std::fs::File::open(&file) { let _ = Command::new("wl-copy").args(["--type", "image/png"]).stdin(f).stdout(std::process::Stdio::null()).status(); }
    let _ = Command::new("fable-shell").arg("shot").arg(&file).status();
    println!("{}", file.display());
    Ok(())
}
fn main() { if let Err(e) = run() { eprintln!("fable-shot: {e}"); std::process::exit(1) } }

impl LayerShellHandler for Shot {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) { self.exit = Some(None) }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface, c: LayerSurfaceConfigure, _: u32) { (self.size, self.dirty) = (c.new_size, true) }
}
impl PointerHandler for Shot {
    fn pointer_frame(&mut self, conn: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            self.at = (ev.position.0 as f32, ev.position.1 as f32);
            match ev.kind {
                PointerEventKind::Enter { .. } => { let _ = self.pointer.as_ref().map(|p| p.set_cursor(conn, CursorIcon::Crosshair)); self.dirty = true }
                PointerEventKind::Motion { .. } => { if let Some(f) = self.from { self.area = Some(between(f, self.at, self.size)) } self.dirty |= self.from.is_some() || self.how == How::Window }
                PointerEventKind::Press { button: 0x110, .. } => match self.tile(self.at) {
                    Some(how) => { self.how = how; self.area = None; self.dirty = true }
                    None if self.how == How::Area => { self.from = Some(self.at); self.area = None; self.dirty = true }
                    None => self.take(),
                },
                PointerEventKind::Release { button: 0x110, .. } => if self.from.take().is_some() { self.take(); self.dirty = true },
                _ => {}
            }
        }
    }
}
impl KeyboardHandler for Shot {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &WlSurface, _: u32, _: &[u32], _: &[Keysym]) {}
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &WlSurface, _: u32) {}
    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, ev: KeyEvent) {
        let i = HOWS.iter().position(|h| h.0 == self.how).unwrap_or(0);
        match ev.keysym {
            Keysym::Escape => self.exit = Some(None),
            Keysym::Tab | Keysym::Right => self.turn(HOWS[(i + 1) % 3].0),
            Keysym::ISO_Left_Tab | Keysym::Left => self.turn(HOWS[(i + 2) % 3].0),
            // Without a mouse: the window in front, or the whole screen.
            Keysym::Return | Keysym::KP_Enter | Keysym::space => {
                if self.how == How::Window && self.chosen().is_none() && let Some(w) = self.windows.first() { self.at = (w.0 + 1., w.1 + 1.) }
                if self.how == How::Area { self.how = How::Screen }
                self.take()
            }
            _ => {}
        }
    }
    fn repeat_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: Modifiers, _: RawModifiers, _: u32) {}
}
impl SeatHandler for Shot {
    fn seat_state(&mut self) -> &mut SeatState { &mut self.seats }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, c: Capability) {
        if c == Capability::Keyboard && self.keyboard.is_none() { self.keyboard = self.seats.get_keyboard(qh, &seat, None).ok() }
        if c == Capability::Pointer && self.pointer.is_none() { self.pointer = self.seats.get_pointer_with_theme::<_, ()>(qh, &seat, self.shm.wl_shm(), self.compositor.create_surface(qh), ThemeSpec::default()).ok() }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, _: Capability) {}
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}
impl CompositorHandler for Shot {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: u32) { self.waiting = false }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: &wl_output::WlOutput) {}
}
impl OutputHandler for Shot {
    fn output_state(&mut self) -> &mut OutputState { &mut self.outputs }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}
impl ShmHandler for Shot { fn shm_state(&mut self) -> &mut Shm { &mut self.shm } }
impl ProvidesRegistryState for Shot {
    fn registry(&mut self) -> &mut RegistryState { &mut self.registry }
    registry_handlers![OutputState, SeatState];
}
delegate_registry!(Shot);
delegate_dispatch2!(Shot);

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn shades_in_the_order_of_the_screen() {
        assert_eq!(shade(&[200, 100, 51, 255], 255), [51, 100, 200, 255]);
        assert_eq!(shade(&[255, 0, 51, 255], 140), [28, 0, 140, 255]);
    }
    #[test] fn cuts_what_was_drawn() {
        let r = between((90., 80.), (-5., 20.), (100, 60));
        assert_eq!(r, Rect(0., 20., 90., 40.));
        let p = pixels(r, 2., 200, 120).unwrap();
        assert_eq!((p.x(), p.y(), p.width(), p.height()), (0, 40, 180, 80));
        assert!(pixels(Rect(5., 5., 0., 9.), 1., 100, 60).is_none() && pixels(Rect(300., 5., 9., 9.), 1., 100, 60).is_none());
        assert_eq!((read_rect("1,2,3,4.5"), read_rect("1,2,3"), read_rect("a,2,3,4")), (Some(Rect(1., 2., 3., 4.5)), None, None));
    }
}
