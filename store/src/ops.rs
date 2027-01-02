//! Everything that asks or changes the system. The store itself never runs as root: pkexec shows the exact command and asks for the password.
use crate::index::{Index, Kind};
use std::collections::HashMap;
use std::io::{BufReader, Read};
use std::process::{Command, Stdio};

pub type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Read-only view of pacman's databases, with the repositories in pacman.conf's order.
pub fn pacman() -> Res<alpm::Alpm> {
    let db = alpm::Alpm::new("/", "/var/lib/pacman")?;
    let out = Command::new("pacman-conf").arg("--repo-list").output()?;
    for repo in String::from_utf8_lossy(&out.stdout).lines() { db.register_syncdb(repo, alpm::SigLevel::NONE)?; }
    Ok(db)
}

/// Installed package or Flatpak id -> version.
pub fn installed() -> HashMap<String, String> {
    let mut all = HashMap::new();
    if let Ok(db) = pacman() { for p in db.localdb().pkgs() { all.insert(p.name().into(), p.version().to_string()); } }
    let user = std::env::var("HOME").map(|h| h + "/.local/share/flatpak/app").unwrap_or_default();
    for dir in ["/var/lib/flatpak/app", &user] {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() { all.insert(e.file_name().to_string_lossy().into(), String::new()); }
    }
    all.extend(crate::images::installed());
    all
}

/// What starts an installed app. Of several launchers in one package the one with the shortest name, which is the app itself.
pub fn launcher(kind: Kind, id: &str) -> Option<String> {
    let read = |f: &str| std::fs::read_to_string(f).unwrap_or_default();
    if kind == Kind::Flat {
        let home = std::env::var("HOME").unwrap_or_default();
        return main_launcher(["/var/lib/flatpak".into(), home + "/.local/share/flatpak"].map(|d| format!("{d}/exports/share/applications/{id}.desktop")), read);
    }
    let db = pacman().ok()?;
    let files = db.localdb().pkg(id).ok()?.files().files().iter().map(|f| format!("/{}", String::from_utf8_lossy(f.name()))).collect::<Vec<_>>();
    main_launcher(files, read)
}
pub fn open(kind: Kind, id: &str) -> Res<std::process::Child> {
    let file = launcher(kind, id).ok_or("It has no window of its own")?;
    Ok(Command::new("gio").args(["launch", &file]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?)
}
fn main_launcher(files: impl IntoIterator<Item = String>, read: impl Fn(&str) -> String) -> Option<String> {
    let shown = |f: &String| { let t = read(f); t.lines().any(|l| l.starts_with("Exec=")) && !t.lines().any(|l| l == "NoDisplay=true" || l == "Hidden=true") };
    files.into_iter().filter(|f| f.contains("/share/applications/") && f.ends_with(".desktop") && shown(f)).min_by_key(String::len)
}

/// pacman's own rule for names, plus nothing that could be read as an option.
pub fn safe(name: &str) -> bool {
    !name.is_empty() && !name.starts_with(['-', '.']) && name.chars().all(|c| c.is_ascii_alphanumeric() || "@._+-".contains(c))
}
fn checked(name: &str) -> Res<&str> { if safe(name) { Ok(name) } else { Err(format!("Refusing the odd package name “{name}”").into()) } }

/// Runs a command and hands over each line of its output as it appears.
pub fn run(program: &str, args: &[&str], line: &dyn Fn(&str)) -> Res<()> {
    let mut child = Command::new("sh").args(["-c", "exec \"$@\" 2>&1", "sh", program]).args(args).env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::null()).stdout(Stdio::piped()).spawn()?;
    let (mut text, mut last) = (Vec::new(), String::new());
    for b in BufReader::new(child.stdout.take().unwrap()).bytes() {
        match b? {
            b'\n' | b'\r' => {
                let s = String::from_utf8_lossy(&text).trim_end().to_string();
                if !s.is_empty() { line(&s); last = s }
                text.clear();
            }
            b => text.push(b),
        }
    }
    let status = child.wait()?;
    match (status.success(), program, status.code()) {
        (true, ..) => Ok(()),
        (_, "pkexec", Some(126)) => Err("Cancelled: no password was given.".into()),
        _ if last.contains("db.lck") || last.contains("unable to lock") => Err("Another package tool is running. Try again when it has finished.".into()),
        _ if last.is_empty() => Err(format!("{program} failed").into()),
        _ => Err(last.into()),
    }
}

pub fn install(kind: Kind, id: &str, line: &dyn Fn(&str)) -> Res<()> {
    let id = checked(id)?;
    match kind {
        Kind::Repo => run("pkexec", &["pacman", "-S", "--needed", "--noconfirm", "--noprogressbar", "--", id], line)
            // An old package list points at files the mirrors no longer have. Updating only one package would break others.
            .map_err(|e| if e.to_string().contains("failed to retrieve") || e.to_string().contains("failed to commit") { format!("{e}\nYour package list may be out of date. Use Updates first, then try again.").into() } else { e }),
        Kind::Flat => run("flatpak", &["install", "-y", "--noninteractive", "flathub", id], line),
        Kind::Aur | Kind::Image => Err("This needs a review first".into()),
    }
}

/// What removing a package takes with it.
pub fn removal(kind: Kind, id: &str) -> Res<Vec<String>> {
    if kind == Kind::Image { return Ok(vec![id.into()]) }
    let id = checked(id)?;
    if kind == Kind::Flat { return Ok(vec![id.into()]) }
    let out = Command::new("pacman").args(["-Rsp", "--print-format", "%n", "--", id]).env("LC_ALL", "C.UTF-8").output()?;
    if !out.status.success() { return Err(String::from_utf8_lossy(&out.stderr).trim().to_string().into()) }
    Ok(String::from_utf8_lossy(&out.stdout).lines().map(String::from).collect())
}
pub fn remove(kind: Kind, id: &str, line: &dyn Fn(&str)) -> Res<()> {
    if kind == Kind::Image { return crate::images::remove(id.as_ref()) }
    let id = checked(id)?;
    match kind {
        Kind::Flat => run("flatpak", &["uninstall", "-y", "--noninteractive", id], line),
        _ => run("pkexec", &["pacman", "-Rs", "--noconfirm", "--noprogressbar", "--", id], line),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Update { pub kind: Kind, pub id: String, pub old: String, pub new: String }

/// Looks for updates without touching the system's own package list.
pub fn updates(index: &Index) -> (Vec<Update>, Vec<String>) {
    let (mut all, mut problems) = (Vec::new(), Vec::new());
    match Command::new("checkupdates").arg("--nocolor").output() {
        Ok(o) if matches!(o.status.code(), Some(0 | 2)) => all.extend(String::from_utf8_lossy(&o.stdout).lines().filter_map(repo_update)),
        Ok(o) => problems.push(format!("System packages: {}", String::from_utf8_lossy(&o.stderr).trim().trim_start_matches("==> ERROR: "))),
        Err(_) => problems.push("System packages: install pacman-contrib to check for updates".into()),
    }
    if let Ok(o) = Command::new("flatpak").args(["remote-ls", "--updates", "--columns=application,version"]).output() {
        if !o.status.success() { problems.push("Could not reach Flathub".into()) }
        all.extend(String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| {
            let mut f = l.split('\t');
            Some(Update { kind: Kind::Flat, id: f.next().filter(|i| safe(i))?.into(), old: String::new(), new: f.next().unwrap_or("").into() })
        }));
    }
    if let Ok(db) = pacman() {
        for p in db.localdb().pkgs() {
            if db.syncdbs().iter().any(|r| r.pkg(p.name()).is_ok()) { continue }
            if let Some((_, s)) = index.find(Kind::Aur, p.name()) {
                if alpm::vercmp(s.version, p.version().as_str()).is_gt() { all.push(Update { kind: Kind::Aur, id: p.name().into(), old: p.version().to_string(), new: s.version.into() }) }
            }
        }
    }
    (all, problems)
}
fn repo_update(l: &str) -> Option<Update> {
    let f: Vec<&str> = l.split_whitespace().collect();
    (f.len() == 4 && f[2] == "->").then(|| Update { kind: Kind::Repo, id: f[0].into(), old: f[1].into(), new: f[3].into() })
}

/// System packages always update together: half an update breaks Arch.
pub fn update_all(flat: bool, line: &dyn Fn(&str)) -> Res<()> {
    run("pkexec", &["pacman", "-Syu", "--noconfirm", "--noprogressbar"], line)?;
    if flat { run("flatpak", &["update", "-y", "--noninteractive"], line)? }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn finds_what_starts_an_app() {
        let files = ["/usr/bin/x", "/usr/share/applications/office-startcenter.desktop", "/usr/share/applications/hide.desktop", "/usr/share/applications/office.desktop"].map(String::from);
        let read = |f: &str| if f.contains("hide") { "Exec=x\nNoDisplay=true" } else { "Exec=x" }.to_string();
        assert_eq!(main_launcher(files, read).as_deref(), Some("/usr/share/applications/office.desktop"));
        assert_eq!(main_launcher(["/usr/lib/libx.so".into()], read), None);
    }
    #[test] fn only_plain_names() {
        for good in ["vlc", "gtk+", "lib32-glibc", "org.videolan.VLC", "r-cran_x@1"] { assert!(safe(good), "{good}") }
        for bad in ["", "-Syu", "--config=/tmp/x", ".hidden", "a b", "a;b", "a/b", "$(x)", "a\n"] { assert!(!safe(bad), "{bad}") }
    }
    #[test] fn odd_names_never_reach_a_command() { assert!(install(Kind::Repo, "--overwrite=*", &|_| panic!()).is_err()); assert!(remove(Kind::Aur, "-Rdd", &|_| panic!()).is_err()); }
    #[test] fn reads_update_lines() {
        assert_eq!(repo_update("vlc 1-1 -> 2-1").unwrap().new, "2-1"); assert!(repo_update(":: something else").is_none());
    }
    #[test] fn reports_the_last_line_on_failure() {
        assert_eq!(run("sh", &["-c", "echo one; echo two >&2; exit 3"], &|_| ()).unwrap_err().to_string(), "two");
    }
    #[test] fn version_order() { assert!(alpm::vercmp("1:1.0-1", "2.0-1").is_gt()); assert!(alpm::vercmp("1.0rc1-1", "1.0-1").is_lt()); }
}
