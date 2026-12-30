//! Every panel is an SVG string plus a list of cached pictures drawn on top of it.
use resvg::tiny_skia::{FilterQuality, Pixmap, PixmapMut, PixmapPaint, Transform};
use resvg::usvg;
use std::{collections::HashMap, fmt::Write, path::PathBuf, sync::Arc};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Look {
    Plain,
    /// On a white tile, for apps without Fable art.
    Tile,
    /// Cropped to a rounded square, for album covers.
    Cover,
}

pub struct Art {
    pub path: PathBuf,
    pub look: Look,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub alpha: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rect(pub f32, pub f32, pub f32, pub f32);
impl Rect {
    pub fn has(&self, p: (f32, f32)) -> bool {
        p.0 >= self.0 && p.1 >= self.1 && p.0 < self.0 + self.2 && p.1 < self.1 + self.3
    }
    pub fn meets(&self, o: Rect) -> bool {
        self.0 < o.0 + o.2 && o.0 < self.0 + self.2 && self.1 < o.1 + o.3 && o.1 < self.1 + self.3
    }
}

pub struct Scene<A> {
    pub svg: String,
    pub art: Vec<Art>,
    pub hits: Vec<(Rect, A)>,
    /// Separate pieces of glass; empty when the whole panel is one piece.
    pub panes: Vec<Rect>,
    /// Colour of a soft edge around words and symbols, for clear glass over anything.
    pub halo: Option<(&'static str, f32)>,
}

impl<A> Default for Scene<A> {
    fn default() -> Self {
        Scene { svg: String::new(), art: vec![], hits: vec![], panes: vec![], halo: None }
    }
}

pub fn escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

#[derive(Clone, Copy)]
pub enum At {
    Left,
    Middle,
    Right,
}

impl<A> Scene<A> {
    pub fn rect(&mut self, r: Rect, radius: f32, fill: &str, opacity: f32) {
        let Rect(x, y, w, h) = r;
        let _ = write!(self.svg, r#"<rect x="{x}" y="{y}" width="{}" height="{}" rx="{radius}" fill="{fill}" fill-opacity="{opacity}"/>"#, w.max(0.), h.max(0.));
    }
    /// `y` is the baseline.
    pub fn text(&mut self, at: At, x: f32, y: f32, size: f32, weight: u16, fill: &str, opacity: f32, s: &str) {
        let anchor = match at {
            At::Left => "start",
            At::Middle => "middle",
            At::Right => "end",
        };
        let halo = self.halo.map_or(String::new(), |(c, o)| format!(r#" stroke="{c}" stroke-opacity="{o}" stroke-width="2.4" stroke-linejoin="round" paint-order="stroke""#));
        let _ = write!(
            self.svg,
            r#"<text x="{x}" y="{y}" font-size="{size}" font-weight="{weight}" fill="{fill}" fill-opacity="{opacity}" text-anchor="{anchor}"{halo}>{}</text>"#,
            escape(s)
        );
    }
    /// One of the shapes in `glyph`, in a box of `size`.
    pub fn glyph(&mut self, name: &str, x: f32, y: f32, size: f32, color: &str, opacity: f32) {
        let k = size / 24.;
        if let Some((c, o)) = self.halo {
            let shape = glyph(name).replace("FILL", &format!(r#"fill="{c}""#));
            let _ = write!(self.svg, r#"<g transform="translate({x} {y}) scale({k})" opacity="{o}" fill="none" stroke="{c}" stroke-width="4.6" stroke-linecap="round" stroke-linejoin="round">{shape}</g>"#);
        }
        let _ = write!(
            self.svg,
            r#"<g transform="translate({x} {y}) scale({k})" opacity="{opacity}" fill="none" stroke="{color}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{}</g>"#,
            glyph(name).replace("FILL", &format!(r#"fill="{color}" stroke="none""#))
        );
    }
    pub fn hit(&mut self, r: Rect, a: A) {
        self.hits.push((r, a));
    }
}

fn glyph(name: &str) -> &'static str {
    match name {
        "wifi" => r#"<path d="M2.5 9.2a14 14 0 0 1 19 0M5.8 12.8a9 9 0 0 1 12.4 0M9 16.2a4.4 4.4 0 0 1 6 0"/><circle cx="12" cy="19.4" r="1.5" FILL/>"#,
        "bluetooth" => r#"<path d="m7 7 10 10-5 4.500V2.500L17 7 7 17"/>"#,
        "moon" => r#"<path d="M20 14.500A8.5 8.5 0 0 1 9.5 4 8.5 8.5 0 1 0 20 14.500Z" FILL/>"#,
        "sun" => r#"<circle cx="12" cy="12" r="4.5" FILL/><path d="M12 2v2M12 20v2M2 12h2M20 12h2M5 5l1.4 1.400M17.6 17.6 19 19M19 5l-1.4 1.400M6.4 17.6 5 19"/>"#,
        "camera" => r#"<path d="M3 8.500A1.5 1.5 0 0 1 4.5 7H7l1.8-2.500h6.400L17 7h2.500A1.5 1.5 0 0 1 21 8.500v9a1.5 1.5 0 0 1-1.5 1.500h-15A1.5 1.5 0 0 1 3 17.500Z"/><circle cx="12" cy="13" r="3.5"/>"#,
        "lock" => r#"<rect x="5" y="11" width="14" height="9.5" rx="2.5" FILL/><path d="M8 11V8a4 4 0 0 1 8 0v3"/>"#,
        "power" => r#"<path d="M12 3v9M6.5 6.500a8 8 0 1 0 11 0"/>"#,
        "restart" => r#"<path d="M20 12a8 8 0 1 1-2.5-5.800M18 2.500v4h-4"/>"#,
        "search" => r#"<circle cx="10.5" cy="10.5" r="6.5"/><path d="m15.5 15.5 5 5"/>"#,
        "sliders" => r#"<path d="M3 7h8M17 7h4M3 17h3M12 17h9"/><circle cx="14" cy="7" r="2.6"/><circle cx="9" cy="17" r="2.6"/>"#,
        "speaker" => r#"<path d="M3 9.500h3.500L11 5.500v13L6.5 14.500H3Z" FILL/><path d="M14.5 9a4.2 4.2 0 0 1 0 6M17.5 6.500a8 8 0 0 1 0 11"/>"#,
        "mute" => r#"<path d="M3 9.500h3.500L11 5.500v13L6.5 14.500H3Z" FILL/><path d="m15 9.5 5 5M20 9.500l-5 5"/>"#,
        "play" => r#"<path d="M7 4.500v15L19.5 12Z" FILL/>"#,
        "pause" => r#"<path d="M7 4.500h3.500v15H7ZM13.5 4.500H17v15h-3.500Z" FILL/>"#,
        "next" => r#"<path d="M4 5.500v13l9-6.500ZM12 5.500v13l9-6.500Z" FILL/>"#,
        "previous" => r#"<path d="M20 5.500v13L11 12ZM12 5.500v13L3 12Z" FILL/>"#,
        "bolt" => r#"<path d="M13.5 2 5 13.500h5.500L9.5 22 19 10h-6Z" FILL/>"#,
        "bell" => r#"<path d="M6 16.500V11a6 6 0 0 1 12 0v5.500l1.5 1.500h-15Z" FILL/><path d="M10.5 21h3"/>"#,
        "cloud" => r#"<path d="M7 18.500a4.5 4.5 0 0 1-.5-9 6 6 0 0 1 11.3 1.200A4 4 0 0 1 17.5 18.500Z" FILL/>"#,
        "rain" => r#"<path d="M7 14.500a4 4 0 0 1-.5-8 6 6 0 0 1 11.3 1.2 3.5 3.5 0 0 1-.3 6.800Z" FILL/><path d="m8.5 18-1 3M12.5 18l-1 3M16.5 18l-1 3"/>"#,
        "snow" => r#"<path d="M7 14.500a4 4 0 0 1-.5-8 6 6 0 0 1 11.3 1.2 3.5 3.5 0 0 1-.3 6.800Z" FILL/><path d="M8 19h.01M12 21h.01M16 19h.01"/>"#,
        "storm" => r#"<path d="M7 13.500a4 4 0 0 1-.5-8 6 6 0 0 1 11.3 1.2 3.5 3.5 0 0 1-.3 6.800Z" FILL/><path d="m13 14.5-3 4h4l-3 4"/>"#,
        "fog" => r#"<path d="M4 8h16M6 12h13M4 16h12"/>"#,
        "leaf" => r#"<path d="M20 4C10 4 5 8 5 14a5.5 5.5 0 0 0 5.5 5.500C17 19.5 20 13 20 4ZM4 21C6 16 9 12.5 14 10"/>"#,
        "scales" => r#"<path d="M12 4v16M8 20h8M5 7h14M5 7l-3 7a3.2 3.2 0 0 0 6 0ZM19 7l-3 7a3.2 3.2 0 0 0 6 0Z"/>"#,
        "note" => r#"<path d="M9 17.500V5l10-2v12.5"/><circle cx="6.5" cy="17.5" r="2.5" FILL/><circle cx="16.5" cy="15.5" r="2.5" FILL/>"#,
        "person" => r#"<circle cx="12" cy="8" r="4" FILL/><path d="M4 20.500a8 7 0 0 1 16 0Z" FILL/>"#,
        "trident" => r#"<g transform="scale(.0533) translate(-75 -75)" FILL><path d="M300 82 254 182H277L274 340Q262 332 230 330 208 328 209 310L217 142Q212 132 205 142L172 214 196 217Q196 290 172 358 240 365 268 395H332Q360 365 428 358 404 290 404 217L428 214 395 142Q388 132 383 142L391 310Q392 328 370 330 338 332 326 340L323 182H346Z"/><rect x="260" y="400" width="80" height="23" rx="11"/><rect x="271" y="428" width="58" height="43" rx="6"/><rect x="279" y="476" width="42" height="42" rx="5"/></g>"#,
        _ => "",
    }
}

pub struct Painter {
    opt: usvg::Options<'static>,
    widths: HashMap<(String, u32, u16), f32>,
    art: HashMap<(PathBuf, Look, u32), Option<Pixmap>>,
}

impl Painter {
    pub fn new() -> Self {
        let mut opt = usvg::Options { font_family: "Adwaita Sans".into(), ..Default::default() };
        let fonts = Arc::make_mut(&mut opt.fontdb);
        fonts.load_system_fonts();
        fonts.set_sans_serif_family("Adwaita Sans");
        Painter { opt, widths: HashMap::new(), art: HashMap::new() }
    }

    pub fn width(&mut self, s: &str, size: f32, weight: u16) -> f32 {
        if self.widths.len() > 4000 {
            self.widths.clear();
        }
        let key = (s.to_owned(), (size * 10.) as u32, weight);
        if let Some(w) = self.widths.get(&key) {
            return *w;
        }
        let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><text font-size="{size}" font-weight="{weight}">{}</text></svg>"#, escape(s));
        let w = usvg::Tree::from_str(&svg, &self.opt).map_or(0., |t| t.root().abs_bounding_box().right().max(0.));
        self.widths.insert(key, w);
        w
    }

    /// The text, cut with "…" where it no longer fits.
    pub fn fit(&mut self, s: &str, size: f32, weight: u16, room: f32) -> String {
        let s: String = s.lines().next().unwrap_or("").chars().take(300).collect();
        if self.width(&s, size, weight) <= room {
            return s;
        }
        let chars: Vec<char> = s.chars().collect();
        let (mut lo, mut hi) = (0, chars.len());
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let cut: String = chars[..mid].iter().collect::<String>() + "…";
            if self.width(&cut, size, weight) <= room { lo = mid } else { hi = mid - 1 }
        }
        chars[..lo].iter().collect::<String>().trim_end().to_owned() + "…"
    }

    fn picture(&mut self, path: &std::path::Path, look: Look, px: u32) -> Option<&Pixmap> {
        // shortcut: the whole picture cache is dropped when full, make it least-recently-used if menus ever stutter.
        if self.art.len() > 400 {
            self.art.clear();
        }
        let opt = &self.opt;
        self.art
            .entry((path.to_owned(), look, px))
            .or_insert_with(|| {
                let href = escape(path.to_str()?);
                let (before, r) = match look {
                    Look::Plain => ("", (0., 100.)),
                    Look::Tile => (
                        r##"<defs><linearGradient id="g" x2="0" y2="1"><stop stop-color="#fff"/><stop offset="1" stop-color="#dde3ec"/></linearGradient></defs><rect x="4.7" y="4.7" width="90.6" height="90.6" rx="22.6" fill="url(#g)"/>"##,
                        (15., 70.),
                    ),
                    Look::Cover => (r#"<clipPath id="c"><rect width="100" height="100" rx="20"/></clipPath>"#, (0., 100.)),
                };
                let clip = if look == Look::Cover { r#" clip-path="url(#c)""# } else { "" };
                let fit = if look == Look::Cover { "slice" } else { "meet" };
                let svg = format!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" width="{px}" height="{px}">{before}<g{clip}><image href="{href}" x="{0}" y="{0}" width="{1}" height="{1}" preserveAspectRatio="xMidYMid {fit}"/></g></svg>"#,
                    r.0, r.1
                );
                let tree = usvg::Tree::from_str(&svg, opt).ok()?;
                let mut out = Pixmap::new(px, px)?;
                resvg::render(&tree, Transform::identity(), &mut out.as_mut());
                Some(out)
            })
            .as_ref()
    }

    /// Draws into a zeroed or old buffer of `w`×`h` device pixels, in the byte order Wayland wants.
    pub fn paint<A>(&mut self, scene: &Scene<A>, out: &mut [u8], w: u32, h: u32, scale: f32) {
        let Some(mut pm) = PixmapMut::from_bytes(out, w, h) else { return };
        pm.fill(resvg::tiny_skia::Color::TRANSPARENT);
        let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}">{}</svg>"#, w as f32 / scale, h as f32 / scale, scene.svg);
        match usvg::Tree::from_str(&svg, &self.opt) {
            Ok(tree) => resvg::render(&tree, Transform::from_scale(scale, scale), &mut pm),
            Err(e) => eprintln!("fable-shell: bad drawing: {e}"),
        }
        for a in &scene.art {
            // One cached size per picture; hover growth scales it down from there.
            let px = ((a.size / 8.).ceil() * 8. * scale) as u32;
            let Some(pic) = self.picture(&a.path, a.look, px) else { continue };
            let k = a.size * scale / px as f32;
            let paint = PixmapPaint { opacity: a.alpha, quality: FilterQuality::Bilinear, ..Default::default() };
            pm.draw_pixmap(0, 0, pic.as_ref(), &paint, Transform::from_row(k, 0., 0., k, a.x * scale, a.y * scale), None);
        }
        for p in out.chunks_exact_mut(4) {
            p.swap(0, 2);
        }
    }
}
