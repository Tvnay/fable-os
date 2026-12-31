//! Text files: read and written without changing anything the person did not change.
use std::{fs, io::{self, Write}, os::unix::fs::{OpenOptionsExt, PermissionsExt}, path::{Path, PathBuf}, time::SystemTime};

/// The editor lays out the whole text at once, so it stays fast up to about this size.
pub const MOST: u64 = 4_000_000;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Form { pub crlf: bool, pub mark: bool }

pub fn read(p: &Path) -> Result<(String, Form, Option<SystemTime>), String> {
    let say = |e: io::Error| match e.kind() { io::ErrorKind::NotFound => "This file is not there any more".into(), io::ErrorKind::PermissionDenied => "You may not read this file".to_owned(), _ => e.to_string() };
    let m = fs::metadata(p).map_err(say)?;
    if !m.is_file() { return Err("This is not a text file".into()) }
    if m.len() > MOST { return Err("This file is too large for Fable Text. Try nano in Trident.".into()) }
    let text = String::from_utf8(fs::read(p).map_err(say)?).map_err(|_| "This is not a text file, or it uses an old kind of letters that would be damaged by saving")?;
    if text.contains('\0') { return Err("This is not a text file".into()) }
    let (mark, text) = match text.strip_prefix('\u{feff}') { Some(t) => (true, t.to_owned()), None => (false, text) };
    // Only when every line ends that way; mixed ones stay exactly as they are.
    let crlf = text.contains("\r\n") && text.matches('\n').count() == text.matches("\r\n").count() && text.matches('\r').count() == text.matches("\r\n").count();
    Ok((if crlf { text.replace("\r\n", "\n") } else { text }, Form { crlf, mark }, m.modified().ok()))
}
pub fn changed(p: &Path) -> Option<SystemTime> { fs::metadata(p).and_then(|m| m.modified()).ok() }

/// Writes a new file and puts it in the old one's place, so a full disk or a crash never leaves half a text.
pub fn write(p: &Path, text: &str, form: &Form) -> Result<Option<SystemTime>, String> {
    let mut data = if form.mark { "\u{feff}".to_owned() } else { String::new() };
    data += &if form.crlf { text.replace('\n', "\r\n") } else { text.into() };
    // A link keeps pointing at the same file.
    let real: PathBuf = fs::canonicalize(p).unwrap_or(p.into());
    let old = fs::metadata(&real).ok();
    if old.as_ref().is_some_and(|m| m.permissions().readonly()) { return Err("This file is write-protected".into()) }
    let new = real.with_file_name(format!(".{}.fable-new", real.file_name().unwrap_or_default().to_string_lossy()));
    let put = || -> io::Result<()> {
        let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(old.as_ref().map_or(0o666, |m| m.permissions().mode() & 0o777)).open(&new)?;
        f.write_all(data.as_bytes())?;
        if let Some(m) = &old { f.set_permissions(m.permissions())? }
        f.sync_all()?;
        fs::rename(&new, &real)
    };
    use std::os::unix::fs::MetadataExt;
    // Files with several names or another owner would lose that, so they are written in place.
    let special = old.as_ref().is_some_and(|m| m.nlink() > 1 || m.uid() != unsafe { libc::getuid() });
    let done = if special { Err(io::ErrorKind::Other.into()) } else { put().inspect_err(|_| { let _ = fs::remove_file(&new); }) };
    if let Err(e) = done {
        if !special && e.kind() != io::ErrorKind::PermissionDenied && e.kind() != io::ErrorKind::AlreadyExists { return Err(format!("Not saved: {e}")) }
        fs::write(&real, &data).map_err(|e| if e.kind() == io::ErrorKind::PermissionDenied { "You may not change this file. Save it somewhere else.".into() } else { format!("Not saved: {e}") })?;
    }
    Ok(changed(&real))
}

/// Where the next one is, upper and lower case alike, starting again at the other end.
pub fn find(text: &str, what: &str, from: usize, back: bool) -> Option<(usize, usize)> {
    let all = matches(text, what);
    if back { all.iter().rev().find(|m| m.1 <= from).or(all.last()).copied() } else { all.iter().find(|m| m.0 >= from).or(all.first()).copied() }
}
pub fn matches(text: &str, what: &str) -> Vec<(usize, usize)> {
    let what: Vec<char> = what.chars().flat_map(char::to_lowercase).collect();
    if what.is_empty() { return vec![] }
    let (mut out, mut from) = (vec![], 0);
    'next: while from < text.len() {
        let mut want = what.iter().peekable();
        for (i, c) in text[from..].char_indices() {
            for l in c.to_lowercase() { if want.next() != Some(&l) { from += text[from..].chars().next().map_or(1, char::len_utf8); continue 'next } }
            if want.peek().is_none() { let end = from + i + c.len_utf8(); out.push((from, end)); from = end; continue 'next }
        }
        break;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn keeps_files_as_they_were() {
        let d = std::env::temp_dir().join(format!("fable-text-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        for raw in ["a\r\nb\r\n", "\u{feff}a\nb", "a\r\nb\n", "", "é\n"] {
            let p = d.join("a.txt");
            fs::write(&p, raw).unwrap();
            fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
            let (t, form, _) = read(&p).unwrap();
            write(&p, &t, &form).unwrap();
            assert_eq!(fs::read_to_string(&p).unwrap(), raw);
            assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o755);
        }
        std::os::unix::fs::symlink("a.txt", d.join("link")).unwrap();
        write(&d.join("link"), "new", &Form::default()).unwrap();
        assert!(fs::symlink_metadata(d.join("link")).unwrap().is_symlink() && fs::read_to_string(d.join("a.txt")).unwrap() == "new");
        fs::write(d.join("b"), [0xff, 0xfe, 0x41]).unwrap();
        assert!(read(&d.join("b")).is_err() && read(&d).is_err());
        assert_eq!(fs::read_dir(&d).unwrap().count(), 3, "nothing is left over");
        fs::remove_dir_all(&d).unwrap();
    }
    #[test] fn finds() {
        assert_eq!(matches("Abc aBC éÉ", "abc"), [(0, 3), (4, 7)]);
        assert_eq!(matches("éÉ", "É"), [(0, 2), (2, 4)]);
        assert_eq!(matches("aaa", "aa"), [(0, 2)]);
        assert_eq!((find("a b a", "a", 1, false), find("a b a", "a", 5, false), find("a b a", "a", 4, true), find("a", "x", 0, false)), (Some((4, 5)), Some((0, 1)), Some((0, 1)), None));
    }
}
