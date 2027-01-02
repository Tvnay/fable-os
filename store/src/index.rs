//! One text file holds every app: one line per app, tab separated, so loading is a file read and memory is the file's size.
//! Built by `fable-store --index` in its own process, because parsing the catalogues needs far more memory than searching them.
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const ARCH: &str = "/usr/share/swcatalog";
const AUR_URL: &str = "https://aur.archlinux.org/packages-meta-ext-v1.json.gz";
type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind { Repo, Flat, Aur, Image }
impl Kind {
    pub fn of(letter: &str) -> Kind { match letter { "r" => Kind::Repo, "f" => Kind::Flat, "i" => Kind::Image, _ => Kind::Aur } }
    pub fn letter(self) -> &'static str { match self { Kind::Repo => "r", Kind::Flat => "f", Kind::Aur => "a", Kind::Image => "i" } }
}

#[derive(Clone, Copy, Debug)]
pub struct Source<'a> {
    pub kind: Kind,
    pub id: &'a str,
    pub version: &'a str,
    /// Repository name, or the AUR maintainer ("" when there is none), or the file of an AppImage.
    pub origin: &'a str,
    pub votes: u32,
    pub modified: u64,
    pub first: u64,
    pub outdated: bool,
    pub base: &'a str,
}

#[derive(Clone, Copy)]
pub struct App<'a> { pub key: &'a str, pub title: &'a str, pub summary: &'a str, pub icon: &'a str, pub cats: &'a str, srcs: &'a str }

impl<'a> App<'a> {
    fn parse(line: &'a str) -> App<'a> {
        let mut f = line.split('\t');
        let mut n = || f.next().unwrap_or("");
        App { key: n(), title: n(), summary: n(), icon: n(), cats: n(), srcs: n() }
    }
    pub fn sources(&self) -> impl Iterator<Item = Source<'a>> + use<'a> {
        self.srcs.split('\x1e').map(|s| {
            let mut f = s.split('\x1f');
            let mut n = || f.next().unwrap_or("");
            Source {
                kind: Kind::of(n()),
                id: n(), version: n(), origin: n(), votes: n().parse().unwrap_or(0), modified: n().parse().unwrap_or(0),
                first: n().parse().unwrap_or(0), outdated: n() == "1", base: n(),
            }
        })
    }
    /// Has a catalogue entry, so it is something people open rather than a library.
    pub fn is_app(&self) -> bool { !self.cats.is_empty() }
}

pub struct Index { text: String, lines: Vec<(u32, u32)> }

impl Index {
    pub fn new(text: String) -> Index {
        let mut lines = Vec::new();
        let mut at = text.find('\n').map_or(text.len(), |i| i + 1); // the first line is the signature
        while at < text.len() {
            let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
            lines.push((at as u32, end as u32));
            at = end + 1;
        }
        Index { text, lines }
    }
    /// The catalogue with the AppImages after it. Those are read each time, because they come and go without the store.
    pub fn load(opened: Option<&Path>) -> Res<Index> { Ok(Index::new(fs::read_to_string(cache().join("index"))? + &crate::images::lines(opened))) }
    pub fn empty(opened: Option<&Path>) -> Index { Index::new(format!("\n{}", crate::images::lines(opened))) }
    pub fn len(&self) -> usize { self.lines.len() }
    pub fn app(&self, i: usize) -> App<'_> { let (a, b) = self.lines[i]; App::parse(&self.text[a as usize..b as usize]) }
    pub fn find(&self, kind: Kind, id: &str) -> Option<(usize, Source<'_>)> {
        (0..self.len()).find_map(|i| self.app(i).sources().find(|s| s.kind == kind && s.id == id).map(|s| (i, s)))
    }

    /// Exact name, then prefix, then inside the name, then the description. Apps come before libraries, then popularity.
    pub fn search(&self, query: &str, max: usize) -> Vec<usize> {
        let query = query.trim().to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        let Some(longest) = words.iter().max_by_key(|w| w.len()) else { return vec![] };
        let dashed = query.replace(' ', "-");
        let mut hits = Vec::new();
        for (i, &(a, b)) in self.lines.iter().enumerate() {
            let line = &self.text[a as usize..b as usize];
            let key = &line[..line.find('\t').unwrap_or(line.len())];
            if !key.contains(longest) || !words.iter().all(|w| key.contains(w)) { continue }
            let app = App::parse(line);
            let mut parts = key.splitn(3, '|');
            let (names, title) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            let main = names.split(' ').next().unwrap_or("");
            let rank = if title == query || main == dashed { 0 }
                else if title.starts_with(&query) || main.starts_with(&dashed) { 1 }
                else if title.contains(&query) || names.contains(&dashed) { 2 }
                else { 3 };
            let first = app.sources().next();
            let aur = first.is_some_and(|s| s.kind == Kind::Aur);
            let votes = app.sources().map(|s| s.votes).max().unwrap_or(0);
            hits.push(((rank, !app.is_app(), aur, u32::MAX - votes, title.len()), i));
        }
        hits.sort_unstable();
        hits.truncate(max);
        hits.into_iter().map(|h| h.1).collect()
    }
}

pub fn cache() -> PathBuf { home("XDG_CACHE_HOME", ".cache") }
pub fn data() -> PathBuf { home("XDG_DATA_HOME", ".local/share") }
fn home(var: &str, fallback: &str) -> PathBuf {
    let base = std::env::var_os(var).filter(|v| Path::new(v).is_absolute()).map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").expect("HOME is not set")).join(fallback));
    base.join("fable-store")
}
pub fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

fn flathub() -> Option<PathBuf> {
    let user = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share/flatpak/appstream/flathub/x86_64/active"));
    [Some(PathBuf::from("/var/lib/flatpak/appstream/flathub/x86_64/active")), user].into_iter().flatten().find(|p| p.join("appstream.xml.gz").exists())
}
fn inputs() -> Vec<PathBuf> {
    let list = |d: &str| fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
    let mut v = list("/var/lib/pacman/sync");
    v.extend(list(&format!("{ARCH}/xml")));
    v.extend(flathub().map(|p| p.join("appstream.xml.gz")));
    v.push(cache().join("aur.json.gz"));
    v.sort();
    v
}
fn signature() -> String {
    let stamp = |p: &PathBuf| fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    let all: Vec<String> = inputs().iter().map(|p| format!("{}={}", p.display(), stamp(p))).collect();
    format!("{} {}", env!("CARGO_PKG_VERSION"), all.join(" "))
}
pub fn is_fresh() -> bool {
    let mut line = String::new();
    File::open(cache().join("index")).is_ok_and(|f| BufReader::new(f).read_line(&mut line).is_ok()) && line.trim_end() == signature()
}

pub fn aur_is_old() -> bool {
    !fs::metadata(cache().join("aur.json.gz")).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().unwrap_or_default() < Duration::from_secs(86400))
}
/// The AUR's whole package list, at most once a day, so that what people type never leaves the computer.
pub fn refresh_aur() -> Res<()> {
    let file = cache().join("aur.json.gz");
    fs::create_dir_all(cache())?;
    if !aur_is_old() { return Ok(()) }
    let part = file.with_extension("part");
    let ok = std::process::Command::new("curl").args(["-fsS", "--proto", "=https", "--max-time", "300", "-A", "fable-store", "-o"]).arg(&part).arg(AUR_URL).status()?.success();
    if !ok { return Err("Could not download the AUR list".into()) }
    fs::rename(part, file)?;
    Ok(())
}

#[derive(Default)]
struct Component { id: String, pkg: String, name: String, summary: String, icon: String, cats: Vec<String>, provides: Vec<String>, kind: String, version: String, about: Vec<String>, shots: Vec<Shot> }
/// A screenshot in the size the page needs, or the original. 0 means none yet.
#[derive(Default, Clone)]
struct Shot { first: bool, url: String, width: u32 }

/// How wide a screenshot must at least be to look sharp on an app's page.
const WIDE: u32 = 600;
fn components(file: &Path, mut each: impl FnMut(Component)) -> Res<()> {
    use quick_xml::events::Event;
    let mut xml = quick_xml::Reader::from_reader(BufReader::new(flate2::read::MultiGzDecoder::new(File::open(file)?)));
    let (mut buf, mut path, mut text) = (Vec::new(), Vec::<String>::new(), String::new());
    let (mut c, mut lang, mut cached) = (Component::default(), false, false);
    let (mut wide, mut thumb) = (0, false);
    loop {
        buf.clear();
        let event = xml.read_event_into(&mut buf)?;
        match event {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let tag = e.name().as_ref().to_string();
                if matches!(tag.as_str(), "em" | "code") { continue } // part of the sentence around it
                let attr = |k: &str| e.attributes().flatten().find(|a| a.key.as_ref() == k).map(|a| a.value.to_string());
                if tag == "component" { c = Component { kind: attr("type").unwrap_or_default(), ..Default::default() } }
                if tag == "release" && c.version.is_empty() { c.version = attr("version").unwrap_or_default() }
                lang = attr("xml:lang").is_some();
                cached = attr("type").as_deref() == Some("cached");
                if tag == "screenshot" { c.shots.push(Shot { first: attr("type").as_deref() == Some("default"), ..Default::default() }) }
                (wide, thumb) = (attr("width").and_then(|w| w.parse().ok()).unwrap_or(u32::MAX), attr("type").as_deref() == Some("thumbnail"));
                text.clear();
                if matches!(event, Event::Start(_)) { path.push(tag) }
            }
            Event::Text(t) => text.push_str(&t),
            Event::CData(t) => text.push_str(&t),
            Event::GeneralRef(r) => match &r[..] {
                "amp" => text.push('&'), "lt" => text.push('<'), "gt" => text.push('>'), "quot" => text.push('"'), "apos" => text.push('\''),
                _ => if let Ok(Some(ch)) = r.resolve_char_ref() { text.push(ch) },
            },
            Event::End(e) => {
                if matches!(e.name().as_ref(), "em" | "code") { continue }
                let tag = path.pop().unwrap_or_default();
                let value = text.trim().to_string();
                match (path.last().map_or("", |s| s.as_str()), tag.as_str()) {
                    ("components", "component") => each(std::mem::take(&mut c)),
                    ("component", "id") => c.id = value,
                    ("component", "pkgname") => c.pkg = value,
                    ("component", "name") if !lang => c.name = value,
                    ("component", "summary") if !lang => c.summary = value,
                    ("component", "icon") if cached => c.icon = value,
                    ("categories", "category") => c.cats.push(value),
                    ("provides", "id") => c.provides.push(value),
                    // Releases have a description as well, one level further in.
                    ("description", "p") if !lang && path.len() == 3 => c.about.push(one_line(&value)),
                    ("ul" | "ol", "li") if !lang && path.len() == 4 => c.about.push(format!("•  {}", one_line(&value))),
                    ("screenshot", "image") if !lang && value.starts_with("https://") => if let Some(s) = c.shots.last_mut() {
                        if s.url.is_empty() || thumb && wide >= WIDE && wide < s.width || s.width < WIDE { (s.url, s.width) = (value, wide) }
                    },
                    _ => {}
                }
                text.clear();
            }
            Event::Eof => return Ok(()),
            _ => {}
        }
    }
}

impl Component {
    /// What only the page of the app needs stays out of the index, which is in memory all the time.
    fn details(&self, out: &mut impl Write, kind: &str, id: &str) -> std::io::Result<()> {
        let mut shots = self.shots.clone();
        shots.sort_by_key(|s| !s.first);
        let shots: Vec<String> = shots.iter().filter(|s| !s.url.is_empty()).take(5).map(|s| clean(&s.url)).collect();
        let about: Vec<String> = self.about.iter().map(|p| clean(p)).collect();
        if shots.is_empty() && about.is_empty() { return Ok(()) }
        writeln!(out, "{kind}{id}\t{}\t{}", about.join("\x1e"), shots.join(" "))
    }
}
/// The description of an app and its screenshots. Flathub comes first, because it has them in a handy size.
pub fn details(app: &App) -> (String, Vec<String>) { details_in(&cache().join("details"), app) }
fn details_in(file: &Path, app: &App) -> (String, Vec<String>) {
    let mut keys: Vec<String> = app.sources().filter(|s| matches!(s.kind, Kind::Flat | Kind::Repo)).map(|s| format!("{}{}\t", s.kind.letter(), s.id)).collect();
    keys.sort();
    let mut found = vec![None; keys.len()];
    for line in File::open(file).into_iter().flat_map(|f| BufReader::new(f).lines()).map_while(Result::ok) {
        if let Some(i) = keys.iter().position(|k| line.starts_with(k)) { found[i] = Some(line); }
    }
    let (mut about, mut shots) = (String::new(), vec![]);
    for line in found.into_iter().flatten() {
        let mut f = line.split('\t').skip(1);
        let (a, s) = (f.next().unwrap_or(""), f.next().unwrap_or(""));
        if about.is_empty() { about = a.replace('\x1e', "\n\n").replace("\n\n•", "\n•") }
        if shots.is_empty() { shots = s.split(' ').filter(|u| !u.is_empty()).map(Into::into).collect() }
    }
    (about, shots)
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
struct AurPkg {
    name: String, package_base: String, version: String, description: Option<String>, num_votes: u32, maintainer: Option<String>,
    first_submitted: u64, last_modified: u64, out_of_date: Option<u64>,
}

#[derive(Default)]
struct Entry { names: Vec<String>, title: String, summary: String, icon: String, cats: String, srcs: Vec<String> }

/// Catalogue text is written by strangers; keep it from breaking the file format.
fn clean(s: &str) -> String { s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().to_string() }
fn one_line(s: &str) -> String { s.split_whitespace().collect::<Vec<_>>().join(" ") }
fn norm(id: &str) -> String { id.trim_end_matches(".desktop").to_lowercase() }
fn icon(dirs: &[PathBuf], name: &str) -> String {
    if name.is_empty() || name.contains('/') { return String::new() }
    dirs.iter().flat_map(|d| ["64x64", "128x128", "48x48"].map(|s| d.join(s).join(name))).find(|p| p.exists()).map(|p| p.display().to_string()).unwrap_or_default()
}
fn source(f: [&str; 9]) -> String { f.map(clean).join("\x1f") }
/// Repository packages without a catalogue entry that are the same app as a Flathub one.
const SAME: &[(&str, &str)] = &[("com.brave.browser", "brave-bin")];
/// Apps on the Trending page. The AUR has no catalogue text, so it is kept here: package, name, what it does, categories.
pub const TRENDING: &[(&str, &str, &str, &str)] = &[
    ("wordcraft", "WordCraft", "Write documents, opens Word files", ";Office;"),
    ("gridcraft", "GridCraft", "Spreadsheets, opens Excel files", ";Office;"),
    ("deckcraft", "DeckCraft", "Presentations, opens PowerPoint files", ";Office;"),
    ("pdfcraft", "PdfCraft", "Read, organise, combine and sign PDFs", ";Office;"),
    ("photocraft", "PhotoCraft", "Edit photos and images with layers", ";Graphics;"),
    ("lightcraft", "LightCraft", "Photo library and raw developer", ";Graphics;"),
    ("vectorcraft", "VectorCraft", "Draw vector illustrations", ";Graphics;"),
    ("filmcraft", "FilmCraft", "Edit videos", ";AudioVideo;"),
    ("soundcraft", "SoundCraft", "Record, edit and mix audio", ";AudioVideo;"),
    ("effectcraft", "EffectCraft", "Motion graphics and visual effects", ";AudioVideo;Graphics;"),
    ("anicraft", "AniCraft", "2D vector animation", ";AudioVideo;Graphics;"),
    ("designcraft", "DesignCraft", "Page layout and publishing", ";Graphics;Office;"),
    ("figcraft", "FigCraft", "Design and prototype app screens", ";Graphics;Development;"),
    ("cadcraft", "CADCraft", "Computer-aided design and drafting", ";Graphics;"),
    ("texturecraft", "TextureCraft", "Paint textures on 3D models", ";Graphics;"),
    ("materialcraft", "MaterialCraft", "Build 3D materials from nodes", ";Graphics;"),
    ("stencilcraft", "StencilCraft", "Prepare designs for laser and vinyl cutters", ";Graphics;"),
    ("craft-anything", "Craft Anything", "Study how software works and build your own", ";Development;"),
];
/// The repository package an AUR name belongs to: only `-bin` and `-git` builds of it. Anything else stays a separate result.
pub fn parent(name: &str) -> &str { name.strip_suffix("-bin").or_else(|| name.strip_suffix("-git")).unwrap_or(name) }

pub fn build() -> Res<()> {
    fs::create_dir_all(cache())?;
    let sig = signature();
    let mut list: Vec<Entry> = Vec::new();
    let (mut by_pkg, mut by_id) = (HashMap::<String, usize>::new(), HashMap::<String, usize>::new());

    let db = crate::ops::pacman()?;
    for repo in db.syncdbs() {
        for p in repo.pkgs() {
            if by_pkg.contains_key(p.name()) { continue } // the first repository in pacman.conf wins, as in pacman
            by_pkg.insert(p.name().into(), list.len());
            list.push(Entry {
                names: vec![p.name().into()], title: p.name().into(), summary: p.desc().unwrap_or("").into(),
                srcs: vec![source(["r", p.name(), p.version().as_str(), repo.name(), "0", &p.build_date().to_string(), "0", "0", p.base().unwrap_or(p.name())])],
                ..Default::default()
            });
        }
    }
    let mut details = BufWriter::new(File::create(cache().join("details.part"))?);
    let dirs: Vec<PathBuf> = ["extra", "core", "multilib"].iter().map(|r| format!("{ARCH}/icons/archlinux-arch-{r}").into()).collect();
    for r in ["core", "extra", "multilib"] {
        let file = PathBuf::from(format!("{ARCH}/xml/{r}.xml.gz"));
        if !file.exists() { continue }
        components(&file, |c| {
            if !matches!(c.kind.as_str(), "desktop-application" | "desktop" | "console-application") { return }
            let Some(&i) = by_pkg.get(&c.pkg) else { return };
            for id in c.provides.iter().chain([&c.id]) { by_id.entry(norm(id)).or_insert(i); }
            let e = &mut list[i];
            // Some packages hold several apps. The shortest name speaks for all: "LibreOffice", not "LibreOffice Base".
            if !e.cats.is_empty() {
                e.names.push(c.name.to_lowercase());
                if c.name.len() >= e.title.len() { return }
            }
            // Written again when a better name turns up, so the page takes the last one.
            let _ = c.details(&mut details, "r", &c.pkg);
            (e.title, e.summary, e.icon) = (c.name, c.summary, icon(&dirs, &c.icon));
            e.cats = format!(";{};", c.cats.join(";"));
        })?;
    }
    for (id, pkg) in SAME { if let Some(&i) = by_pkg.get(*pkg) { by_id.entry(id.to_string()).or_insert(i); } }
    if let Some(dir) = flathub() {
        let dirs = [dir.join("icons")];
        components(&dir.join("appstream.xml.gz"), |c| {
            if !matches!(c.kind.as_str(), "desktop-application" | "desktop" | "console-application") { return }
            let _ = c.details(&mut details, "f", c.id.trim_end_matches(".desktop"));
            let src = source(["f", c.id.trim_end_matches(".desktop"), &c.version, "flathub", "0", "0", "0", "0", ""]);
            if let Some(&i) = c.provides.iter().chain([&c.id]).find_map(|id| by_id.get(&norm(id))) {
                if !list[i].srcs.iter().any(|s| s.starts_with('f')) {
                    let e = &mut list[i];
                    e.srcs.push(src);
                    if e.cats.is_empty() { (e.title, e.summary, e.icon, e.cats) = (c.name, c.summary, icon(&dirs, &c.icon), format!(";{};", c.cats.join(";"))) }
                    return;
                }
            }
            let last = c.id.rsplit('.').next().unwrap_or("").to_lowercase();
            list.push(Entry { names: vec![c.name.to_lowercase().replace(' ', "-"), last], icon: icon(&dirs, &c.icon), title: c.name, summary: c.summary, cats: format!(";{};", c.cats.join(";")), srcs: vec![src] });
        })?;
    }
    for &(pkg, title, summary, cats) in TRENDING {
        let i = *by_pkg.entry(pkg.into()).or_insert(list.len());
        if i == list.len() { list.push(Entry { names: vec![pkg.into()], ..Default::default() }) }
        let e = &mut list[i];
        (e.title, e.summary, e.cats) = (title.into(), summary.into(), cats.into());
    }
    let aur = cache().join("aur.json.gz");
    if aur.exists() {
        let all: Vec<AurPkg> = serde_json::from_reader(BufReader::new(flate2::read::GzDecoder::new(BufReader::new(File::open(aur)?))))?;
        for p in all {
            let src = source(["a", &p.name, &p.version, p.maintainer.as_deref().unwrap_or(""), &p.num_votes.to_string(), &p.last_modified.to_string(),
                &p.first_submitted.to_string(), if p.out_of_date.is_some() { "1" } else { "0" }, &p.package_base]);
            match by_pkg.get(&p.name).or_else(|| by_pkg.get(parent(&p.name))) {
                Some(&i) => { list[i].srcs.push(src); list[i].names.push(p.name) }
                None => list.push(Entry { names: vec![p.name.clone()], title: p.name, summary: p.description.unwrap_or_default(), srcs: vec![src], ..Default::default() }),
            }
        }
    }

    // Ready-made builds before ones that compile for a long time on this computer.
    for (pkg, ..) in TRENDING { list[by_pkg[*pkg]].srcs.sort_by_key(|s| s.starts_with('a') && !s.contains("-bin\x1f")) }
    list.retain(|e| !e.srcs.is_empty()); // no AUR list downloaded yet

    let part = cache().join("index.part");
    let mut out = BufWriter::new(File::create(&part)?);
    writeln!(out, "{sig}")?;
    for e in &list {
        let (title, summary) = (clean(&e.title), clean(&e.summary));
        let bar = |s: &str| s.to_lowercase().replace('|', " ");
        writeln!(out, "{}|{}|{}\t{title}\t{summary}\t{}\t{}\t{}", bar(&clean(&e.names.join(" "))), bar(&title), bar(&summary), clean(&e.icon), clean(&e.cats), e.srcs.join("\x1e"))?;
    }
    out.into_inner()?.sync_all()?;
    details.into_inner()?.sync_all()?;
    fs::rename(cache().join("details.part"), cache().join("details"))?;
    fs::rename(part, cache().join("index"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Index {
        let line = |key: &str, title: &str, cats: &str, srcs: &str| format!("{key}\t{title}\t\t\t{cats}\t{srcs}\n");
        Index::new(["sig\n".into(),
            line("libvlc-thing|libvlc-thing|helper for vlc", "libvlc-thing", "", &source(["a", "libvlc-thing", "1", "bob", "900", "0", "0", "0", ""])),
            line("vlc vlc-git|vlc media player|plays video", "VLC media player", ";Player;", &[source(["r", "vlc", "3", "extra", "0", "0", "0", "0", ""]), source(["a", "vlc-git", "4", "amy", "5", "0", "0", "1", "vlc-git"])].join("\x1e")),
            line("haruna|haruna|video player, not vlc", "Haruna", ";Player;", &source(["r", "haruna", "1", "extra", "0", "0", "0", "0", ""])),
        ].concat())
    }
    #[test] fn ranks_names_before_descriptions() { assert_eq!(sample().search("VLC", 9), [1, 0, 2]); }
    #[test] fn needs_every_word() { assert_eq!(sample().search("player haruna", 9), [2]); assert!(sample().search("  ", 9).is_empty()); }
    #[test] fn reads_sources_back() {
        let x = sample(); let s: Vec<_> = x.app(1).sources().collect();
        assert_eq!((s[0].kind, s[1].kind, s[1].id, s[1].votes, s[1].outdated), (Kind::Repo, Kind::Aur, "vlc-git", 5, true));
        assert_eq!(x.find(Kind::Aur, "vlc-git").unwrap().0, 1);
    }
    #[test] fn joins_only_builds_of_the_same_package() {
        assert_eq!((parent("vlc-git"), parent("vlc-bin"), parent("vlc-skins")), ("vlc", "vlc", "vlc-skins"));
    }
    #[test] fn keeps_details_for_the_page() {
        let xml = br#"<components><component type="desktop-application"><id>org.x.Y</id><name>Y</name><description><p>One <em>big</em>
            line</p><p xml:lang="de">Eine Zeile</p><ul><li>First</li></ul></description>
            <screenshots><screenshot><image type="source">https://a/2.png</image></screenshot><screenshot type="default"><image type="source" width="960">https://a/o.png</image>
            <image type="thumbnail" width="752">https://a/752.png</image><image type="thumbnail" width="624">https://a/624.png</image><image type="thumbnail" width="224">https://a/224.png</image></screenshot>
            <screenshot><image>http://a/plain.png</image></screenshot></screenshots>
            <releases><release version="2"><description><p>Fixed it</p></description></release></releases></component></components>"#;
        let dir = std::env::temp_dir().join(format!("fable-store-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (gz, out) = (dir.join("x.gz"), dir.join("details"));
        let mut e = flate2::write::GzEncoder::new(File::create(&gz).unwrap(), Default::default());
        e.write_all(xml).unwrap();
        e.finish().unwrap();
        let mut f = File::create(&out).unwrap();
        components(&gz, |c| { assert_eq!(c.version, "2"); c.details(&mut f, "f", &c.id).unwrap() }).unwrap();
        let line = format!("y|y|\tY\t\t\t;Game;\t{}", source(["f", "org.x.Y", "2", "flathub", "0", "0", "0", "0", ""]));
        let (about, shots) = details_in(&out, &App::parse(&line));
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(about, "One big line\n•  First");
        assert_eq!(shots, ["https://a/624.png", "https://a/2.png"]);
    }
    #[test] fn strips_separators() { assert_eq!(clean("a\tb\x1fc\n"), "a b c"); }
}
