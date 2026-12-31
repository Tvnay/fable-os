//! After the login: writes "fable" in clear glass over the wallpaper, then makes way for the desktop.
#[allow(dead_code)] // the shell uses the rest
#[path = "../draw.rs"]
mod draw;
#[allow(dead_code)]
#[path = "../theme.rs"]
mod theme;

use draw::{Painter, Rect, Scene};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, FrameCallbackData, Region},
    delegate_dispatch2, delegate_registry,
    output::{OutputHandler, OutputState},
    reexports::client::{
        Connection, QueueHandle,
        globals::registry_queue_init,
        protocol::{wl_output, wl_shm, wl_surface::WlSurface},
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    shell::{
        WaylandSurface,
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
    },
    shm::{Shm, ShmHandler, slot::SlotPool},
};
use std::{fmt::Write as _, time::Instant};

/// Seconds: a breath, writing, reading, going.
const WAIT: f32 = 0.25;
const WRITE: f32 = 2.1;
const HOLD: f32 = 0.8;
const GO: f32 = 0.6;

/// The pen goes through these points. Up is negative, 0 is the line one writes on.
/// It lifts where it would go back over its own line, because two layers of glass so close look torn.
const HAND: [&[(f32, f32)]; 3] = [
    &[(0., -4.), (48., -58.), (88., -150.), (90., -216.), (70., -234.), (52., -196.), (46., -100.), (43., 10.), (40., 92.), (52., 122.), (72., 100.), (74., 46.), (66., 4.), (92., -12.), (118., -34.)],
    &[(190., -92.), (160., -105.), (127., -78.), (120., -32.), (140., -1.), (170., -14.), (190., -50.)],
    &[(204., -100.), (194., -36.), (210., -2.), (240., -26.), (280., -108.), (304., -190.), (296., -231.), (274., -214.), (264., -130.), (262., -40.), (282., 0.), (318., -14.), (340., -58.), (326., -98.), (300., -88.), (312., -62.), (346., -66.), (376., -98.), (404., -170.), (412., -218.), (394., -234.), (376., -196.), (370., -100.), (378., -20.), (406., 2.), (440., -22.), (482., -58.), (498., -90.), (478., -106.), (454., -76.), (456., -24.), (486., 2.), (526., -14.), (566., -58.), (576., -72.)],
];
const PEN: f32 = 12.;

/// The line as many small steps: place, how much of the way is done there, and how often the pen was lifted.
fn line() -> Vec<(f32, f32, f32, usize)> {
    let mix = |a: (f32, f32), b: (f32, f32), from: f32, to: f32, t: f32| { let f = (t - from) / (to - from); (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f) };
    let gap = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).hypot(a.1 - b.1).sqrt().max(0.001);
    let (mut s, mut way) = (vec![], 0.);
    for (lift, hand) in HAND.iter().enumerate() {
        let p: Vec<(f32, f32)> = hand.iter().map(|(x, y)| (x - 0.2 * y, *y)).collect();
        let at = |i: isize| p[i.clamp(0, p.len() as isize - 1) as usize];
        let mut last = p[0];
        for i in 0..p.len() as isize - 1 {
            // A Catmull-Rom curve, centripetal: it makes no loops of its own.
            let (a, b, c, d) = (at(i - 1), at(i), at(i + 1), at(i + 2));
            let t1 = gap(a, b);
            let t2 = t1 + gap(b, c);
            let t3 = t2 + gap(c, d);
            for k in 0..=40 {
                let t = t1 + (t2 - t1) * k as f32 / 40.;
                let (x, y, z) = (mix(a, b, 0., t1, t), mix(b, c, t1, t2, t), mix(c, d, t2, t3, t));
                let q = mix(mix(x, y, 0., t2, t), mix(y, z, t1, t3, t), t1, t2, t);
                way += gap(q, last).powi(2);
                last = q;
                s.push((q.0, q.1, way, lift));
            }
        }
    }
    s.iter_mut().for_each(|q| q.2 /= way);
    s
}

/// One pixel of the word: where it is, when the pen gets there, and the finished colour.
struct Dot { at: u32, when: f32, color: [u8; 3] }

/// Clear glass over a picture, bent most at the edge of the stroke. In the order it is written.
fn glass(px: &[u8], w: usize, h: usize) -> Vec<Dot> {
    let k = (w as f32 * 0.5 / 600.).min(h as f32 * 0.6 / 370.);
    let (ox, oy) = (w as f32 / 2. - 300. * k, h as f32 / 2. + 62. * k);
    let r = PEN * k;
    let s: Vec<_> = line().into_iter().map(|(x, y, t, lift)| (ox + x * k, oy + y * k, t, lift)).collect();
    // Of each pixel the nearest step, separately for the first and the last time the pen comes by.
    let mut near: std::collections::HashMap<usize, [(f32, f32, f32, f32, usize); 2]> = Default::default();
    let far = r + 1.;
    for &(cx, cy, t, lift) in &s {
        for y in ((cy - far).max(0.) as usize)..=((cy + far) as usize).min(h - 1) {
            for x in ((cx - far).max(0.) as usize)..=((cx + far) as usize).min(w - 1) {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let d = dx.hypot(dy);
                if d > far { continue }
                let new = (d, dx, dy, t, lift);
                near.entry(y * w + x).and_modify(|n| {
                    // Lifted, or well further along, it is another pass.
                    if lift > n[1].4 || t - n[1].3 > 0.014 { n[1] = new } else if d < n[1].0 { let first = n[0].3 == n[1].3; n[1] = new; if first { n[0] = new } }
                }).or_insert([new; 2]);
            }
        }
    }
    let of = |x: f32, y: f32, c: usize| px[((y.clamp(0., h as f32 - 1.) as usize) * w + x.clamp(0., w as f32 - 1.) as usize) * 4 + c] as f32;
    let mut out = Vec::with_capacity(near.len() * 2);
    for (at, n) in near {
        let (x, y) = ((at % w) as f32, (at / w) as f32);
        let mut under = [0, 1, 2].map(|c| px[at * 4 + c] as f32);
        for (i, (d, dx, dy, when, _)) in n.into_iter().enumerate() {
            if i == 1 && n[0].3 == when { break }
            let inside = r - d;
            let cover = (inside + 0.5).clamp(0., 1.);
            let (ux, uy) = if d > 0.01 { (dx / d, dy / d) } else { (0., 0.) };
            let edge = (d / r).min(1.);
            // Light comes from the top left: bright there and on the far rim, a soft shine along the top.
            let sun = -(ux + uy) * std::f32::consts::FRAC_1_SQRT_2;
            let rim = (1. - (inside - 1.2).abs() / 1.8).max(0.) * (0.3 + 0.6 * sun.abs());
            let shine = (1. - ((edge - 0.55) / 0.22).abs()).max(0.) * sun.max(0.) * 0.55;
            let shade = edge.powi(4) * (-sun).max(0.) * 0.22;
            let bend = edge.powi(3) * r * 1.6;
            for (c, u) in under.iter_mut().enumerate() {
                // Each colour bends a little differently.
                let b = bend * (0.94 + 0.06 * c as f32);
                let v = of(x - ux * b, y - uy * b, c) * (1. - shade);
                let v = v + (255. - v) * (0.13 + rim + shine).min(1.);
                *u = *u * (1. - cover) + v * cover;
            }
            out.push(Dot { at: at as u32, when, color: under.map(|v| v as u8) });
        }
    }
    out.sort_by(|a, b| a.when.total_cmp(&b.when));
    out
}

struct Welcome {
    registry: RegistryState, outputs: OutputState, shm: Shm, pool: SlotPool, qh: QueueHandle<Welcome>,
    layer: LayerSurface, scale: i32, size: (u32, u32), px: Vec<u8>, word: Vec<Dot>, written: usize, start: Option<Instant>, exit: bool,
}
impl Welcome {
    fn prepare(&mut self) {
        let (w, h) = (self.size.0 * self.scale as u32, self.size.1 * self.scale as u32);
        let mut s = Scene::<()>::default();
        s.rect(Rect(0., 0., w as f32, h as f32), 0., "#000000", 1.);
        if let Some(p) = theme::wallpaper() {
            let _ = write!(s.svg, r#"<image href="{}" width="{w}" height="{h}" preserveAspectRatio="xMidYMid slice"/>"#, draw::escape(&p.to_string_lossy()));
        }
        self.px = vec![0; (w * h * 4) as usize];
        Painter::new().paint(&s, &mut self.px, w, h, 1.);
        self.word = glass(&self.px, w as usize, h as usize);
        (self.written, self.start) = (0, None);
    }
    fn draw(&mut self) {
        let (w, h) = ((self.size.0 * self.scale as u32) as usize, (self.size.1 * self.scale as u32) as usize);
        if self.px.len() != w * h * 4 { return }
        let first = self.start.is_none();
        let t = self.start.get_or_insert_with(Instant::now).elapsed().as_secs_f32();
        let going = ((t - WAIT - WRITE - HOLD) / GO).clamp(0., 1.);
        if going >= 1. { self.exit = true; return }
        // The hand starts and ends slowly.
        let pen = ((t - WAIT) / WRITE).clamp(0., 1.);
        let pen = pen * 0.35 + pen * pen * (3. - 2. * pen) * 0.65;
        while let Some(d) = self.word.get(self.written).filter(|d| d.when <= pen && pen > 0.) {
            self.px[d.at as usize * 4..][..3].copy_from_slice(&d.color);
            self.written += 1;
        }
        let Ok((buffer, canvas)) = self.pool.create_buffer(w as i32, h as i32, w as i32 * 4, wl_shm::Format::Argb8888) else { self.exit = true; return };
        if going > 0. {
            let a = ((1. - going * going * (3. - 2. * going)) * 256.) as u32;
            for (c, p) in canvas.iter_mut().zip(&self.px) { *c = (*p as u32 * a >> 8) as u8 }
        } else {
            canvas.copy_from_slice(&self.px);
        }
        let s = self.layer.wl_surface();
        // Only the word changes while it is written.
        if first || going > 0. { s.damage_buffer(0, 0, w as i32, h as i32) } else { s.damage_buffer(w as i32 / 8, h as i32 / 8, w as i32 * 3 / 4, h as i32 * 3 / 4) }
        s.set_buffer_scale(self.scale);
        s.frame(&self.qh, FrameCallbackData(s.clone()));
        if buffer.attach_to(s).is_ok() { self.layer.commit() }
        if first { println!("up") }
    }
}

fn main() {
    let off = std::fs::read_to_string(theme::config().join("fable-os/welcome")).is_ok_and(|t| t.trim() == "off");
    let Some(conn) = Connection::connect_to_env().ok().filter(|_| !off) else { return };
    let Ok((globals, mut queue)) = registry_queue_init::<Welcome>(&conn) else { return };
    let qh = queue.handle();
    let (Ok(compositor), Ok(layers), Ok(shm)) = (CompositorState::bind(&globals, &qh), LayerShell::bind(&globals, &qh), Shm::bind(&globals, &qh)) else { return };
    let layer = layers.create_layer_surface(&qh, compositor.create_surface(&qh), Layer::Overlay, Some("fable-welcome"), None);
    layer.set_anchor(Anchor::all());
    layer.set_exclusive_zone(-1);
    layer.set_keyboard_interactivity(KeyboardInteractivity::None);
    // Clicks go to the desktop.
    if let Ok(none) = Region::new(&compositor) { layer.wl_surface().set_input_region(Some(none.wl_region())) }
    layer.commit();
    let Ok(pool) = SlotPool::new(1 << 20, &shm) else { return };
    let mut w = Welcome { registry: RegistryState::new(&globals), outputs: OutputState::new(&globals, &qh), shm, pool, qh, layer, scale: 1, size: (0, 0), px: vec![], word: vec![], written: 0, start: None, exit: false };
    while !w.exit && queue.blocking_dispatch(&mut w).is_ok() {}
}

impl LayerShellHandler for Welcome {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) { self.exit = true }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface, c: LayerSurfaceConfigure, _: u32) {
        if c.new_size != self.size && c.new_size.0 > 0 && c.new_size.1 > 0 {
            self.size = c.new_size;
            self.prepare();
            self.draw();
        }
    }
}
impl CompositorHandler for Welcome {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, scale: i32) {
        if scale != self.scale && self.size.0 > 0 { self.scale = scale; self.prepare(); self.draw() } else { self.scale = scale }
    }
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: u32) { self.draw() }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: &wl_output::WlOutput) {}
}
impl OutputHandler for Welcome {
    fn output_state(&mut self) -> &mut OutputState { &mut self.outputs }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}
impl ShmHandler for Welcome { fn shm_state(&mut self) -> &mut Shm { &mut self.shm } }
impl ProvidesRegistryState for Welcome {
    fn registry(&mut self) -> &mut RegistryState { &mut self.registry }
    registry_handlers![OutputState];
}
delegate_registry!(Welcome);
delegate_dispatch2!(Welcome);

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn writes_from_left_to_right() {
        let s = line();
        assert!(s.windows(2).all(|p| p[1].2 >= p[0].2) && s[s.len() - 1].2 > 0.999);
        for (w, h) in [(1366, 768), (200, 900)] {
            let word = glass(&vec![90; w * h * 4], w, h);
            assert!(word.len() > 1000 && word.windows(2).all(|p| p[0].when <= p[1].when));
            let x = |d: &Dot| d.at as usize % w;
            assert!(x(&word[0]) < x(&word[word.len() - 1]));
        }
        if let Some(out) = std::env::var_os("FABLE_PICTURE") {
            // For looking at: FABLE_PICTURE=/tmp/word.ppm cargo test
            let (w, h) = (1366usize, 768usize);
            let mut px: Vec<u8> = (0..w * h).flat_map(|i| { let (x, y) = (i % w, i / w); let v = ((x as f32 / 90. + y as f32 / 140.).sin() * 70. + 120.) as u8; [v / 2 + 60, v, 255 - v, 255] }).collect();
            for d in glass(&px.clone(), w, h) { px[d.at as usize * 4..][..3].copy_from_slice(&d.color) }
            let mut f = format!("P6 {w} {h} 255\n").into_bytes();
            f.extend(px.chunks(4).flat_map(|p| [p[2], p[1], p[0]]));
            std::fs::write(out, f).unwrap();
        }
    }
}
