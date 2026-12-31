//! AppImages: whole apps in one file, from outside the store. Such a file is only run, even to read its name, after the user said so.
//! Adding one copies it to ~/Applications and writes a launcher that names it under `KEYS`. The second key is CachyOS's own, so its AppImages show up too.
use crate::index;
use crate::ops::{self, Res};
use std::fs;
use std::os::unix::{fs::PermissionsExt, process::CommandExt};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};

const KEYS: [&str; 2] = ["X-Fable-AppImage", "X-CachyOS-PI-AppImage"];
/// What a launcher may take over from the one inside the AppImage.
const KEEP: [&str; 10] = ["Name", "GenericName", "Comment", "Keywords", "Categories", "MimeType", "StartupWMClass", "StartupNotify", "Terminal", "X-AppImage-Version"];

/// ~/.local/share
fn share() -> PathBuf { index::data().parent().unwrap().into() }
fn home() -> PathBuf { std::env::home_dir().unwrap_or("/".into()) }

/// The lines of a launcher's main part, without the extra actions below it.
fn main_part(text: &str) -> impl Iterator<Item = &str> { text.lines().skip_while(|l| l.trim() != "[Desktop Entry]").skip(1).take_while(|l| !l.starts_with('[')) }
fn field<'a>(text: &'a str, key: &str) -> &'a str { main_part(text).find_map(|l| l.strip_prefix(key)?.trim_start().strip_prefix('=')).unwrap_or("").trim() }
/// The AppImage a launcher starts, if it is one that this store or CachyOS's made.
fn file_of(launcher: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(launcher).ok()?;
    KEYS.iter().map(|k| field(&text, k)).find(|f| !f.is_empty()).map(PathBuf::from)
}
fn launchers(share: &Path) -> Vec<PathBuf> {
    let mut all: Vec<_> = fs::read_dir(share.join("applications")).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "desktop") && file_of(p).is_some()).collect();
    all.sort();
    all
}
/// The launcher that already starts this file.
pub fn launcher_of(file: &Path) -> Option<PathBuf> { launchers(&share()).into_iter().find(|l| file_of(l).as_deref() == Some(file)) }
/// Launcher -> version, like the packages in `ops::installed`.
pub fn installed() -> Vec<(String, String)> {
    launchers(&share()).into_iter().map(|l| { let v = field(&fs::read_to_string(&l).unwrap_or_default(), "X-AppImage-Version").to_string(); (l.display().to_string(), v) }).collect()
}

pub fn is_image(file: &Path) -> bool {
    use std::io::Read;
    let mut head = [0; 11];
    fs::File::open(file).and_then(|mut f| f.read_exact(&mut head)).is_ok() && head.starts_with(b"\x7fELF") && head[8..].starts_with(b"AI")
}

/// Lines for the catalogue: every AppImage among the apps, and the one that is just being looked at.
pub fn lines(opened: Option<&Path>) -> String {
    let mut all = String::new();
    for l in launchers(&share()) {
        let text = fs::read_to_string(&l).unwrap_or_default();
        all += &line(field(&text, "Name"), field(&text, "Comment"), &icon(field(&text, "Icon")), &l, field(&text, "X-AppImage-Version"), &file_of(&l).unwrap_or_default());
    }
    if let Some(f) = opened.filter(|f| is_image(f)) { all += &line(&f.file_stem().unwrap_or_default().to_string_lossy(), "An AppImage you opened", "", f, "", f) }
    all
}
fn line(title: &str, about: &str, icon: &str, id: &Path, version: &str, file: &Path) -> String {
    let clean = |s: &str| s.replace(|c: char| c.is_control(), " ");
    let (title, about, id, file) = (clean(title), clean(about), clean(&id.to_string_lossy()), clean(&file.to_string_lossy()));
    let key = format!("{0}|{0}|{about}", title.replace('|', " ")).to_lowercase();
    // The category keeps them out of the lists of apps to discover.
    format!("{key}\t{title}\t{about}\t{}\t;AppImage;\ti\x1f{id}\x1f{}\x1f{file}\x1f0\x1f0\x1f0\x1f0\x1f\n", clean(icon), clean(version))
}
/// Launchers name their icon with a path, or with a name that is looked up here.
fn icon(name: &str) -> String {
    if name.is_empty() || name.contains('/') { return name.into() }
    let sizes = fs::read_dir(share().join("icons/hicolor")).into_iter().flatten().flatten();
    sizes.flat_map(|d| ["png", "svg"].map(|e| d.path().join("apps").join(format!("{name}.{e}")))).find(|p| p.is_file()).map(|p| p.display().to_string()).unwrap_or_default()
}

/// Starts an app that was added, or an AppImage as it is.
pub fn start(id: &str) -> Res<Child> {
    let path = Path::new(id);
    let mut cmd = if file_of(path).is_some() { let mut c = Command::new("gio"); c.arg("launch").arg(path); c } else { allow(path)?; Command::new(path) };
    Ok(cmd.current_dir(home()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn()?)
}
/// Downloads may not be run until their owner allows it.
fn allow(file: &Path) -> Res<()> {
    if !is_image(file) { return Err("This is not an AppImage".into()) }
    let mode = file.metadata()?.permissions().mode();
    if mode & 0o100 == 0 { fs::set_permissions(file, fs::Permissions::from_mode(mode | 0o100))? }
    Ok(())
}

/// Adds an AppImage to the apps, or replaces an older version of it. Returns its launcher.
pub fn add(file: &Path) -> Res<PathBuf> {
    allow(file)?;
    let work = index::cache().join(format!("appimage-{}", std::process::id()));
    fs::create_dir_all(&work)?;
    let system: Vec<PathBuf> = std::env::var("XDG_DATA_DIRS").unwrap_or("/usr/local/share:/usr/share".into()).split(':').map(PathBuf::from).collect();
    let done = put(file, &share(), &home().join("Applications"), &system, &work);
    let _ = fs::remove_dir_all(&work);
    if done.is_ok() { let _ = Command::new("update-desktop-database").arg(share().join("applications")).stderr(Stdio::null()).status(); }
    done
}
fn unpack(file: &Path, work: &Path, what: &str) {
    // A file that does not know the option would start its app instead.
    let _ = Command::new("timeout").arg("60").arg(file).args(["--appimage-extract", what]).current_dir(work).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}
/// One file from an AppImage. Links are followed inside it, never out of it.
fn pull(file: &Path, work: &Path, name: &str) -> Option<Vec<u8>> {
    let root = work.join("squashfs-root");
    let mut name = PathBuf::from(name);
    for _ in 0..5 {
        unpack(file, work, &name.to_string_lossy());
        let at = root.join(&name);
        let Ok(to) = fs::read_link(&at) else { return at.canonicalize().ok().filter(|p| root.canonicalize().is_ok_and(|r| p.starts_with(r))).and_then(|p| fs::read(p).ok()) };
        let mut next = name.parent()?.to_path_buf();
        for part in to.components() { match part { Component::Normal(p) => next.push(p), Component::ParentDir => if !next.pop() { return None }, Component::CurDir => {} _ => return None } }
        name = next;
    }
    None
}
fn put(file: &Path, share: &Path, apps: &Path, system: &[PathBuf], work: &Path) -> Res<PathBuf> {
    unpack(file, work, "*.desktop");
    let inside = fs::read_dir(work.join("squashfs-root")).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).find(|n| n.ends_with(".desktop"));
    let text = inside.as_deref().and_then(|n| pull(file, work, n)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let stem = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let id = inside.as_deref().and_then(|n| n.strip_suffix(".desktop")).unwrap_or(&stem);
    let mut id: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || "._+-".contains(c) { c } else { '-' }).collect();
    // A launcher here hides one of the same name, so an AppImage could pass for another app.
    let foreign = |id: &str| { let name = format!("applications/{id}.desktop"); let mine = share.join(&name); if mine.exists() { file_of(&mine).is_none() } else { system.iter().any(|d| d.join(&name).exists()) } };
    if foreign(&id) { id += "-appimage" }
    if !ops::safe(&id) || foreign(&id) { return Err("Its name belongs to another app".into()) }

    let (launcher, to) = (share.join(format!("applications/{id}.desktop")), apps.join(format!("{id}.AppImage")));
    let old = file_of(&launcher);
    if to != file {
        if to.exists() && old.as_ref() != Some(&to) { return Err(format!("{} already exists", to.display()).into()) }
        fs::create_dir_all(apps)?;
        // Under another name first: the old version may be running.
        let part = apps.join(format!("{id}.part"));
        let copied = fs::copy(file, &part).and_then(|_| fs::set_permissions(&part, fs::Permissions::from_mode(0o755))).and_then(|_| fs::rename(&part, &to));
        if let Err(e) = copied { let _ = fs::remove_file(&part); return Err(e.into()) }
    }

    let name = field(&text, "Icon");
    let picture = [".DirIcon".into(), format!("{name}.svg"), format!("{name}.png")].iter().find_map(|n| {
        let b = pull(file, work, n)?;
        let kind = if b.starts_with(b"\x89PNG") { "png" } else if String::from_utf8_lossy(&b[..b.len().min(2000)]).contains("<svg") { "svg" } else { return None };
        Some((kind, b))
    });
    let icon = match picture {
        Some((kind, b)) => { let dir = share.join("fable-store/appimages"); fs::create_dir_all(&dir)?; let i = dir.join(format!("{id}.{kind}")); fs::write(&i, b)?; i.display().to_string() }
        None => "application-x-executable".into(),
    };
    let mut new = String::from("[Desktop Entry]\nType=Application\n");
    for l in main_part(&text).filter(|l| KEEP.contains(&l.split(['=', '[']).next().unwrap_or("").trim())) { new += l; new.push('\n') }
    if field(&text, "Name").is_empty() { new += &format!("Name={stem}\n") }
    // Its own program name means nothing outside; options and the place for files do.
    let options: String = field(&text, "Exec").split_whitespace().skip(1).filter(|w| w.starts_with('-') || ["%f", "%F", "%u", "%U"].contains(w)).map(|w| format!(" {w}")).collect();
    new += &format!("Exec=\"{0}\"{options}\nIcon={icon}\n{1}={0}\n", to.display(), KEYS[0]);
    fs::create_dir_all(share.join("applications"))?;
    fs::write(&launcher, new)?;
    if let Some(old) = old.filter(|o| *o != to && o != file && o.exists()) { trash(&old)? }
    Ok(launcher)
}
fn trash(file: &Path) -> Res<()> { ops::run("gio", &["trash", "--", &file.to_string_lossy()], &|_| ()) }

/// The AppImage goes to the trash, its launcher and icon go away.
pub fn remove(launcher: &Path) -> Res<()> {
    let file = file_of(launcher).ok_or("This is not an AppImage")?;
    if file.exists() { trash(&file)? }
    let icon = PathBuf::from(field(&fs::read_to_string(launcher)?, "Icon"));
    fs::remove_file(launcher)?;
    if icon.starts_with(index::data().join("appimages")) { let _ = fs::remove_file(icon); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A script that unpacks like an AppImage does.
    fn fake(dir: &Path, entry: &str) -> PathBuf {
        let f = dir.join("My App 2.AppImage");
        fs::write(&f, format!("#!/bin/sh\nmkdir -p squashfs-root/pics; cd squashfs-root\ncase $2 in\n'*.desktop') printf '{entry}' > app.desktop;;\n.DirIcon) ln -sf pics/a.png .DirIcon;;\npics/a.png) printf '\\211PNG' > pics/a.png;;\nevil) ln -sf ../../secret evil;;\nesac\n")).unwrap();
        fs::set_permissions(&f, fs::Permissions::from_mode(0o755)).unwrap();
        f
    }
    fn place(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("fable-images-{name}-{}", std::process::id()));
        for sub in ["work", "sys/applications", "share/applications"] { fs::create_dir_all(d.join(sub)).unwrap() }
        d
    }
    #[test] fn adds_and_updates() {
        let d = place("add");
        let f = fake(&d, "[Desktop Entry]\\nName=App\\nName[de]=Programm\\nExec=app run --big %%U\\nIcon=a\\nNoDisplay=true\\nX-AppImage-Version=2\\n[Desktop Action x]\\nExec=evil\\n");
        let add = || put(&f, &d.join("share"), &d.join("Applications"), &[d.join("sys")], &d.join("work")).unwrap();
        let l = add();
        let (text, to) = (fs::read_to_string(&l).unwrap(), d.join("Applications/app.AppImage"));
        assert_eq!(l, d.join("share/applications/app.desktop"));
        assert_eq!(field(&text, "Exec"), format!("\"{}\" --big %U", to.display()));
        assert_eq!((field(&text, "Name"), field(&text, "NoDisplay"), field(&text, "X-AppImage-Version")), ("App", "", "2"));
        assert!(text.contains("Name[de]=Programm") && !text.contains("evil"), "{text}");
        assert_eq!(fs::read(field(&text, "Icon")).unwrap(), b"\x89PNG", "found through its link");
        assert!(f.exists() && to.exists() && file_of(&l) == Some(to));
        assert_eq!(add(), l, "a second time replaces it");
        assert_eq!(launchers(&d.join("share")), [l]);
        assert!(pull(&f, &d.join("work"), "evil").is_none(), "a link out of the AppImage");
        fs::remove_dir_all(d).unwrap();
    }
    #[test] fn never_takes_another_apps_place() {
        let d = place("other");
        fs::write(d.join("sys/applications/app.desktop"), "[Desktop Entry]\nName=Brave\n").unwrap();
        let f = fake(&d, "[Desktop Entry]\\nName=App\\nExec=app\\n");
        let add = || put(&f, &d.join("share"), &d.join("Applications"), &[d.join("sys")], &d.join("work"));
        assert_eq!(add().unwrap(), d.join("share/applications/app-appimage.desktop"));
        fs::write(d.join("share/applications/app-appimage.desktop"), "[Desktop Entry]\nName=Mine\n").unwrap();
        assert!(add().is_err());
        fs::remove_dir_all(d).unwrap();
    }
    #[test] fn a_line_reads_back() {
        let x = index::Index::new(format!("sig\n{}", line("Echo\tMusic", "Plays | it", "/i.png", Path::new("/a/echo.desktop"), "1.1", Path::new("/A/Echo.AppImage"))));
        let (i, s) = x.find(index::Kind::Image, "/a/echo.desktop").unwrap();
        assert_eq!((x.app(i).title, x.app(i).icon, s.version, s.origin), ("Echo Music", "/i.png", "1.1", "/A/Echo.AppImage"));
        assert_eq!(x.search("echo mus", 9), [i]);
    }
    #[test] fn only_appimages_run() { assert!(!is_image(Path::new("/bin/sh")) && start("/bin/sh").is_err()); }
}
