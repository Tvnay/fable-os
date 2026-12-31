//! Pixels: glyphs from cosmic-text, painted on the processor into the window's memory. No graphics memory is used.
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};
use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, Style, SwashCache, SwashContent, Weight};
use std::collections::HashMap;

pub const GOLD: Rgb = Rgb { r: 255, g: 214, b: 74 };
pub const CREAM: Rgb = Rgb { r: 250, g: 245, b: 232 };
pub const INK: Rgb = Rgb { r: 20, g: 17, b: 11 };
/// See-through: the window manager puts frosted glass behind it.
const OPACITY: u32 = 184;
#[rustfmt::skip]
const BASE: [(u8, u8, u8); 16] = [
    (46, 40, 28), (232, 92, 74), (176, 196, 88), (255, 214, 74), (230, 172, 50), (240, 150, 60), (244, 208, 120), (238, 230, 210),
    (122, 108, 80), (255, 122, 100), (204, 222, 120), (255, 232, 130), (250, 198, 84), (255, 180, 100), (255, 228, 160), (255, 255, 255),
];

/// Colour by its place in the terminal's table: 16 base, the 6x6x6 cube, greys, then text, background and cursor.
pub fn standard(i: usize) -> Rgb {
    let level = |v: usize| if v == 0 { 0 } else { (55 + 40 * v) as u8 };
    match i {
        0..=15 => { let (r, g, b) = BASE[i]; Rgb { r, g, b } }
        16..=231 => { let n = i - 16; Rgb { r: level(n / 36), g: level(n / 6 % 6), b: level(n % 6) } }
        232..=255 => { let v = (8 + 10 * (i - 232)) as u8; Rgb { r: v, g: v, b: v } }
        257 => INK,
        258 => GOLD,
        259..=266 => faint(standard(i - 259)),
        268 => faint(CREAM),
        _ => CREAM,
    }
}
pub fn faint(c: Rgb) -> Rgb { let f = |v: u8| (v as u16 * 2 / 3) as u8; Rgb { r: f(c.r), g: f(c.g), b: f(c.b) } }
pub fn colour(c: Color, own: &Colors) -> Rgb {
    let at = |i: usize| own[i].unwrap_or_else(|| standard(i));
    match c { Color::Spec(rgb) => rgb, Color::Indexed(i) => at(i as usize), Color::Named(n) => at(n as usize) }
}
pub fn is_background(c: Color) -> bool { c == Color::Named(NamedColor::Background) }

/// Pixels are 0xAARRGGBB with the colour already multiplied by its opacity.
pub fn solid(c: Rgb) -> u32 { 0xff00_0000 | (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32 }
pub fn glass(c: Rgb) -> u32 { fade(solid(c), OPACITY) }
fn fade(p: u32, a: u32) -> u32 {
    let f = |s: u32| ((p >> s & 255) * a + 127) / 255 << s;
    f(24) | f(16) | f(8) | f(0)
}
fn over(top: u32, under: u32) -> u32 { top + fade(under, 255 - (top >> 24)) }

pub struct Canvas<'a> { pub px: &'a mut [u32], pub w: i32, pub h: i32 }
impl Canvas<'_> {
    fn each(&mut self, (x, y, w, h): (i32, i32, i32, i32), f: impl Fn(u32) -> u32) {
        let (x0, x1) = (x.clamp(0, self.w), (x + w).clamp(0, self.w));
        for y in y.clamp(0, self.h)..(y + h).clamp(0, self.h) {
            for p in &mut self.px[(y * self.w + x0) as usize..(y * self.w + x1) as usize] { *p = f(*p) }
        }
    }
    pub fn fill(&mut self, r: (i32, i32, i32, i32), p: u32) { self.each(r, |_| p) }
    pub fn tint(&mut self, r: (i32, i32, i32, i32), c: Rgb, a: u32) { let t = fade(solid(c), a); self.each(r, |p| over(t, p)) }
    pub fn frame(&mut self, (x, y, w, h): (i32, i32, i32, i32), p: u32) {
        for r in [(x, y, w, 1), (x, y + h - 1, w, 1), (x, y, 1, h), (x + w - 1, y, 1, h)] { self.fill(r, p) }
    }
    fn glyph(&mut self, g: &Glyph, x: i32, y: i32, c: Rgb) {
        for (row, line) in g.data.chunks_exact((g.w * if g.colour { 4 } else { 1 }) as usize).enumerate() {
            let y = y + g.y + row as i32;
            if y < 0 || y >= self.h { continue }
            for i in 0..g.w {
                let x = x + g.x + i;
                if x < 0 || x >= self.w { continue }
                let i = i as usize;
                let top = if g.colour { let [r, g, b, a] = line[i * 4..i * 4 + 4] else { continue }; fade(solid(Rgb { r, g, b }), a as u32) } else { fade(solid(c), line[i] as u32) };
                let p = &mut self.px[(y * self.w + x) as usize];
                *p = over(top, *p);
            }
        }
    }
}

struct Glyph { x: i32, y: i32, w: i32, colour: bool, data: Vec<u8> }
pub struct Fonts {
    system: FontSystem, swash: SwashCache, family: Family<'static>, size: f32,
    cache: HashMap<(char, Option<Box<[char]>>, u8), Vec<Glyph>>,
    /// One cell, and how far down in it the letters stand.
    pub cw: i32, pub ch: i32, base: i32,
}
impl Fonts {
    pub fn new(size: f32) -> Fonts {
        let system = FontSystem::new();
        let has = system.db().faces().any(|f| f.families.iter().any(|n| n.0 == "Adwaita Mono"));
        let mut f = Fonts { system, swash: SwashCache::new(), family: if has { Family::Name("Adwaita Mono") } else { Family::Monospace }, size, cache: HashMap::new(), cw: 8, ch: 16, base: 12 };
        f.resize(size);
        f
    }
    pub fn resize(&mut self, size: f32) {
        self.size = size;
        self.cache.clear();
        let b = self.shape("M", size, 0);
        let Some(g) = b.layout_runs().next().and_then(|r| r.glyphs.first().cloned()) else { return };
        self.cw = g.w.round().max(1.0) as i32;
        if let Some(font) = self.system.get_font(g.font_id, g.font_weight) {
            let m = font.as_swash().metrics(&[]).scale(size);
            (self.ch, self.base) = (((m.ascent + m.descent + m.leading).ceil() as i32).max(1), (m.ascent + m.leading / 2.0).round() as i32);
        }
    }
    fn shape(&mut self, s: &str, size: f32, style: u8) -> Buffer {
        let mut b = Buffer::new(&mut self.system, Metrics::new(size, size * 1.3));
        let attrs = Attrs::new().family(self.family)
            .weight(if style & 1 > 0 { Weight::BOLD } else { Weight::NORMAL }).style(if style & 2 > 0 { Style::Italic } else { Style::Normal });
        b.set_size(None, None);
        b.set_text(s, &attrs, Shaping::Advanced, None);
        b.shape_until_scroll(&mut self.system, false);
        b
    }
    /// One cell, or a word of `cells` cells whose letters join: `c` and the rest in `marks`.
    pub fn cell(&mut self, to: &mut Canvas, x: i32, y: i32, c: char, marks: Option<&[char]>, cells: i32, style: u8, ink: Rgb) {
        if c == ' ' && marks.is_none() || c == '\t' { return }
        if block(to, (x, y, self.cw, self.ch), c, ink) { return }
        let key = (c, marks.map(|m| m.into()), style);
        if !self.cache.contains_key(&key) {
            let s: String = std::iter::once(c).chain(marks.into_iter().flatten().copied()).collect();
            let mut b = self.shape(&s, self.size, style);
            let (wide, room) = (b.layout_runs().map(|r| r.line_w).fold(0.0, f32::max), (cells * self.cw) as f32);
            if wide > room * 1.15 { b = self.shape(&s, self.size * room / wide, style) } // emoji and other scripts
            let mut glyphs = Vec::new();
            for g in b.layout_runs().flat_map(|r| r.glyphs.iter()) {
                let p = g.physical((0.0, self.base as f32), 1.0);
                let Some(i) = self.swash.get_image_uncached(&mut self.system, p.cache_key) else { continue };
                if i.placement.width == 0 || i.content == SwashContent::SubpixelMask { continue }
                glyphs.push(Glyph { x: p.x + i.placement.left, y: p.y - i.placement.top, w: i.placement.width as i32, colour: i.content == SwashContent::Color, data: i.data });
            }
            if self.cache.len() > 4000 { self.cache.clear() }
            self.cache.insert(key.clone(), glyphs);
        }
        for g in &self.cache[&key] { to.glyph(g, x, y, ink) }
    }
    pub fn text(&mut self, to: &mut Canvas, x: i32, y: i32, s: &str, ink: Rgb) {
        for (i, c) in s.chars().enumerate() { self.cell(to, x + i as i32 * self.cw, y, c, None, 2, 0, ink) }
    }
}

/// Block characters are drawn here, not by the font, so that logos and progress bars have no gaps.
fn block(to: &mut Canvas, (x, y, w, h): (i32, i32, i32, i32), c: char, ink: Rgb) -> bool {
    let n = c as u32;
    if !(0x2580..=0x259f).contains(&n) { return false }
    let (mx, my, p) = (w / 2, h / 2, solid(ink));
    match n {
        0x2580 => to.fill((x, y, w, my), p),
        0x2581..=0x2588 => { let k = (h * (n - 0x2580) as i32 + 4) / 8; to.fill((x, y + h - k, w, k), p) }
        0x2589..=0x258f => to.fill((x, y, (w * (0x2590 - n) as i32 + 4) / 8, h), p),
        0x2590 => to.fill((x + mx, y, w - mx, h), p),
        0x2591..=0x2593 => to.tint((x, y, w, h), ink, 64 * (n - 0x2590)),
        0x2594 => to.fill((x, y, w, (h / 8).max(1)), p),
        0x2595 => { let k = (w / 8).max(1); to.fill((x + w - k, y, k, h), p) }
        _ => {
            // Quarters: upper left 1, upper right 2, lower left 4, lower right 8.
            let q = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14][(n - 0x2596) as usize];
            for (bit, r) in [(1, (x, y, mx, my)), (2, (x + mx, y, w - mx, my)), (4, (x, y + my, mx, h - my)), (8, (x + mx, y + my, w - mx, h - my))] {
                if q & bit > 0 { to.fill(r, p) }
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    fn draw(c: char) -> Vec<bool> {
        let mut px = vec![0; 16];
        assert!(block(&mut Canvas { px: &mut px, w: 4, h: 4 }, (0, 0, 4, 4), c, CREAM));
        [0, 2, 8, 10].map(|i| px[i] != 0).to_vec()
    }
    #[test] fn quarters_are_where_they_belong() {
        assert_eq!(draw('▖'), [false, false, true, false]);
        assert_eq!(draw('▙'), [true, false, true, true]);
        assert_eq!(draw('▚'), [true, false, false, true]);
        assert_eq!(draw('▟'), [false, true, true, true]);
        assert_eq!(draw('▀'), [true, true, false, false]);
        assert_eq!(draw('▌'), [true, false, true, false]);
    }
    #[test] fn colour_table() {
        assert_eq!((standard(3), standard(196), standard(231), standard(232)), (GOLD, Rgb { r: 255, g: 0, b: 0 }, Rgb { r: 255, g: 255, b: 255 }, Rgb { r: 8, g: 8, b: 8 }));
    }
    #[test] fn mixing_never_overflows() {
        for a in 0..=255 { for v in [0, 1, 127, 254, 255] {
            let t = fade(solid(Rgb { r: v, g: v, b: v }), a);
            let p = over(t, glass(CREAM));
            assert!([16, 8, 0].iter().all(|s| p >> s & 255 <= p >> 24), "{a} {v}");
        } }
    }
}
