//! Notes are plain text files, so anything else can read them. The first line is the title.
use std::{fs, io, path::{Path, PathBuf}, process::Command, time::{SystemTime, UNIX_EPOCH}};

pub const COLOURS: [&str; 6] = ["yellow", "pink", "blue", "green", "purple", "grey"];

pub struct Note { pub path: PathBuf, pub time: u64, pub text: String }

pub fn dir(kind: &str) -> PathBuf {
    std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| crate::theme::home().join(".local/share")).join("fable-os").join(kind)
}
/// Newest first.
pub fn list(dir: &Path) -> Vec<Note> {
    let mut all: Vec<Note> = fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|f| {
        let path = f.path();
        // A file that cannot be read as text stays out of the list, so it is never written over.
        if path.extension()? != "txt" || f.file_name().to_string_lossy().starts_with('.') { return None }
        let time = f.metadata().ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs();
        Some(Note { time, text: fs::read_to_string(&path).ok()?, path })
    }).collect();
    all.sort_by(|a, b| (b.time, &b.path).cmp(&(a.time, &a.path)));
    all
}
/// A name nobody has yet; `end` is the colour of a sticky note.
pub fn fresh(dir: &Path, end: &str) -> PathBuf {
    let mut n = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let taken = |n: u128| fs::read_dir(dir).into_iter().flatten().flatten().any(|f| f.file_name().to_string_lossy().starts_with(&n.to_string()));
    while taken(n) { n += 1 }
    dir.join(format!("{n}{end}.txt"))
}
/// Writes beside the note first, so a full disk or a crash never leaves half of one.
pub fn save(path: &Path, text: &str) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let part = dir.join(format!(".{}.new", path.file_name().unwrap_or_default().to_string_lossy()));
    let r = fs::write(&part, text).and_then(|_| fs::File::open(&part)?.sync_all()).and_then(|_| fs::rename(&part, path));
    if r.is_err() { let _ = fs::remove_file(&part); }
    r
}
pub fn trash(path: &Path) -> Result<(), String> {
    match Command::new("gio").arg("trash").arg(path).output() {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().into()),
        Err(e) => Err(e.to_string()),
    }
}
/// Number of a sticky note, the same in every colour.
pub fn id(path: &Path) -> String { path.file_stem().unwrap_or_default().to_string_lossy().split('-').next().unwrap_or("").into() }
/// Colour of a sticky note, from its file's name.
pub fn colour(path: &Path) -> usize {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    COLOURS.iter().position(|c| name.ends_with(&format!("-{c}"))).unwrap_or(0)
}
pub fn recoloured(path: &Path, to: usize) -> PathBuf {
    path.with_file_name(format!("{}-{}.txt", id(path), COLOURS[to.min(COLOURS.len() - 1)]))
}
pub fn split(text: &str) -> (&str, &str) { text.split_once('\n').unwrap_or((text, "")) }
pub fn finds(text: &str, query: &str) -> bool { let t = text.to_lowercase(); query.to_lowercase().split_whitespace().all(|w| t.contains(w)) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn keeps_notes() {
        let d = std::env::temp_dir().join(format!("fable-notes-test-{}", std::process::id()));
        let (a, b) = (fresh(&d, ""), fresh(&d, "-blue"));
        assert!(list(&d).is_empty());
        save(&a, "Shopping\nmilk\n").unwrap();
        assert_ne!(fresh(&d, ""), a);
        save(&b, "héllo").unwrap();
        fs::write(d.join("odd.txt"), [0xff, 0xfe, 0xff]).unwrap();
        fs::write(d.join(".x.txt.new"), "half").unwrap();
        let all = list(&d);
        assert_eq!(all.len(), 2);
        assert!(all.iter().any(|n| split(&n.text) == ("Shopping", "milk\n")));
        assert_eq!((colour(&b), colour(&a)), (2, 0));
        let c = recoloured(&b, 1);
        assert_eq!((colour(&c), c.parent()), (1, Some(&*d)));
        assert_eq!((recoloured(&c, 2), id(&c)), (b.clone(), id(&b)));
        assert!(finds("Shopping\nMilk", "milk shop") && !finds("Shopping", "milk"));
        // What cannot be saved says so and leaves the old text alone.
        assert!(save(&a.join("x"), "no").is_err());
        assert_eq!(fs::read_to_string(&a).unwrap(), "Shopping\nmilk\n");
        fs::remove_dir_all(&d).unwrap();
    }
}
