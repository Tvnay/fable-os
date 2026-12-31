#[path = "../kit.rs"]
#[macro_use]
mod kit;
window!("view");
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageReader, codecs::{gif::GifDecoder, webp::WebPDecoder}, imageops::FilterType};
use slint::{ComponentHandle, Model, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::{cell::RefCell, collections::VecDeque, fs, io::BufReader, path::{Path, PathBuf}, process::{Command, Stdio}, rc::Rc, sync::{Arc, Condvar, Mutex, atomic::{AtomicUsize, Ordering}}, time::Duration};

const KINDS: [&str; 15] = ["png", "jpg", "jpeg", "jfif", "gif", "webp", "bmp", "tif", "tiff", "ico", "svg", "avif", "heic", "heif", "jxl"];
/// The image crate does not know these. FFmpeg does, and the player needs it anyway.
const BY_FFMPEG: [&str; 4] = ["avif", "heic", "heif", "jxl"];
fn kind(p: &Path) -> String { p.extension().unwrap_or_default().to_string_lossy().to_lowercase() }
type Pixels = SharedPixelBuffer<Rgba8Pixel>;

/// Larger pictures are made smaller: no screen shows more, and they would take hundreds of megabytes.
const MOST: u32 = 5000;
fn load(p: &Path, most: u32) -> Result<Pixels, String> {
    if BY_FFMPEG.contains(&kind(p).as_str()) {
        if !p.exists() { return Err("This file is not there any more".into()) }
        let mut from = std::ffi::OsString::from("file:");
        from.push(p);
        let o = Command::new("ffmpeg").args(["-v", "error", "-nostdin", "-i"]).arg(from).args(["-frames:v", "1", "-vf", &format!("scale=w='min({most},iw)':h='min({most},ih)':force_original_aspect_ratio=decrease"), "-pix_fmt", "rgb24", "-c:v", "ppm", "-f", "image2pipe", "-"]).stderr(Stdio::null()).output().map_err(|e| format!("ffmpeg: {e}"))?;
        return read_ppm(&o.stdout).ok_or_else(|| "This picture is damaged, or of a kind Fable View does not know".into());
    }
    let wrong = |_| "This picture is damaged, or of a kind Fable View does not know".to_owned();
    let mut d = ImageReader::open(p).and_then(|r| r.with_guessed_format()).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { "This file is not there any more".into() } else { e.to_string() })?.into_decoder().map_err(wrong)?;
    // Phones store how they were held instead of turning the picture.
    let held = d.orientation().ok();
    let mut i = DynamicImage::from_decoder(d).map_err(wrong)?;
    if i.width() > most || i.height() > most { i = if most < MOST { i.thumbnail(most, most) } else { i.resize(most, most, FilterType::Triangle) } }
    if let Some(h) = held { i.apply_orientation(h) }
    let i = i.into_rgba8();
    Ok(Pixels::clone_from_slice(i.as_raw(), i.width(), i.height()))
}
/// Shows an animation one picture at a time, so a long one takes no more memory than a short one. Ends when `now` moves on.
fn play(p: &Path, now: &AtomicUsize, mine: usize, show: impl Fn(Pixels)) {
    loop {
        let Ok(f) = fs::File::open(p).map(BufReader::new) else { return };
        let all = match kind(p).as_str() {
            "gif" => GifDecoder::new(f).map(|d| d.into_frames()),
            "webp" => WebPDecoder::new(f).and_then(|d| if d.has_animation() { Ok(d.into_frames()) } else { Err(image::ImageError::IoError(std::io::ErrorKind::Other.into())) }),
            _ => return,
        };
        let Ok(all) = all else { return };
        let mut n = 0;
        for f in all.map_while(Result::ok) {
            let wait = Duration::from(f.delay());
            let b = f.into_buffer();
            if now.load(Ordering::Relaxed) != mine || b.width().max(b.height()) > MOST { return }
            show(Pixels::clone_from_slice(b.as_raw(), b.width(), b.height()));
            n += 1;
            // Browsers slow down the ones that ask for no pause at all, and so they are made for that.
            std::thread::sleep(if wait < Duration::from_millis(20) { Duration::from_millis(100) } else { wait });
        }
        if n < 2 { return }
    }
}
fn turned(b: &Pixels) -> Pixels {
    let (w, h, old) = (b.width() as usize, b.height() as usize, b.as_slice());
    let mut n = Pixels::new(h as u32, w as u32);
    for (i, p) in n.make_mut_slice().iter_mut().enumerate() { let (x, y) = (i % h, i / h); *p = old[(h - 1 - x) * w + y] }
    n
}
/// "img2" comes before "img10".
fn natural(p: &Path) -> Vec<(u64, String)> {
    let name = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let mut out: Vec<(u64, String)> = vec![(0, String::new())];
    let mut digits = false;
    for c in name.chars() {
        if let Some(d) = c.to_digit(10) { if !digits { out.push((0, String::new())) } let l = out.last_mut().unwrap(); l.0 = l.0.saturating_mul(10).saturating_add(d.into()); digits = true } else { out.last_mut().unwrap().1.push(c); digits = false }
    }
    out
}
fn neighbours(p: &Path) -> Vec<PathBuf> {
    let mut l: Vec<PathBuf> = p.parent().and_then(|d| fs::read_dir(d).ok()).into_iter().flatten().flatten().map(|e| e.path()).filter(|f| KINDS.contains(&kind(f).as_str()) && (f == p || !f.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')))).collect();
    if !l.iter().any(|x| x == p) { l.push(p.into()) }
    l.sort_by_cached_key(|p| natural(p));
    l
}

/// Every picture in a folder and the folders in it, the newest first.
fn library(dir: &Path) -> Vec<PathBuf> {
    let (mut all, mut todo) = (vec![], vec![(dir.to_path_buf(), 0)]);
    while let Some((d, deep)) = todo.pop() {
        for e in fs::read_dir(d).into_iter().flatten().flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')) {
            let (Ok(t), p) = (e.file_type(), e.path()) else { continue };
            // Links to folders are left out: they may lead round in a circle.
            if t.is_dir() { if deep < 6 { todo.push((p, deep + 1)) } }
            else if KINDS.contains(&kind(&p).as_str()) { all.push((e.metadata().and_then(|m| m.modified()).ok(), p)) }
        }
    }
    all.sort_by(|a, b| b.cmp(a));
    all.into_iter().map(|x| x.1).collect()
}
fn pictures() -> PathBuf {
    let o = Command::new("xdg-user-dir").arg("PICTURES").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned()).unwrap_or_default();
    if o.is_empty() { PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Pictures") } else { o.into() }
}

/// Height divided by width of every page.
fn read_info(t: &str) -> Vec<f32> {
    t.lines().filter_map(|l| { let (a, b) = l.strip_prefix("Page ")?.split_once("size:")?; a.trim().parse::<u32>().ok()?; let n: Vec<f32> = b.split_whitespace().filter_map(|n| n.parse().ok()).collect(); Some((*n.first()?, *n.get(1)?)) }).map(|(w, h)| if w > 0. { h / w } else { 1.414 }).collect()
}
fn pages(p: &Path) -> Result<Vec<f32>, String> {
    let o = Command::new("pdfinfo").env("LC_ALL", "C.UTF-8").args(["-f", "1", "-l", "99999"]).arg(p).stdin(Stdio::null()).output().map_err(|e| format!("pdfinfo: {e}"))?;
    let e = String::from_utf8_lossy(&o.stderr);
    if e.contains("Incorrect password") { return Err("This document needs a password. Fable View cannot ask for one yet; Brave can open it.".into()) }
    // Turned pages are turned back by pdfinfo's own "rot" line, which has no size in it.
    let t = String::from_utf8_lossy(&o.stdout);
    let turned: Vec<bool> = t.lines().filter_map(|l| l.strip_prefix("Page ")?.split_once("rot:")).map(|(_, r)| matches!(r.trim(), "90" | "270")).collect();
    let l = read_info(&t);
    if l.is_empty() { return Err("This document is damaged".into()) }
    Ok(l.into_iter().enumerate().map(|(i, r)| if turned.get(i) == Some(&true) { 1. / r } else { r }).collect())
}
fn read_ppm(b: &[u8]) -> Option<Pixels> {
    let mut at = 0;
    let mut word = || { while b.get(at)?.is_ascii_whitespace() { at += 1 } let from = at; while !b.get(at)?.is_ascii_whitespace() { at += 1 } Some(&b[from..at]) };
    if word()? != b"P6" { return None }
    let mut n = || std::str::from_utf8(word()?).ok()?.parse::<u32>().ok();
    let (w, h, _) = (n()?, n()?, n()?);
    let rgb = b.get(at + 1..at + 1 + w as usize * h as usize * 3)?;
    let mut p = Pixels::new(w, h);
    for (o, c) in p.make_mut_slice().iter_mut().zip(rgb.chunks_exact(3)) { *o = Rgba8Pixel { r: c[0], g: c[1], b: c[2], a: 255 } }
    Some(p)
}
fn page(p: &Path, i: usize, width: u32) -> Option<Pixels> {
    let n = (i + 1).to_string();
    read_ppm(&Command::new("pdftoppm").args(["-f", &n, "-l", &n, "-scale-to-x", &width.to_string(), "-scale-to-y", "-1"]).arg(p).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?.stdout)
}

#[derive(Default)]
struct State { path: PathBuf, list: Vec<PathBuf>, buffer: Option<Pixels>, full: bool, from_grid: bool }
/// Pages still to draw, the ones asked for last come first.
#[derive(Default)]
struct Queue { path: PathBuf, wants: Vec<(usize, u32)>, }
/// This many pages before and after stay in memory.
const NEAR: usize = 4;

/// Pixels along the longer side of a small picture in the grid, and how many of them stay in memory.
const SMALL: u32 = 256;
const KEPT: usize = 400;

struct View { small: Rc<VecModel<Thumb>>, kept: RefCell<VecDeque<PathBuf>>, tiles: Arc<(Mutex<Vec<PathBuf>>, Condvar)>, turn: Arc<AtomicUsize>, ui: App, s: RefCell<State>, sheets: Rc<VecModel<Sheet>>, widths: RefCell<Vec<u32>>, queue: Arc<(Mutex<Queue>, Condvar)> }
thread_local! { static ME: RefCell<Option<Rc<View>>> = const { RefCell::new(None) }; }
fn later(f: impl FnOnce(&Rc<View>) + Send + 'static) { let _ = slint::invoke_from_event_loop(move || { let v = ME.with_borrow(|v| v.clone()); if let Some(v) = v { f(&v) } }); }

impl View {
    fn list(&self, l: Vec<PathBuf>, folder: Option<&Path>) {
        self.tiles.0.lock().unwrap().clear();
        self.kept.borrow_mut().clear();
        self.ui.set_folder(folder.and_then(|f| f.file_name()).unwrap_or_default().to_string_lossy().as_ref().into());
        self.small.set_vec(l.iter().map(|p| Thumb { name: p.file_name().unwrap_or_default().to_string_lossy().as_ref().into(), ..Default::default() }).collect::<Vec<_>>());
        self.s.borrow_mut().list = l;
    }
    /// A folder: all its pictures at once.
    fn browse(&self, dir: PathBuf) {
        self.turn.fetch_add(1, Ordering::Relaxed);
        std::thread::spawn(move || { let l = library(&dir); later(move |v| {
            v.ui.set_said(if l.is_empty() { "No pictures here yet".into() } else { Default::default() });
            v.list(l, Some(&dir));
            v.ui.set_pdf(false);
            v.ui.set_chosen(0);
            v.ui.set_grid(true);
        }) });
    }
    /// A small picture came into view.
    fn tile(&self, i: usize) {
        if self.small.row_data(i).is_none_or(|t| t.ready) { return }
        let Some(p) = self.s.borrow().list.get(i).cloned() else { return };
        let mut q = self.tiles.0.lock().unwrap();
        q.retain(|x| *x != p);
        q.push(p);
        if q.len() > KEPT { q.remove(0); }
        self.tiles.1.notify_one();
    }
    fn tiled(&self, p: PathBuf, image: slint::Image) {
        let put = |p: &Path, image: Option<slint::Image>| { let i = self.s.borrow().list.iter().position(|x| x == p); if let Some(i) = i && let Some(mut t) = self.small.row_data(i) { t.ready = image.is_some(); t.image = image.unwrap_or_default(); self.small.set_row_data(i, t) } };
        put(&p, Some(image));
        let mut k = self.kept.borrow_mut();
        k.retain(|x| *x != p);
        k.push_back(p);
        if k.len() > KEPT && let Some(old) = k.pop_front() { put(&old, None) }
    }
    fn show(&self, i: usize) { let p = self.s.borrow().list.get(i).cloned(); if let Some(p) = p { self.ui.set_grid(false); self.open(p) } }
    fn open(&self, p: PathBuf) {
        let mine = self.turn.fetch_add(1, Ordering::Relaxed) + 1;
        let u = &self.ui;
        u.set_grid(false);
        u.set_name(p.file_name().unwrap_or_default().to_string_lossy().as_ref().into());
        u.set_zoom(1.);
        u.set_said("".into());
        self.s.borrow_mut().path = p.clone();
        let pdf = kind(&p) == "pdf";
        u.set_pdf(pdf);
        if pdf {
            u.set_loaded(false);
            self.sheets.set_vec(vec![]);
            std::thread::spawn(move || { let r = pages(&p); later(move |v| if v.s.borrow().path == p { match r {
                Ok(l) => { v.ui.set_place(format!("{} page{}", l.len(), if l.len() == 1 { "" } else { "s" }).into()); *v.widths.borrow_mut() = vec![0; l.len()]; v.queue.0.lock().unwrap().path = p; v.sheets.set_vec(l.into_iter().map(|ratio| Sheet { ratio, ready: false, image: Default::default() }).collect::<Vec<_>>()) }
                Err(e) => v.ui.set_said(e.into()),
            } }) });
            return;
        }
        let known = self.s.borrow().list.contains(&p);
        if !known { self.list(neighbours(&p), p.parent()); self.s.borrow_mut().from_grid = false }
        let s = self.s.borrow();
        let at = s.list.iter().position(|x| *x == p).unwrap_or(0);
        u.set_chosen(at as i32);
        u.set_place(format!("{} of {}", at + 1, s.list.len()).into());
        drop(s);
        if kind(&p) == "svg" {
            return match slint::Image::load_from_path(&p) { Ok(i) => { self.s.borrow_mut().buffer = None; u.set_picture(i); u.set_loaded(true) } Err(_) => { u.set_loaded(false); u.set_said("This picture is damaged".into()) } };
        }
        let now = self.turn.clone();
        std::thread::spawn(move || { let r = load(&p, MOST); let (file, good) = (p.clone(), r.is_ok()); later(move |v| if v.s.borrow().path == p { match r {
            Ok(b) => { v.ui.set_picture(slint::Image::from_rgba8(b.clone())); v.ui.set_loaded(true); v.s.borrow_mut().buffer = Some(b) }
            Err(e) => { v.ui.set_loaded(false); v.ui.set_said(e.into()) }
        } });
            if good { play(&file, &now, mine, |b| later(move |v| if v.turn.load(Ordering::Relaxed) == mine { v.ui.set_picture(slint::Image::from_rgba8(b.clone())); v.s.borrow_mut().buffer = Some(b) })) }
        });
    }
    fn go(&self, by: isize) {
        let next = { let s = self.s.borrow(); let n = s.list.len() as isize; if n == 0 { return } let i = s.list.iter().position(|x| *x == s.path).unwrap_or(0) as isize; s.list[(i + by).rem_euclid(n) as usize].clone() };
        if next != self.s.borrow().path { self.open(next) }
    }
    /// A page came into view: draw it, and forget the ones far away.
    fn want(&self, i: usize, width: u32) {
        let mut w = self.widths.borrow_mut();
        if w.get(i).is_none_or(|w| *w == width) { return }
        w[i] = width;
        for k in 0..w.len() { if k.abs_diff(i) > NEAR && w[k] != 0 { w[k] = 0; if let Some(mut s) = self.sheets.row_data(k) && s.ready { s.ready = false; s.image = Default::default(); self.sheets.set_row_data(k, s) } } }
        let mut q = self.queue.0.lock().unwrap();
        q.wants.retain(|x| x.0 != i && x.0.abs_diff(i) <= NEAR);
        q.wants.push((i, width));
        self.queue.1.notify_one();
    }
    fn act(&self, what: &str) {
        let path = self.s.borrow().path.clone();
        match what {
            "open" => { std::thread::spawn(move || {
                let mut a = vec!["open", "--title", "Open a picture or document", "--suit", "image/* application/pdf"];
                let dir = path.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
                if !dir.is_empty() { a.push(&dir) }
                if let Some(p) = kit::choose(&a).into_iter().next() { later(move |v| v.open(p)) }
            }); }
            "grid" if self.ui.get_grid() => self.show(self.ui.get_chosen().max(0) as usize),
            "grid" => { self.turn.fetch_add(1, Ordering::Relaxed); self.s.borrow_mut().from_grid = true; self.ui.set_grid(true) }
            "next" => self.go(1),
            "previous" => self.go(-1),
            "turn" => { self.turn.fetch_add(1, Ordering::Relaxed); let b = self.s.borrow().buffer.as_ref().map(turned); if let Some(b) = b { self.ui.set_picture(slint::Image::from_rgba8(b.clone())); self.s.borrow_mut().buffer = Some(b); self.ui.set_zoom(1.) } }
            "wallpaper" => { let ok = Command::new("fable-shell").arg("wallpaper").arg(&path).status().is_ok_and(|s| s.success()); self.ui.set_place(if ok { "This is your wallpaper now" } else { "Only the Fable desktop can use it" }.into()) }
            "copy" => if let Ok(f) = fs::File::open(&path) { let t = match kind(&path).as_str() { "jpg" | "jpeg" | "jfif" => "image/jpeg".into(), "svg" => "image/svg+xml".into(), "pdf" => return, k => format!("image/{k}") }; let _ = Command::new("wl-copy").args(["--type", &t]).stdin(f).status(); },
            "full" => { let mut s = self.s.borrow_mut(); s.full = !s.full; self.ui.window().set_fullscreen(s.full) }
            "escape" if self.s.borrow().full => { self.s.borrow_mut().full = false; self.ui.window().set_fullscreen(false) }
            "escape" if self.s.borrow().from_grid && !self.ui.get_grid() => self.act("grid"),
            _ => { let _ = slint::quit_event_loop(); }
        }
    }
    fn trash(&self) {
        let path = self.s.borrow().path.clone();
        let o = Command::new("gio").args(["trash", "--"]).arg(&path).output();
        if !o.is_ok_and(|o| o.status.success()) { return self.ui.set_place("It could not be moved to the trash".into()) }
        let next = { let mut s = self.s.borrow_mut(); let i = s.list.iter().position(|x| *x == path).unwrap_or(0); if i < self.small.row_count() { self.small.remove(i); } s.list.retain(|x| *x != path); s.list.get(i).or(s.list.last()).cloned() };
        match next { Some(n) => self.open(n), None => { self.ui.set_loaded(false); self.ui.set_place("".into()); self.ui.set_said("No more pictures here".into()) } }
    }
}

fn main() -> Result<(), slint::PlatformError> {
    let ui = App::new()?;
    slint::set_xdg_app_id("fable-view")?;
    colours(&ui);
    let v = Rc::new(View { small: Default::default(), kept: Default::default(), tiles: Default::default(), turn: Default::default(), ui, s: Default::default(), sheets: Default::default(), widths: Default::default(), queue: Default::default() });
    ME.set(Some(v.clone()));
    let ui = &v.ui;
    ui.set_sheets(v.sheets.clone().into());
    ui.set_small(v.small.clone().into());
    for _ in 0..2 {
        let tiles = v.tiles.clone();
        std::thread::spawn(move || loop {
            let p = { let mut q = tiles.0.lock().unwrap(); loop { match q.pop() { Some(p) => break p, None => q = tiles.1.wait(q).unwrap() } } };
            if kind(&p) == "svg" { later(move |v| if let Ok(i) = slint::Image::load_from_path(&p) { v.tiled(p, i) }) }
            else if let Ok(b) = load(&p, SMALL) { later(move |v| v.tiled(p, slint::Image::from_rgba8(b))) }
        });
    }
    let queue = v.queue.clone();
    std::thread::spawn(move || loop {
        let (path, i, width) = { let mut q = queue.0.lock().unwrap(); loop { match q.wants.pop() { Some((i, w)) => break (q.path.clone(), i, w), None => q = queue.1.wait(q).unwrap() } } };
        let Some(b) = page(&path, i, width) else { continue };
        later(move |v| if v.s.borrow().path == path && v.widths.borrow().get(i) == Some(&width) && let Some(mut s) = v.sheets.row_data(i) { s.image = slint::Image::from_rgba8(b); s.ready = true; v.sheets.set_row_data(i, s) });
    });
    macro_rules! on { ($set:ident, |$v:ident $(, $a:ident)*| $body:expr) => {{ let w = Rc::downgrade(&v); ui.$set(move |$($a),*| if let Some($v) = w.upgrade() { $body }) }} }
    on!(on_do, |v, what| v.act(&what));
    on!(on_trash, |v| v.trash());
    on!(on_tile, |v, i| v.tile(i as usize));
    on!(on_show, |v, i| { v.s.borrow_mut().from_grid = true; v.show(i as usize) });
    // In steps, so that a window being made larger does not draw every page again and again.
    on!(on_want, |v, i, w| { let px = w * v.ui.window().scale_factor(); v.want(i as usize, ((px / 100.).ceil() * 100.).clamp(100., 4000.) as u32) });
    let p = std::env::args_os().nth(1).map(PathBuf::from).unwrap_or_else(pictures);
    let p = std::path::absolute(&p).unwrap_or(p);
    if p.is_dir() || std::env::args_os().len() < 2 { v.browse(p) } else { v.open(p) }
    ui.run()?;
    ME.set(None);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn sorts_like_people() {
        let mut l: Vec<PathBuf> = ["img10.png", "Img2.png", "a.png", "img1.png"].map(PathBuf::from).into();
        l.sort_by_cached_key(|p| natural(p));
        assert_eq!(l, ["a.png", "img1.png", "Img2.png", "img10.png"].map(PathBuf::from));
    }
    #[test] fn turns_right() {
        let of = |w, h, v: &[u8]| Pixels::clone_from_slice(&v.iter().flat_map(|r| [*r, 0, 0, 255]).collect::<Vec<u8>>(), w, h);
        let t = turned(&of(2, 3, &[1, 2, 3, 4, 5, 6]));
        assert_eq!((t.width(), t.height(), t.as_slice().iter().map(|p| p.r).collect::<Vec<_>>()), (3, 2, vec![5, 3, 1, 6, 4, 2]));
    }
    #[test] fn reads_pages() {
        assert_eq!(read_info("Title: x\nPage    1 size: 200 x 100 pts\nPage    1 rot:  0\nPage    2 size: 100 x 200 pts (A4)\n"), [0.5, 2.]);
        let p = read_ppm(b"P6\n1 2\n255\n\x01\x02\x03\x04\x05\x06").unwrap();
        assert_eq!((p.width(), p.height(), p.as_slice()[1].b), (1, 2, 6));
        assert!(read_ppm(b"P6 9 9 255 x").is_none() && read_ppm(b"").is_none());
    }
    #[test] fn finds_and_plays() {
        let d = std::env::temp_dir().join(format!("fable-view-lib-{}", std::process::id()));
        fs::create_dir_all(d.join("in/.hidden")).unwrap();
        for (n, age) in [("old.png", 90), ("in/new.JPG", 10), ("in/.hidden/no.png", 5), ("words.txt", 1)] { fs::File::create(d.join(n)).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(age)).unwrap() }
        std::os::unix::fs::symlink(&d, d.join("round")).unwrap();
        assert_eq!(library(&d), [d.join("in/new.JPG"), d.join("old.png")]);
        let g = d.join("two.gif");
        image::codecs::gif::GifEncoder::new(fs::File::create(&g).unwrap()).encode_frames([10, 200].map(|c| image::Frame::from_parts(image::RgbaImage::from_pixel(2, 2, image::Rgba([c, c, c, 255])), 0, 0, image::Delay::from_numer_denom_ms(20, 1)))).unwrap();
        let (now, seen) = (AtomicUsize::new(1), RefCell::new(vec![]));
        play(&g, &now, 1, |b| { seen.borrow_mut().push(b.as_slice()[0].r > 99); if seen.borrow().len() == 3 { now.store(2, Ordering::Relaxed) } });
        assert_eq!(*seen.borrow(), [false, true, false]);
        fs::remove_dir_all(&d).unwrap();
    }
    #[test] fn loads_pictures() {
        let f = std::env::temp_dir().join(format!("fable-view-{}.png", std::process::id()));
        image::RgbImage::from_pixel(3, 2, image::Rgb([9, 8, 7])).save(&f).unwrap();
        let b = load(&f, MOST).unwrap();
        assert_eq!((b.width(), b.height(), b.as_slice()[0].g), (3, 2, 8));
        fs::write(&f, "no picture").unwrap();
        assert!(load(&f, MOST).is_err());
        fs::remove_file(&f).unwrap();
    }
}
