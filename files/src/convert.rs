//! What a file can become, the program that makes it, and the ring around a held file that offers it. Fable Files and the desktop share this.
use crate::ops::{self, Res};
use std::{f32::consts::TAU, ffi::OsString, fmt::Write, fs, path::{Path, PathBuf}, process::{Command, Stdio}, sync::atomic::{AtomicBool, AtomicUsize, Ordering}};

const PICTURES: (&str, &str) = ("png jpg webp avif gif tiff bmp jxl ppm ico", "png jpg webp pdf avif gif tiff");
const SOUNDS: &str = "mp3 flac wav ogg opus m4a aac wma aiff";
/// A program, the endings it reads and the ones it writes. The first one installed does the work.
const TOOLS: [(&str, &str, &str); 12] = [
    ("wordcraft-cli", "docx doc odt rtf html md txt", "pdf docx odt txt html rtf md"),
    ("soffice", "docx doc odt rtf txt", "pdf docx odt txt html rtf"),
    ("soffice", "xlsx xls ods csv", "pdf xlsx ods csv"),
    ("soffice", "pptx ppt odp", "pdf pptx odp"),
    ("pdftotext", "pdf", "txt"),
    ("pdftocairo", "pdf", "png jpg"),
    ("rsvg-convert", "svg", "png pdf"),
    ("ffmpeg", PICTURES.0, PICTURES.1),
    ("ffmpeg", "gif", "mp4 webm"),
    ("ffmpeg", "mp4 m4v mkv webm mov avi wmv flv mpg mpeg ts 3gp ogv", "mp4 mkv webm mov gif mp3"),
    ("ffmpeg", SOUNDS, "mp3 flac wav ogg opus m4a"),
    ("bsdtar", "zip 7z rar tar tar.gz tar.xz tar.bz2 tar.zst", "zip 7z tar.gz"),
];

fn has(list: &str, ending: &str) -> bool { list.split(' ').any(|x| x == ending) }
/// The name without its ending, and the ending by its usual spelling.
fn split(f: &Path) -> Option<(String, String)> {
    let name = f.file_name()?.to_string_lossy().into_owned();
    let low = name.to_ascii_lowercase();
    let at = low.rfind(".tar.").or(low.rfind('.')).filter(|i| *i > 0)?;
    let end = &low[at + 1..];
    let end = [("jpeg", "jpg"), ("tif", "tiff"), ("htm", "html"), ("tgz", "tar.gz"), ("txz", "tar.xz"), ("tbz2", "tar.bz2"), ("oga", "ogg")].iter().find(|x| x.0 == end).map_or(end, |x| x.1);
    Some((name[..at].into(), end.into()))
}
pub fn is(f: &Path, ending: &str) -> bool { split(f).is_some_and(|s| s.1 == ending) }
fn installed(program: &str) -> bool { std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).any(|d| d.join(program).is_file()) }

/// What all of these files can become.
pub fn formats(files: &[PathBuf]) -> Vec<&'static str> { formats_with(files, installed) }
fn formats_with(files: &[PathBuf], installed: impl Fn(&str) -> bool) -> Vec<&'static str> {
    let tools: Vec<_> = TOOLS.iter().filter(|t| installed(t.0)).collect();
    let mut all: Vec<&str> = vec![];
    for (i, f) in files.iter().enumerate() {
        let now = split(f).map(|s| s.1).unwrap_or_default();
        let can: Vec<&str> = tools.iter().filter(|t| has(t.1, &now)).flat_map(|t| t.2.split(' ')).collect();
        if i == 0 { for w in can { if !all.contains(&w) { all.push(w) } } } else { all.retain(|w| can.contains(w)) }
        if all.is_empty() { return all }
    }
    all.retain(|w| files.iter().any(|f| !is(f, w)));
    all
}

/// The name of the new file, which nothing has yet.
pub fn beside(from: &Path, to: &str) -> Option<PathBuf> { Some(ops::free(&from.with_file_name(format!("{}.{to}", split(from)?.0)))) }
/// Makes the new file beside the old one, which stays as it is. A PDF with several pages becomes a folder of pictures.
/// `tick` hears how much is written.
pub fn convert(from: &Path, to: &str, stop: &AtomicBool, mut tick: impl FnMut(u64)) -> Res<PathBuf> {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let name = from.file_name().unwrap_or_default().to_string_lossy();
    let ((stem, now), dir) = split(from).zip(from.parent()).ok_or_else(|| format!("{name} has no ending that tells what it is"))?;
    let tool = TOOLS.iter().find(|t| has(t.1, &now) && has(t.2, to) && installed(t.0)).ok_or_else(|| format!("Nothing here makes {} from {name}", to.to_uppercase()))?.0;
    let work = dir.join(format!(".fable-part-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&work).map_err(|e| format!("Nothing can be made in this folder: {e}"))?;
    let size = || fs::read_dir(&work).into_iter().flatten().flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum();
    let done = make(tool, from, &stem, to, &work, stop, || tick(size())).and_then(|_| {
        let made: Vec<PathBuf> = fs::read_dir(&work).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).collect();
        let (out, end) = match &made[..] { [] => return Err("nothing came out".into()), [one] => (one, beside(from, to).unwrap_or_default()), _ => (&work, ops::free(&dir.join(&stem))) };
        ops::rename_free(out, &end).map(|_| end).map_err(|e| e.to_string())
    });
    let _ = fs::remove_dir_all(&work);
    // Helpers put their own name in brackets before what they say.
    done.map_err(|e| if e == "Cancelled" { e } else { format!("{name} could not become {}: {}", to.to_uppercase(), e.rsplit_once("] ").map_or(e.as_str(), |x| x.1)) })
}

fn make(tool: &str, from: &Path, stem: &str, to: &str, work: &Path, stop: &AtomicBool, mut tick: impl FnMut()) -> Res {
    let out = work.join(format!("1.{to}"));
    // Music goes on playing while a video is made.
    let mut cmd = Command::new("nice");
    cmd.args(["-n", "10", tool]);
    match tool {
        "wordcraft-cli" => { cmd.arg("convert").arg(from).arg(&out); }
        "soffice" => {
            // With settings of its own it works while LibreOffice is open.
            let own = std::env::var_os("XDG_CACHE_HOME").map_or(ops::home().join(".cache"), PathBuf::from).join("fable-os/office");
            cmd.arg(format!("-env:UserInstallation=file://{}", ops::encode(&own))).args(["--headless", "--convert-to", if to == "txt" { "txt:Text (encoded):UTF8" } else { to }, "--outdir"]).arg(work).arg(from);
        }
        "pdftotext" => { cmd.arg(from).arg(&out); }
        "pdftocairo" => { cmd.args([if to == "jpg" { "-jpeg" } else { "-png" }, "-r", "150"]).arg(from).arg(work.join(stem)); }
        "rsvg-convert" => { cmd.args(["-f", to, "-o"]).arg(&out).arg(from); }
        "bsdtar" => { let mut all = OsString::from("@"); all.push(from); cmd.args(["-a", "-cf"]).arg(&out).arg(all); }
        _ => return film(cmd, from, to, &out, stop, tick),
    }
    ops::feed(&mut cmd, Stdio::null(), stop, &mut tick)
}

/// Pictures, video and sound.
fn film(mut cmd: Command, from: &Path, to: &str, out: &Path, stop: &AtomicBool, tick: impl FnMut()) -> Res {
    const WHITE: &str = "format=rgba,split[a][b];[a]drawbox=c=white:t=fill:replace=1[w];[w][b]overlay=format=auto";
    let now = split(from).map(|s| s.1).unwrap_or_default();
    let (picture, sound) = (has(PICTURES.0, &now) && has(PICTURES.1, to), has(SOUNDS, &now));
    cmd.args(["-hide_banner", "-nostdin", "-v", "error", "-i"]);
    if picture {
        // Through a descriptor: a name like "my%20dog.png" would be taken for a numbered series, and the ending may lie.
        let file = fs::File::open(from).map_err(|e| e.to_string())?;
        let jpg = out.with_extension("jpg");
        cmd.args(["fd:", "-frames:v", "1"]).args(match to {
            "jpg" | "pdf" => &["-vf", WHITE, "-q:v", "2", "-pix_fmt", "yuvj420p", "-update", "1"][..],
            "webp" => &["-c:v", "libwebp", "-quality", "90"],
            "avif" => &["-vf", WHITE, "-c:v", "libaom-av1", "-still-picture", "1", "-crf", "23", "-cpu-used", "6"],
            "gif" => &["-vf", "split[a][b];[a]palettegen[p];[b][p]paletteuse"],
            "tiff" => &["-compression_algo", "deflate", "-update", "1"],
            _ => &["-update", "1"],
        }).arg(if to == "pdf" { &jpg } else { out });
        ops::feed(&mut cmd, file.into(), stop, tick)?;
        if to == "pdf" {
            let page = fs::read(&jpg).ok().and_then(|j| page(&j)).ok_or("the picture cannot be read")?;
            fs::write(out, page).and_then(|_| fs::remove_file(&jpg)).map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    cmd.arg(from);
    if sound {
        if ["mp3", "flac", "m4a"].contains(&to) { cmd.args(["-map", "0:a:0", "-map", "0:v?", "-c:v", "copy", "-disposition:v", "attached_pic"]); } else { cmd.arg("-vn"); }
    }
    match to {
        "mp3" if !sound => { cmd.args(["-vn", "-q:a", "2"]); }
        "mp3" => { cmd.args(["-c:a", "libmp3lame", "-q:a", "2"]); }
        "m4a" => { cmd.args(["-c:a", "aac", "-b:a", "224k"]); }
        "ogg" => { cmd.args(["-c:a", "libvorbis", "-q:a", "6"]); }
        "opus" => { cmd.args(["-c:a", "libopus", "-b:a", "160k"]); }
        "flac" | "wav" => {}
        // A palette for every picture, so that a long film does not wait in memory.
        "gif" => { cmd.args(["-vf", "fps=12,scale='min(480,iw)':-2:flags=lanczos,split[a][b];[a]palettegen=stats_mode=single[p];[b][p]paletteuse=new=1"]); }
        "webm" => { cmd.args(["-map", "0:v:0", "-map", "0:a?", "-c:v", "libvpx-vp9", "-crf", "33", "-b:v", "0", "-deadline", "realtime", "-cpu-used", "6", "-row-mt", "1", "-c:a", "libopus"]); }
        _ => {
            // What every player knows is copied: that takes a moment and loses nothing.
            let has = Command::new("ffprobe").args(["-v", "error", "-show_entries", "stream=codec_name", "-of", "csv=p=0"]).arg(from).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
            let known = |l: &[&str]| to == "mkv" || has.lines().any(|x| l.contains(&x.trim_end_matches(',')));
            cmd.args(["-map", "0:v:0", "-map", "0:a?"]);
            if known(&["h264", "hevc"]) { cmd.args(["-c:v", "copy"]); } else { cmd.args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "21", "-pix_fmt", "yuv420p", "-vf", "scale=trunc(iw/2)*2:trunc(ih/2)*2"]); }
            if known(&["aac", "mp3"]) { cmd.args(["-c:a", "copy"]); } else { cmd.args(["-c:a", "aac", "-b:a", "192k"]); }
            if to != "mkv" { cmd.args(["-movflags", "+faststart"]); }
        }
    }
    ops::feed(cmd.arg(out), Stdio::null(), stop, tick)
}

/// A PDF of one page, just as big as the JPEG on it.
fn page(jpg: &[u8]) -> Option<Vec<u8>> {
    let two = |i: usize| Some(u16::from_be_bytes([*jpg.get(i)?, *jpg.get(i + 1)?]) as usize);
    let mut i = 2;
    while !matches!(jpg.get(i + 1)?, 0xc0..=0xc2) { i += 2 + two(i + 2)? }
    let (h, w) = (two(i + 5)?, two(i + 7)?);
    let k = 842. / w.max(h) as f32;
    let (pw, ph) = (w as f32 * k, h as f32 * k);
    let draw = format!("q {pw:.2} 0 0 {ph:.2} 0 0 cm /I Do Q");
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut at = vec![];
    for (n, (head, body)) in [
        ("<</Type/Catalog/Pages 2 0 R>>".into(), &[][..]),
        ("<</Type/Pages/Kids[3 0 R]/Count 1>>".into(), &[]),
        (format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 {pw:.2} {ph:.2}]/Contents 4 0 R/Resources<</XObject<</I 5 0 R>>>>>>"), &[]),
        (format!("<</Length {}>>", draw.len()), draw.as_bytes()),
        (format!("<</Type/XObject/Subtype/Image/Width {w}/Height {h}/ColorSpace/DeviceRGB/BitsPerComponent 8/Filter/DCTDecode/Length {}>>", jpg.len()), jpg),
    ].into_iter().enumerate() {
        at.push(out.len());
        out.extend(format!("{} 0 obj{head}", n + 1).bytes());
        if !body.is_empty() { out.extend([b"stream\n", body, b"\nendstream"].concat()) }
        out.extend(b"endobj\n");
    }
    let table = out.len();
    let rows: String = at.iter().map(|a| format!("{a:010} 00000 n \n")).collect();
    out.extend(format!("xref\n0 6\n0000000000 65535 f \n{rows}trailer<</Size 6/Root 1 0 R>>\nstartxref\n{table}\n%%EOF\n").bytes());
    Some(out)
}

/// From the middle of the ring to its hole and to its edge.
pub const HOLE: f32 = 44.;
pub const EDGE: f32 = 124.;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Over { Middle, Part(usize), Outside }
/// What of a ring with `n` parts is under a point, counted from its middle.
pub fn over(p: (f32, f32), n: usize) -> Over {
    match p.0.hypot(p.1) {
        r if r < HOLE => Over::Middle,
        r if r > EDGE + 12. => Over::Outside,
        _ => Over::Part((p.0.atan2(-p.1).rem_euclid(TAU) / TAU * n as f32 + 0.5) as usize % n),
    }
}
/// The outline of one part, the first at the top and the others clockwise, and the middle of its name. The ring's box begins at 0.
pub fn part(i: usize, n: usize) -> (String, (f32, f32)) {
    let at = |turn: f32, r: f32| (EDGE + turn.sin() * r, EDGE - turn.cos() * r);
    let (one, mid) = (TAU / n as f32, TAU * i as f32 / n as f32);
    let steps = (one / 0.09).ceil() as usize;
    let mut path = String::new();
    for (r, back) in [(EDGE, false), (HOLE, true)] {
        // The gap between two parts is as wide inside as outside.
        let half = one / 2. - if n > 1 { 1.5 / r } else { 0. };
        for s in 0..=steps {
            let t = s as f32 / steps as f32 * 2. - 1.;
            let (x, y) = at(mid + if back { -t } else { t } * half, r);
            let _ = write!(path, "{}{x:.2} {y:.2}", if path.is_empty() { "M" } else { "L" });
        }
    }
    (path + "Z", at(mid, (HOLE + EDGE) / 2.))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn paths(v: &[&str]) -> Vec<PathBuf> { v.iter().map(PathBuf::from).collect() }

    #[test] fn offers_what_can_be_made() {
        let all = |v: &[&str]| formats_with(&paths(v), |_| true).join(" ");
        assert_eq!(all(&["/a/Letter.DOCX"]), "pdf odt txt html rtf md");
        assert_eq!(all(&["/a/x.jpeg"]), "png webp pdf avif gif tiff");
        assert_eq!(all(&["/a/x.jpg", "/a/y.png"]), "png jpg webp pdf avif gif tiff", "each can become the other's kind");
        assert_eq!(all(&["/a/x.jpg", "/a/y.mp3"]), "");
        assert_eq!(all(&["/a/x.tar.gz"]), "zip 7z");
        assert_eq!([all(&["/a/.bashrc"]), all(&["/a/README"]), all(&[])], ["", "", ""]);
        assert_eq!(formats_with(&paths(&["/a/x.docx"]), |t| t != "wordcraft-cli" && t != "soffice").len(), 0, "nothing installed that could");
    }
    #[test] fn the_ring_is_hit_where_it_is_drawn() {
        for n in 1..=8 {
            for i in 0..n { let (_, (x, y)) = part(i, n); assert_eq!(over((x - EDGE, y - EDGE), n), Over::Part(i)); }
        }
        assert_eq!([over((3., 4.), 5), over((0., -200.), 5)], [Over::Middle, Over::Outside]);
    }
    /// Uses the real helpers; those that are not installed are left out.
    #[test] fn converts() {
        let d = std::env::temp_dir().join(format!("fable-convert-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let go = AtomicBool::new(false);
        let left = |d: &Path| { let mut v: Vec<String> = fs::read_dir(d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect(); v.sort(); v };
        if installed("ffmpeg") {
            let made = Command::new("ffmpeg").args(["-v", "error", "-f", "lavfi", "-i", "testsrc=s=60x40:d=1", "-frames:v", "1", "-update", "1"]).arg(d.join("my%20dog.png")).status().unwrap();
            assert!(made.success());
            for to in formats(&[d.join("my%20dog.png")]) {
                let out = convert(&d.join("my%20dog.png"), to, &go, |_| ()).unwrap();
                assert_eq!((out.file_name().unwrap().to_str().unwrap(), fs::metadata(&out).unwrap().len() > 100), (format!("my%20dog.{to}").as_str(), true));
            }
            let again = convert(&d.join("my%20dog.png"), "jpg", &go, |_| ()).unwrap();
            assert_eq!(again, d.join("my%20dog copy.jpg"), "nothing is overwritten");
            fs::write(d.join("broken.png"), "no picture").unwrap();
            let before = left(&d);
            let e = convert(&d.join("broken.png"), "jpg", &go, |_| ()).unwrap_err();
            assert!(e.starts_with("broken.png could not become JPG: "), "{e}");
            assert_eq!(left(&d), before, "a failure leaves nothing behind");
            if installed("pdftotext") { assert!(convert(&d.join("my%20dog.pdf"), "png", &go, |_| ()).unwrap().ends_with("my%20dog copy.png"), "the PDF can be read") }
            if installed("pdftocairo") && installed("pdfunite") {
                assert!(Command::new("pdfunite").args([d.join("my%20dog.pdf"), d.join("my%20dog.pdf"), d.join("two.pdf")]).status().unwrap().success());
                let out = convert(&d.join("two.pdf"), "jpg", &go, |_| ()).unwrap();
                assert_eq!((&out, left(&out)), (&d.join("two"), vec!["two-1.jpg".into(), "two-2.jpg".into()]), "several pages get a folder");
            }
        }
        fs::remove_dir_all(&d).unwrap();
    }
}
