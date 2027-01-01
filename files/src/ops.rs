//! Everything that touches files. Nothing here overwrites: a new name is either free or the operation stops.
use std::{collections::HashMap, ffi::{CString, OsStr, OsString}, fs, io::{self, Read}, os::unix::{ffi::{OsStrExt, OsStringExt}, process::CommandExt}, path::{Path, PathBuf}, process::{Command, Stdio}, sync::atomic::{AtomicBool, Ordering}, time::{Duration, SystemTime}};

pub type Res<T = ()> = Result<T, String>;
pub const LABELS: [&str; 7] = ["Red", "Orange", "Yellow", "Green", "Blue", "Purple", "Gray"];

#[derive(Clone, Default)]
pub struct Item { pub path: PathBuf, pub name: String, pub dir: bool, pub up: bool, pub size: u64, pub time: Option<SystemTime>, pub label: usize }
impl Item {
    /// The name without its ending, and the ending. Folders and names like ".bashrc" have none.
    pub fn split(&self) -> (&str, &str) {
        match self.name.rsplit_once('.') { Some((a, b)) if !self.dir && !a.is_empty() && !b.is_empty() && b.len() < 12 => (a, b), _ => (&self.name, "") }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Sort { Name, Ending, Size, Date }

/// shortcut: reads the folder on the interface thread, move to a thread if network drives feel slow.
pub fn list(dir: &Path, hidden: bool, filter: &str, sort: Sort, down: bool) -> io::Result<Vec<Item>> {
    let filter = filter.to_lowercase();
    let mut all: Vec<Item> = fs::read_dir(dir)?.flatten().filter_map(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        if (!hidden && name.starts_with('.')) || !name.to_lowercase().contains(&filter) { return None }
        let path = e.path();
        // Through links; a broken link still shows itself.
        let m = fs::metadata(&path).or_else(|_| e.metadata()).ok();
        Some(Item { dir: m.as_ref().is_some_and(|m| m.is_dir()), size: m.as_ref().map_or(0, |m| m.len()), time: m.and_then(|m| m.modified().ok()), label: label(&path), path, name, up: false })
    }).collect();
    all.sort_by_cached_key(|i| i.name.to_lowercase());
    match sort {
        Sort::Name => {}
        Sort::Ending => all.sort_by_cached_key(|i| i.split().1.to_lowercase()),
        Sort::Size => all.sort_by_key(|i| i.size),
        Sort::Date => all.sort_by_key(|i| i.time),
    }
    if down { all.reverse() }
    all.sort_by_key(|i| !i.dir);
    if let Some(up) = dir.parent() { all.insert(0, Item { path: up.into(), name: "..".into(), dir: true, up: true, ..Default::default() }) }
    Ok(all)
}

fn exists(p: &Path) -> bool { p.symlink_metadata().is_ok() }
fn show(p: &Path) -> String { p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned() }
fn c(p: &Path) -> CString { CString::new(p.as_os_str().as_bytes()).unwrap_or_default() }

/// The name itself when it is free, else "name copy.ext", "name copy 2.ext"…
pub fn free(want: &Path) -> PathBuf {
    if !exists(want) { return want.into() }
    let name = want.file_name().unwrap_or_default().as_bytes();
    let dot = if want.is_dir() { name.len() } else { name.iter().rposition(|b| *b == b'.').filter(|i| *i > 0).unwrap_or(name.len()) };
    (1..).map(|n| {
        let extra = if n == 1 { " copy".into() } else { format!(" copy {n}") };
        want.with_file_name(OsStr::from_bytes(&[&name[..dot], extra.as_bytes(), &name[dot..]].concat()))
    }).find(|p| !exists(p)).unwrap()
}

/// Renames only if nothing has the new name, checked by the kernel in the same step.
pub fn rename_free(from: &Path, to: &Path) -> io::Result<()> {
    if unsafe { libc::renameat2(libc::AT_FDCWD, c(from).as_ptr(), libc::AT_FDCWD, c(to).as_ptr(), libc::RENAME_NOREPLACE) } == 0 { return Ok(()) }
    let e = io::Error::last_os_error();
    // Some drives (FUSE, network) do not know the flag.
    if !matches!(e.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP)) { return Err(e) }
    if exists(to) { return Err(io::ErrorKind::AlreadyExists.into()) }
    fs::rename(from, to)
}

fn erase(p: &Path) -> io::Result<()> { if p.symlink_metadata()?.is_dir() { fs::remove_dir_all(p) } else { fs::remove_file(p) } }

/// Runs a helper to its end, or stops it when the person cancels.
fn run(cmd: &mut Command, stop: &AtomicBool, tick: impl FnMut()) -> Res { feed(cmd, Stdio::null(), stop, tick) }
pub fn feed(cmd: &mut Command, input: Stdio, stop: &AtomicBool, mut tick: impl FnMut()) -> Res {
    let mut child = cmd.stdin(input).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| format!("{}: {e}", cmd.get_program().to_string_lossy()))?;
    let mut pipe = child.stderr.take().unwrap();
    let said = std::thread::spawn(move || { let mut v = vec![]; let _ = pipe.read_to_end(&mut v); String::from_utf8_lossy(&v).into_owned() });
    loop {
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            let said = said.join().unwrap_or_default();
            return if s.success() { Ok(()) } else { Err(said.lines().next().unwrap_or("it stopped without a reason").into()) };
        }
        if stop.load(Ordering::Relaxed) { let _ = child.kill(); let _ = child.wait(); return Err("Cancelled".into()) }
        tick();
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Copies or moves to a name that must be free. The copy grows under a hidden name and appears only when it is complete;
/// after a move to another drive the original goes last.
pub fn put(from: &Path, to: &Path, moving: bool, stop: &AtomicBool, mut tick: impl FnMut(u64)) -> Res {
    let fail = |e: io::Error| if e.kind() == io::ErrorKind::AlreadyExists { format!("{} already exists", show(to)) } else { format!("{}: {e}", show(from)) };
    if exists(to) { return Err(fail(io::ErrorKind::AlreadyExists.into())) }
    if moving { match rename_free(from, to) { Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {} r => return r.map_err(fail) } }
    // The phone's own program hides half a file already.
    let phone = on_phone(to);
    let part = if phone { to.into() } else { free(&to.with_file_name(format!(".fable-part-{}", std::process::id()))) };
    let done = run(Command::new("cp").args(["-a", "-T", "--"]).arg(from).arg(&part), stop, || tick(part.metadata().map_or(0, |m| m.len()))).and_then(|_| match phone {
        true if arrived(from, to) => Ok(()),
        true => Err(format!("{} did not reach the phone. Is it full, or was the cable out?", show(from))),
        false => rename_free(&part, to).map_err(fail),
    });
    if done.is_err() { let _ = erase(&part); return done }
    if moving { erase(from).map_err(|e| format!("{} was copied, but the original could not be removed: {e}", show(from)))? }
    Ok(())
}

/// A file goes to the phone only after it is closed, and nobody hears when that fails. So this asks for its size there,
/// past what the kernel remembers; the answer comes when the file has been sent.
fn arrived(from: &Path, to: &Path) -> bool {
    let Ok(m) = from.symlink_metadata() else { return false };
    if m.is_dir() { return to.is_dir() && fs::read_dir(from).is_ok_and(|mut l| l.all(|e| e.is_ok_and(|e| arrived(&e.path(), &to.join(e.file_name()))))) }
    let mut there: libc::statx = unsafe { std::mem::zeroed() };
    unsafe { libc::statx(libc::AT_FDCWD, c(to).as_ptr(), libc::AT_STATX_FORCE_SYNC, libc::STATX_SIZE, &mut there) == 0 && there.stx_size == m.len() }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Clash { KeepBoth, Replace, Skip }

/// Puts one item into a folder. Returns where it is now, or None when it was skipped.
pub fn place(from: &Path, dir: &Path, moving: bool, clash: Clash, stop: &AtomicBool, tick: impl FnMut(u64)) -> Res<Option<PathBuf>> {
    let mut to = dir.join(from.file_name().ok_or("This cannot be moved")?);
    let real = |p: &Path| p.canonicalize().unwrap_or(p.into());
    // The item itself, not what a link points at.
    let me = from.parent().map(real).unwrap_or_default().join(from.file_name().unwrap());
    if !from.is_symlink() && real(dir).starts_with(&me) { return Err(format!("{} cannot go into itself", show(from))) }
    let here = me.parent() == Some(&real(dir));
    if here && moving { return Ok(None) }
    if exists(&to) {
        match if here { Clash::KeepBoth } else { clash } {
            Clash::Skip => return Ok(None),
            Clash::KeepBoth => to = free(&to),
            Clash::Replace if me.starts_with(real(dir).join(from.file_name().unwrap())) => return Err(format!("{} is inside the folder it would replace", show(from))),
            Clash::Replace if on_phone(&to) => delete(&to)?,
            Clash::Replace => trash(&[to.clone()])?,
        }
    }
    put(from, &to, moving, stop, tick)?;
    Ok(Some(to))
}

pub fn rename(from: &Path, name: &str) -> Res<PathBuf> {
    if name.is_empty() || name == "." || name == ".." || name.contains('/') { return Err("A name cannot be empty or contain /".into()) }
    let to = from.with_file_name(name);
    if to != from { rename_free(from, &to).map_err(|e| if e.kind() == io::ErrorKind::AlreadyExists { format!("{name} already exists") } else { e.to_string() })? }
    Ok(to)
}

pub fn trash(paths: &[PathBuf]) -> Res { run(Command::new("gio").args(["trash", "--"]).args(paths), &AtomicBool::new(false), || ()) }

pub fn data_home() -> PathBuf { std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()).map_or_else(|| home().join(".local/share"), PathBuf::from) }
pub fn home() -> PathBuf { std::env::home_dir().unwrap_or("/".into()) }
pub fn trash_dir() -> PathBuf { data_home().join("Trash/files") }
fn note(p: &Path) -> PathBuf { let mut n = p.file_name().unwrap_or_default().to_os_string(); n.push(".trashinfo"); p.parent().and_then(Path::parent).unwrap_or(p).join("info").join(n) }

fn came_from(p: &Path) -> Option<PathBuf> { fs::read_to_string(note(p)).ok()?.lines().find_map(|l| l.strip_prefix("Path=")).map(decode).filter(|p| p.is_absolute()) }
/// Where an item that was just trashed is now. Drives with a trash of their own are not searched.
pub fn in_trash(before: &Path) -> Option<PathBuf> {
    fs::read_dir(trash_dir()).ok()?.flatten().map(|e| e.path()).filter(|p| came_from(p).as_deref() == Some(before)).max_by_key(|p| note(p).metadata().and_then(|m| m.modified()).ok())
}

/// Puts something from the trash back where it was.
pub fn put_back(p: &Path) -> Res {
    let to = came_from(p).ok_or_else(|| format!("Nobody noted where {} came from", show(p)))?;
    if let Some(dir) = to.parent() { fs::create_dir_all(dir).map_err(|e| e.to_string())? }
    put(p, &to, true, &AtomicBool::new(false), |_| ())?;
    let _ = fs::remove_file(note(p));
    Ok(())
}
pub fn delete(p: &Path) -> Res {
    erase(p).map_err(|e| format!("{}: {e}", show(p)))?;
    if p.parent() == Some(&trash_dir()) { let _ = fs::remove_file(note(p)); }
    Ok(())
}

/// Tells from now on when something in a folder appears, goes or gets another name.
#[allow(dead_code)] // for the shell
pub fn watch(dir: &Path, tell: impl Fn() + Send + 'static) {
    let dir = c(dir);
    std::thread::spawn(move || unsafe {
        let fd = libc::inotify_init1(libc::IN_CLOEXEC);
        if libc::inotify_add_watch(fd, dir.as_ptr(), libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVE | libc::IN_ONLYDIR) < 0 { return }
        let mut b = [0u8; 4096];
        // Many files at once are one piece of news.
        while libc::read(fd, b.as_mut_ptr().cast(), b.len()) > 0 { tell(); std::thread::sleep(Duration::from_millis(200)) }
    });
}
/// Where the person keeps their "Documents" and so on.
pub fn user_dir(key: &str) -> PathBuf {
    let conf = std::env::var_os("XDG_CONFIG_HOME").map_or(home().join(".config"), PathBuf::from).join("user-dirs.dirs");
    fs::read_to_string(conf).unwrap_or_default().lines().find_map(|l| l.strip_prefix(&format!("XDG_{}_DIR=\"", key.to_uppercase()))?.strip_suffix('"').map(|v| v.strip_prefix("$HOME").map_or(PathBuf::from(v), |r| home().join(r.trim_start_matches('/')))))
        .unwrap_or_else(|| home().join(key))
}

pub fn encode(p: &Path) -> String { p.as_os_str().as_bytes().iter().map(|b| if b.is_ascii_alphanumeric() || b"/-._~".contains(b) { (*b as char).to_string() } else { format!("%{b:02X}") }).collect() }
pub fn decode(s: &str) -> PathBuf {
    let (b, mut out, mut i) = (s.as_bytes(), vec![], 0);
    while i < b.len() {
        match (b[i] == b'%').then(|| b.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten() {
            Some(x) => { out.push(x); i += 3 }
            None => { out.push(b[i]); i += 1 }
        }
    }
    OsString::from_vec(out).into()
}

pub fn is_archive(name: &str) -> bool {
    let n = name.to_lowercase();
    n.contains(".tar.") || [".zip", ".tar", ".tgz", ".txz", ".tbz2", ".7z", ".rar", ".iso"].iter().any(|e| n.ends_with(e))
}
pub fn compress(items: &[PathBuf], dir: &Path, stop: &AtomicBool) -> Res<PathBuf> {
    let mut name = if let [one] = items { one.file_name().unwrap_or_default().to_os_string() } else { "Archive".into() };
    name.push(".zip");
    let (to, part) = (free(&dir.join(name)), free(&dir.join(format!(".fable-part-{}", std::process::id()))));
    // "./" keeps names starting with - or @ from being read as options.
    let names = items.iter().map(|p| Path::new(".").join(p.file_name().unwrap_or_default()));
    let done = run(Command::new("bsdtar").args(["--format", "zip", "-cf"]).arg(&part).arg("-C").arg(dir).args(names), stop, || ()).and_then(|_| rename_free(&part, &to).map_err(|e| e.to_string()));
    if done.is_err() { let _ = erase(&part); }
    done.map(|_| to)
}
/// Unpacks into a new folder of its own.
pub fn extract(file: &Path, dir: &Path, stop: &AtomicBool) -> Res<PathBuf> {
    let name = show(file);
    let stem = name.to_lowercase().find(".tar").filter(|i| *i > 0 && name.is_char_boundary(*i)).map(|i| &name[..i]).unwrap_or(name.rsplit_once('.').map_or(&name, |x| x.0));
    let to = free(&dir.join(stem));
    fs::create_dir(&to).map_err(|e| e.to_string())?;
    let done = run(Command::new("bsdtar").arg("-xf").arg(file).arg("-C").arg(&to), stop, || ());
    if done.is_err() { let _ = erase(&to); }
    done.map(|_| to)
}

const TAGS: &std::ffi::CStr = c"user.xdg.tags";
fn tags(p: &Path) -> String {
    let mut b = [0u8; 512];
    let n = unsafe { libc::getxattr(c(p).as_ptr(), TAGS.as_ptr(), b.as_mut_ptr().cast(), b.len()) };
    String::from_utf8_lossy(&b[..n.max(0) as usize]).into_owned()
}
/// 0 is no label, else the place in LABELS counted from 1.
fn label(p: &Path) -> usize { tags(p).split(',').find_map(|t| LABELS.iter().position(|l| *l == t)).map_or(0, |i| i + 1) }
/// Stored the way other desktops store tags. Tags of another kind stay.
pub fn set_label(p: &Path, label: usize) -> Res {
    let old = tags(p);
    let new = old.split(',').filter(|t| !t.is_empty() && !LABELS.contains(t)).chain(label.checked_sub(1).map(|i| LABELS[i])).collect::<Vec<_>>().join(",");
    if unsafe { libc::setxattr(c(p).as_ptr(), TAGS.as_ptr(), new.as_ptr().cast(), new.len(), 0) } == 0 { Ok(()) } else { Err(format!("{}: {}", show(p), io::Error::last_os_error())) }
}

/// Free and total bytes of the drive a folder is on.
pub fn space(p: &Path) -> (u64, u64) {
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c(p).as_ptr(), &mut s) } != 0 { return (0, 0) }
    (s.f_bavail * s.f_frsize, s.f_blocks * s.f_frsize)
}
pub fn bytes(n: u64) -> String {
    if n < 1000 { return format!("{n} B") }
    let (mut x, mut u) = (n as f64 / 1000., 0);
    while x >= 999.5 && u < 4 { x /= 1000.; u += 1 }
    format!("{x:.*} {}", (x < 99.95) as usize, ["kB", "MB", "GB", "TB", "PB"][u])
}
pub fn date(t: SystemTime) -> String {
    let secs = t.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs() as libc::time_t);
    let mut m: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&secs, &mut m) };
    format!("{:02}/{:02}/{} {:02}:{:02}", m.tm_mday, m.tm_mon + 1, m.tm_year + 1900, m.tm_hour, m.tm_min)
}

#[derive(Clone)]
pub struct Drive { pub node: String, pub name: String, pub mount: Option<PathBuf> }
pub fn drives() -> Vec<Drive> {
    let out = Command::new("lsblk").args(["-J", "-o", "PATH,LABEL,SIZE,MOUNTPOINTS,FSTYPE,PARTTYPENAME"]).output().map(|o| o.stdout).unwrap_or_default();
    let mut all = parse_drives(&serde_json::from_slice(&out).unwrap_or_default());
    all.extend(phones(Path::new("/sys/bus/usb/devices")));
    all
}

/// Before the serial number of a phone, where a drive has its device file.
pub const PHONE: &str = "mtp:";
/// Phones and cameras on a cable that offer their files.
pub fn phones(usb: &Path) -> Vec<Drive> {
    let mounts = fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    let mut out: Vec<Drive> = fs::read_dir(usb).into_iter().flatten().flatten().filter_map(|e| {
        let part = e.file_name().into_string().ok()?;
        let (device, _) = part.split_once(':')?;
        let read = |p: PathBuf| fs::read_to_string(p).unwrap_or_default().trim().to_owned();
        let of = |f: &str| read(e.path().join(f));
        // The class for pictures; older phones only say it in words.
        if [of("bInterfaceClass"), of("bInterfaceSubClass"), of("bInterfaceProtocol")] != ["06", "01", "01"] && of("interface") != "MTP" { return None }
        let own = |f: &str| read(usb.join(device).join(f));
        let name = own("product").replace('/', " ");
        let (name, node) = (if name.is_empty() { "Phone".into() } else { name }, format!("{PHONE}{}", own("serial")));
        let at = phone_dir(&node, &name);
        let open = mounts.lines().any(|l| l.split(' ').nth(1).is_some_and(|m| m.replace("\\040", " ") == at.to_string_lossy()));
        Some(Drive { node, name, mount: open.then_some(at) })
    }).collect();
    out.sort_by(|a, b| a.node.cmp(&b.node));
    out.dedup_by(|a, b| a.node == b.node);
    out
}
fn phones_dir() -> PathBuf { std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from).join("fable-phones") }
/// There is no trash on a phone.
pub fn on_phone(p: &Path) -> bool { p.starts_with(phones_dir()) }
fn phone_dir(node: &str, name: &str) -> PathBuf {
    phones_dir().join(node.strip_prefix(PHONE).unwrap_or("").replace('/', "_")).join(name)
}
/// Shows the phone's files in a folder. The program that does it goes on without this one and ends when the phone is gone.
pub fn open_phone(d: &Drive) -> Res<()> {
    let at = phone_dir(&d.node, &d.name);
    let log = at.parent().unwrap_or(&at).join("log");
    fs::create_dir_all(&at).map_err(|e| e.to_string())?;
    let mode = |m| std::os::unix::fs::PermissionsExt::from_mode(m);
    let below = fs::File::open(&at).and_then(|f| f.set_permissions(mode(0o700)).map(|_| f)).map_err(|e| e.to_string())?;
    let said = fs::File::create(&log).map_err(|e| e.to_string())?;
    let mut c = Command::new("/usr/lib/fable-os/mtp-mount");
    let serial = &d.node[PHONE.len()..];
    if !serial.is_empty() { c.args(["-d", serial]); }
    let mut c = c.arg(&at).stdin(Stdio::null()).stdout(Stdio::null()).stderr(said).process_group(0).spawn().map_err(|e| format!("Phones cannot be opened: {e}"))?;
    let locked = "Unlock the phone, choose “File transfer” on it, then click it here again";
    for _ in 0..150 {
        std::thread::sleep(Duration::from_millis(100));
        if c.try_wait().is_ok_and(|e| e.is_some()) { eprintln!("{}", fs::read_to_string(&log).unwrap_or_default()); return Err(locked.into()) }
        if phones(Path::new("/sys/bus/usb/devices")).iter().any(|p| p.node == d.node && p.mount.is_some()) {
            // Once the cable is out, this is a folder in memory that is gone after the login: nothing may be put into it.
            let _ = below.set_permissions(mode(0o500));
            // A locked phone opens, but shows nothing.
            if fs::read_dir(&at).is_ok_and(|mut l| l.next().is_some()) { std::thread::spawn(move || c.wait()); return Ok(()) }
            let _ = close_phone(d);
            let _ = c.wait();
            return Err(locked.into())
        }
    }
    let _ = c.kill();
    let _ = c.wait();
    Err("The phone does not answer. Take the cable out and in again".into())
}
/// Ends when the last byte is on the phone.
pub fn close_phone(d: &Drive) -> Res<()> {
    let at = phone_dir(&d.node, &d.name);
    let o = Command::new("fusermount3").arg("-u").arg(&at).stdin(Stdio::null()).output().map_err(|e| format!("fusermount3: {e}"))?;
    if !o.status.success() { return Err("A program still uses the phone".into()) }
    let at = at.to_string_lossy();
    let busy = || fs::read_dir("/proc").into_iter().flatten().flatten().any(|e| fs::read(e.path().join("cmdline")).is_ok_and(|c| { let c = String::from_utf8_lossy(&c); c.contains("/mtp-mount\0") && c.contains(&*at) }));
    while busy() { std::thread::sleep(Duration::from_millis(200)) }
    Ok(())
}
fn parse_drives(v: &serde_json::Value) -> Vec<Drive> {
    let mut out = vec![];
    for d in v["blockdevices"].as_array().or(v["children"].as_array()).into_iter().flatten() {
        out.extend(parse_drives(d));
        let s = |k: &str| d[k].as_str().unwrap_or("").to_string();
        let mounts: Vec<&str> = d["mountpoints"].as_array().into_iter().flatten().filter_map(|m| m.as_str()).collect();
        let system = mounts.contains(&"/");
        let kind = s("fstype");
        let inner = ["", "swap", "crypto_LUKS", "LVM2_member", "linux_raid_member", "squashfs"].contains(&kind.as_str()) || s("parttypename") == "EFI System" || mounts.iter().any(|m| m.starts_with("/boot") || m.starts_with("/efi") || *m == "[SWAP]");
        if !system && inner { continue }
        let name = if system { "System".into() } else if s("label").is_empty() { format!("{} drive", s("size")) } else { s("label") };
        out.push(Drive { node: s("path"), name, mount: if system { Some("/".into()) } else { mounts.first().map(|m| m.into()) } });
    }
    out
}

/// File endings to icon names, from the shared list every desktop uses.
pub fn icon_names() -> HashMap<String, String> {
    let generic: HashMap<String, String> = fs::read_to_string("/usr/share/mime/generic-icons").unwrap_or_default().lines().filter_map(|l| l.split_once(':')).map(|(a, b)| (a.into(), b.into())).collect();
    let mut out = HashMap::new();
    for l in fs::read_to_string("/usr/share/mime/globs2").unwrap_or_default().lines() {
        let mut p = l.splitn(4, ':');
        let (Some(_), Some(mime), Some(glob)) = (p.next(), p.next(), p.next()) else { continue };
        let Some(end) = glob.strip_prefix("*.") else { continue };
        let family = mime.split('/').next().unwrap_or("");
        out.entry(end.to_lowercase()).or_insert_with(|| format!("{} {} {family}-x-generic", mime.replace('/', "-"), generic.get(mime).map_or("", |s| s)));
    }
    out
}

/// Names of the icons that suit an item, the best first.
pub fn icons_of(i: &Item, names: &HashMap<String, String>) -> String {
    if i.dir {
        let special = [("Desktop", "user-desktop"), ("Documents", "folder-documents"), ("Downloads", "folder-downloads"), ("Music", "folder-music"), ("Pictures", "folder-pictures"), ("Videos", "folder-videos"), ("Public", "folder-publicshare"), ("Templates", "folder-templates")];
        return format!("{} folder", special.iter().find(|s| i.name == s.0 && i.path.parent() == Some(&home())).map_or("folder", |s| s.1));
    }
    // "a.tar.gz" is looked up as tar.gz first, then as gz.
    let low = i.name.to_lowercase();
    let hit = low.match_indices('.').find_map(|(k, _)| names.get(&low[k + 1..]).cloned());
    format!("{} text-x-generic unknown", hit.unwrap_or_default())
}

/// Whether a file name suits one of the patterns: "*.png", "*.[pP][nN][gG]", "image/png" or "image/*". No patterns suit everything.
pub fn fits(name: &str, patterns: &[String], names: &HashMap<String, String>) -> bool {
    fn glob(p: &[char], n: &[char]) -> bool {
        match p {
            [] => n.is_empty(),
            ['*', rest @ ..] => (0..=n.len()).any(|i| glob(rest, &n[i..])),
            ['[', rest @ ..] if rest.contains(&']') => { let end = rest.iter().position(|c| *c == ']').unwrap_or(0); n.first().is_some_and(|c| rest[..end].contains(c)) && glob(&rest[end + 1..], &n[1..]) }
            [c, rest @ ..] => n.first().is_some_and(|x| *c == '?' || c == x) && glob(rest, &n[1..]),
        }
    }
    let low = name.to_lowercase();
    let kind = low.match_indices('.').find_map(|(k, _)| names.get(&low[k + 1..])).and_then(|v| v.split(' ').next()).unwrap_or("");
    let chars = |s: &str| s.to_lowercase().chars().collect::<Vec<_>>();
    patterns.is_empty() || patterns.iter().any(|p| if p.contains('/') { glob(&chars(&p.replace('/', "-")), &chars(kind)) } else { glob(&chars(p), &chars(name)) })
}

/// Is item `i` of a list with `wide` columns inside these lines and columns, both ends included?
pub fn touched(i: i32, lines: (i32, i32), cols: (i32, i32), wide: i32) -> bool { (lines.0..=lines.1).contains(&(i / wide)) && (cols.0..=cols.1).contains(&(i % wide)) }

#[cfg(test)]
mod tests {
    use super::*;
    fn go() -> AtomicBool { AtomicBool::new(false) }
    /// A new empty folder for one test.
    fn room(n: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("fable-files-{n}-{}", std::process::id())); let _ = fs::remove_dir_all(&d); fs::create_dir_all(d.join("a")).unwrap(); fs::create_dir_all(d.join("b")).unwrap(); d }
    fn read(p: PathBuf) -> String { fs::read_to_string(p).unwrap() }

    #[test] fn a_rectangle_touches() {
        let on = |lines, cols, wide| (0..10).filter(|i| touched(*i, lines, cols, wide)).collect::<Vec<_>>();
        assert_eq!(on((2, 4), (0, 0), 1), [2, 3, 4], "a list");
        assert_eq!(on((0, 1), (1, 2), 4), [1, 2, 5, 6], "icons");
        assert!(on((0, 1), (2, 1), 4).is_empty(), "between two columns");
    }
    #[test] fn patterns_choose_files() {
        let names = HashMap::from([("png".to_string(), "image-png  image-x-generic".to_string())]);
        let ok = |n: &str, p: &str| fits(n, &p.split_whitespace().map(String::from).collect::<Vec<_>>(), &names);
        assert!(ok("a.PNG", "image/png") && ok("a.png", "image/*") && ok("a.png", "*.jpg *.[pP][nN][gG]") && ok("x", "") && ok("x", "*"));
        assert!(!ok("a.txt", "image/*") && !ok("png", "*.png") && !ok("a.pngx", "*.png"));
    }
    #[test] fn never_overwrites() {
        let d = room("keep");
        fs::write(d.join("a/x.txt"), "new").unwrap(); fs::write(d.join("b/x.txt"), "old").unwrap();
        assert!(put(&d.join("a/x.txt"), &d.join("b/x.txt"), true, &go(), |_| ()).is_err());
        assert!(rename(&d.join("a/x.txt"), "../b/x.txt").is_err());
        assert_eq!(place(&d.join("a/x.txt"), &d.join("b"), true, Clash::Skip, &go(), |_| ()), Ok(None));
        assert_eq!((read(d.join("a/x.txt")), read(d.join("b/x.txt"))), ("new".into(), "old".into()));
        assert_eq!(place(&d.join("a/x.txt"), &d.join("b"), false, Clash::KeepBoth, &go(), |_| ()), Ok(Some(d.join("b/x copy.txt"))));
        assert_eq!(place(&d.join("a/x.txt"), &d.join("b"), true, Clash::KeepBoth, &go(), |_| ()), Ok(Some(d.join("b/x copy 2.txt"))));
        assert!(!d.join("a/x.txt").exists() && read(d.join("b/x copy 2.txt")) == "new" && read(d.join("b/x.txt")) == "old");
        fs::remove_dir_all(d).unwrap();
    }
    #[test] fn refuses_to_eat_itself() {
        let d = room("self");
        fs::create_dir_all(d.join("a/in/a")).unwrap(); fs::write(d.join("a/in/a/f"), "1").unwrap();
        assert!(place(&d.join("a"), &d.join("a/in"), true, Clash::KeepBoth, &go(), |_| ()).is_err());
        assert!(place(&d.join("a"), &d.join("a"), false, Clash::KeepBoth, &go(), |_| ()).is_err());
        assert!(place(&d.join("a/in/a"), &d, true, Clash::Replace, &go(), |_| ()).is_err());
        assert_eq!(place(&d.join("a"), &d, true, Clash::Replace, &go(), |_| ()), Ok(None));
        assert_eq!(read(d.join("a/in/a/f")), "1");
        fs::remove_dir_all(d).unwrap();
    }
    #[test] fn knows_what_arrived() {
        let d = room("arrived");
        fs::create_dir_all(d.join("a/sub")).unwrap(); fs::write(d.join("a/sub/f"), "hello").unwrap();
        put(&d.join("a"), &d.join("new"), false, &go(), |_| ()).unwrap();
        assert!(arrived(&d.join("a"), &d.join("new")));
        fs::write(d.join("new/sub/f"), "").unwrap(); assert!(!arrived(&d.join("a"), &d.join("new")));
        fs::remove_file(d.join("new/sub/f")).unwrap(); assert!(!arrived(&d.join("a"), &d.join("new")));
        fs::remove_dir_all(d).unwrap();
    }
    #[test] fn copies_whole_and_cancels_clean() {
        let d = room("copy");
        fs::create_dir(d.join("a/sub")).unwrap(); fs::write(d.join("a/sub/-odd @name\n.txt"), "hi").unwrap();
        std::os::unix::fs::symlink("nowhere", d.join("a/link")).unwrap();
        place(&d.join("a"), &d.join("b"), false, Clash::Skip, &go(), |_| ()).unwrap();
        assert_eq!(read(d.join("b/a/sub/-odd @name\n.txt")), "hi");
        assert_eq!(fs::read_link(d.join("b/a/link")).unwrap(), Path::new("nowhere"));
        assert_eq!(d.join("a").metadata().unwrap().modified().unwrap(), d.join("b/a").metadata().unwrap().modified().unwrap());
        fs::write(d.join("big"), vec![1; 300_000_000]).unwrap();
        assert!(place(&d.join("big"), &d.join("b"), false, Clash::Skip, &AtomicBool::new(true), |_| ()).is_err());
        assert_eq!(fs::read_dir(d.join("b")).unwrap().count(), 1);
        fs::remove_dir_all(d).unwrap();
    }
    /// /dev/shm and the home folder are different drives on every Linux system.
    #[test] fn moves_between_drives() {
        let (d, e) = (room("drive"), Path::new("/dev/shm").join(format!("fable-files-{}", std::process::id())));
        fs::create_dir_all(e.join("k")).unwrap(); fs::write(e.join("k/f"), "1").unwrap();
        let d2 = if d.starts_with("/dev/shm") { return } else { d.join("b") };
        place(&e.join("k"), &d2, true, Clash::Skip, &go(), |_| ()).unwrap();
        assert!(!e.join("k").exists() && read(d2.join("k/f")) == "1");
        fs::remove_dir_all(d).unwrap(); fs::remove_dir_all(e).unwrap();
    }
    #[test] fn zips_and_unzips() {
        let d = room("zip");
        fs::write(d.join("a/@one"), "1").unwrap(); fs::write(d.join("a/-two"), "2").unwrap();
        let z = compress(&[d.join("a/@one"), d.join("a/-two")], &d.join("a"), &go()).unwrap();
        assert_eq!(z, d.join("a/Archive.zip"));
        let out = extract(&z, &d.join("b"), &go()).unwrap();
        assert_eq!((read(out.join("@one")), read(out.join("-two"))), ("1".into(), "2".into()));
        fs::write(d.join("a/bad.tar.gz"), "no").unwrap();
        assert!(extract(&d.join("a/bad.tar.gz"), &d.join("b"), &go()).is_err() && !d.join("b/bad").exists());
        fs::remove_dir_all(d).unwrap();
    }
    #[test] fn lists_in_order() {
        let d = room("list");
        for (n, s) in [("b.txt", 5), ("A.rs", 9), (".hid", 1)] { fs::write(d.join(n), vec![0; s]).unwrap() }
        let names = |h, f, s, down| list(&d, h, f, s, down).unwrap().into_iter().map(|i| i.name).collect::<Vec<_>>();
        assert_eq!(names(false, "", Sort::Name, false), ["..", "a", "b", "A.rs", "b.txt"]);
        assert_eq!(names(true, "", Sort::Size, true)[3..], ["A.rs", "b.txt", ".hid"]);
        assert_eq!(names(false, "TXT", Sort::Name, false), ["..", "b.txt"]);
        fs::remove_dir_all(d).unwrap();
    }
    #[test] fn finds_phones() {
        let d = room("usb");
        for (at, files) in [("1-2", &[("product", "Pixel 9"), ("serial", "ABC")][..]), ("1-2:1.0", &[("bInterfaceClass", "06"), ("bInterfaceSubClass", "01"), ("bInterfaceProtocol", "01")]), ("1-3", &[("product", "Old"), ("serial", "X")]), ("1-3:1.1", &[("bInterfaceClass", "ff"), ("interface", "MTP")]), ("1-4", &[("product", "Mouse")]), ("1-4:1.0", &[("bInterfaceClass", "03")])] {
            fs::create_dir_all(d.join(at)).unwrap();
            for (f, t) in files { fs::write(d.join(at).join(f), format!("{t}\n")).unwrap() }
        }
        assert_eq!(phones(&d).iter().map(|p| (p.node.as_str(), p.name.as_str(), p.mount.is_some())).collect::<Vec<_>>(), [("mtp:ABC", "Pixel 9", false), ("mtp:X", "Old", false)]);
        fs::remove_dir_all(d).unwrap();
    }
    #[test] fn small_things() {
        let odd = Path::new("/tmp/50% ü\n#");
        assert_eq!(decode(&encode(odd)), odd);
        assert_eq!(decode("%zz%4"), Path::new("%zz%4"));
        assert_eq!((bytes(999), bytes(1500), bytes(999_960), bytes(234_500_000_000)), ("999 B".into(), "1.5 kB".into(), "1.0 MB".into(), "234 GB".into()));
        let v = serde_json::json!({"blockdevices":[{"path":"/dev/a","children":[{"path":"/dev/a1","fstype":"vfat","mountpoints":["/boot"]},{"path":"/dev/a2","fstype":"btrfs","mountpoints":["/home","/"]}]},{"path":"/dev/b","label":"USB","fstype":"exfat","mountpoints":[null]}]});
        assert_eq!(parse_drives(&v).iter().map(|d| (d.name.as_str(), d.mount.is_some())).collect::<Vec<_>>(), [("System", true), ("USB", false)]);
    }
}
