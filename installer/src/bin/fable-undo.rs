//! Keeps the system as it was before each update. `save` runs before pacman changes anything; the boot menu then offers the
//! old system; `keep`, run inside the old system, makes it the normal one again. Personal files are never touched.
use std::{fs, path::{Path, PathBuf}, process::{Command, Stdio, exit}};

type Res<T = ()> = Result<T, String>;
const TOP: &str = "/run/fable-undo";
/// How many old systems stay.
const MOST: usize = 5;

fn main() {
    let what = std::env::args().nth(1).unwrap_or_default();
    let Some((device, part)) = root(&fs::read_to_string("/proc/self/mountinfo").unwrap_or_default()) else {
        // Not a system that Fable's installer made: updates go on as usual.
        if what == "save" { return }
        eprintln!("fable-undo: this system was not installed by Fable's installer");
        exit(1)
    };
    // While the installer still puts the system together there is nothing to go back to.
    if what == "save" && !Path::new("/boot/grub/grub.cfg").exists() { return }
    if what == "state" { return println!("{}", part.strip_prefix("/@undo/").map(date).unwrap_or_default()) }
    if unsafe { libc::getuid() } != 0 { eprintln!("fable-undo: this has to run as root"); exit(1) }
    let end = with_top(&device, || match what.as_str() {
        "save" => save(&part).and_then(|_| menu(&part)),
        "keep" => keep(&part),
        _ => Err("usage: fable-undo save | keep | state".into()),
    });
    if let Err(e) = end { eprintln!("fable-undo: {e}"); exit(1) }
}

/// The device and the part of it that is the root folder now, when both are Fable's.
fn root(mounts: &str) -> Option<(String, String)> {
    mounts.lines().find_map(|l| {
        let (a, b) = l.split_once(" - ")?;
        let (a, b): (Vec<_>, Vec<_>) = (a.split(' ').collect(), b.split(' ').collect());
        (a.get(4) == Some(&"/") && b[0] == "btrfs" && (a[3] == "/@" || a[3].starts_with("/@undo/"))).then(|| (b[1].to_owned(), a[3].to_owned()))
    })
}
fn run(cmd: &str, args: &[&str]) -> Res<String> {
    let o = Command::new(cmd).args(args).stdin(Stdio::null()).output().map_err(|e| format!("{cmd}: {e}"))?;
    if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).trim().into()) } else { Err(format!("{cmd}: {}", String::from_utf8_lossy(&o.stderr).trim())) }
}
/// Opens the whole file system for a moment, with all its parts side by side.
fn with_top(device: &str, f: impl FnOnce() -> Res) -> Res {
    fs::create_dir_all(TOP).map_err(|e| e.to_string())?;
    run("mount", &["-o", "subvolid=5", device, TOP])?;
    let r = f();
    let _ = run("umount", &[TOP]);
    r
}
fn undo() -> PathBuf { Path::new(TOP).join("@undo") }
/// The names are times, so they sort by age.
fn saved() -> Vec<String> {
    let mut l: Vec<String> = fs::read_dir(undo()).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !n.starts_with('.')).collect();
    l.sort();
    l
}
/// "2026-12-31_09-45-10" for people.
fn date(name: &str) -> String {
    let (d, t) = name.split_once('_').unwrap_or((name, ""));
    let mut p = d.split('-');
    let (y, m, day) = (p.next().unwrap_or(""), p.next().and_then(|m| m.parse::<usize>().ok()).unwrap_or(0), p.next().unwrap_or(""));
    let month = ["", "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"].get(m).copied().unwrap_or("");
    format!("{} {month} {y}, {}", day.trim_start_matches('0'), t.splitn(3, '-').take(2).collect::<Vec<_>>().join(":"))
}
/// A system has to know which part it starts from, and must not think that pacman still runs.
fn settle(system: &Path, part: &str) -> Res {
    let f = system.join("etc/fstab");
    let text = fs::read_to_string(&f).map_err(|e| format!("fstab: {e}"))?;
    fs::write(&f, rename(&text, part)).map_err(|e| format!("fstab: {e}"))?;
    let _ = fs::remove_file(system.join("var/lib/pacman/db.lck"));
    Ok(())
}
fn rename(fstab: &str, part: &str) -> String {
    fstab.lines().map(|l| {
        let mut w: Vec<String> = l.split_whitespace().map(String::from).collect();
        if w.len() < 4 || w[0].starts_with('#') || w[1] != "/" { return format!("{l}\n") }
        w[3] = w[3].split(',').map(|o| if o.starts_with("subvol=") { format!("subvol={part}") } else { o.to_owned() }).collect::<Vec<_>>().join(",");
        w.join(" ") + "\n"
    }).collect()
}
fn new_name() -> Res<String> { run("date", &["+%Y-%m-%d_%H-%M-%S"]) }

fn save(now: &str) -> Res {
    let name = new_name()?;
    let to = undo().join(&name);
    let part = Path::new(TOP).join(&now[1..]);
    run("btrfs", &["subvolume", "snapshot", &part.to_string_lossy(), &to.to_string_lossy()])?;
    settle(&to, &format!("/@undo/{name}"))?;
    let all = saved();
    // The one that runs now stays, whatever its age.
    for old in all.iter().take(all.len().saturating_sub(MOST)).filter(|n| format!("/@undo/{n}") != now) { run("btrfs", &["subvolume", "delete", &undo().join(old).to_string_lossy()])?; }
    Ok(())
}

/// Writes what the boot menu offers. GRUB always reads the menu of the normal system (@).
fn menu(_: &str) -> Res {
    let uuid = run("findmnt", &["-no", "UUID", TOP])?;
    let words = fs::read_to_string("/etc/default/grub.d/fable.cfg").unwrap_or_default();
    let words = words.lines().find_map(|l| l.strip_prefix("GRUB_CMDLINE_LINUX_DEFAULT=")).unwrap_or("").trim_matches('"').to_owned();
    let list: Vec<(String, Vec<String>)> = saved().into_iter().rev().map(|n| {
        let boot = undo().join(&n).join("boot");
        let mut k: Vec<String> = fs::read_dir(boot).into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str()?.strip_prefix("vmlinuz-").map(String::from)).collect();
        k.sort();
        (n, k)
    }).collect();
    let to = Path::new(TOP).join("@/boot/grub/fable-undo.cfg");
    fs::write(&to, entries(&list, &uuid, &words)).map_err(|e| format!("boot menu: {e}"))
}
fn entries(list: &[(String, Vec<String>)], uuid: &str, words: &str) -> String {
    let mut t = String::new();
    for (name, kernels) in list {
        let Some(k) = kernels.first() else { continue };
        t += &format!("menuentry '{}' --class fable {{\n    search --no-floppy --fs-uuid --set=root {uuid}\n    linux /@undo/{name}/boot/vmlinuz-{k} root=UUID={uuid} rw rootflags=subvol=@undo/{name} {words}\n    initrd /@undo/{name}/boot/initramfs-{k}.img\n}}\n", date(name));
    }
    t
}

/// The old system that runs now becomes the normal one. The one it replaces stays in the list, so this can be undone too.
fn keep(now: &str) -> Res {
    if !now.starts_with("/@undo/") { return Err("This is the normal system already. Choose an older one in the boot menu first.".into()) }
    let (top, name) = (Path::new(TOP), new_name()?);
    let (normal, next, old) = (top.join("@"), top.join("@next"), undo().join(&name));
    if next.exists() { run("btrfs", &["subvolume", "delete", &next.to_string_lossy()])?; }
    run("btrfs", &["subvolume", "snapshot", &top.join(&now[1..]).to_string_lossy(), &next.to_string_lossy()])?;
    settle(&next, "/@")?;
    settle(&normal, &format!("/@undo/{name}"))?;
    // Everything is ready; from here on only two names change.
    fs::rename(&normal, &old).map_err(|e| e.to_string())?;
    if let Err(e) = fs::rename(&next, &normal) { let _ = fs::rename(&old, &normal); return Err(e.to_string()) }
    menu(now)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn knows_its_own_systems() {
        let line = |part: &str, kind: &str| format!("22 1 0:21 / /proc rw - proc proc rw\n29 1 0:25 {part} / rw,noatime shared:1 - {kind} /dev/sda3 rw\n");
        assert_eq!(root(&line("/@", "btrfs")), Some(("/dev/sda3".into(), "/@".into())));
        assert_eq!(root(&line("/@undo/x", "btrfs")).unwrap().1, "/@undo/x");
        assert_eq!((root(&line("/root", "btrfs")), root(&line("/", "ext4"))), (None, None));
    }
    #[test] fn changes_only_the_root_line() {
        let t = "# a\nUUID=a / btrfs rw,subvol=/@ 0 0\nUUID=a /home btrfs rw,subvol=/@home 0 0\n";
        assert_eq!(rename(t, "/@undo/x"), "# a\nUUID=a / btrfs rw,subvol=/@undo/x 0 0\nUUID=a /home btrfs rw,subvol=/@home 0 0\n");
    }
    #[test] fn offers_old_systems() {
        let t = entries(&[("2026-12-31_09-45-10".into(), vec!["linux".into(), "linux-lts".into()]), ("empty".into(), vec![])], "u-1", "quiet splash");
        assert!(t.contains("menuentry '31 December 2026, 09:45'") && t.contains("rootflags=subvol=@undo/2026-12-31_09-45-10 quiet splash") && t.matches("menuentry").count() == 1);
    }
}
