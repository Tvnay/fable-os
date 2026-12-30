//! AUR packages: fetch the build files, show them, then build exactly what was shown, in a sandbox.
use crate::index::{self, Index, Kind};
use crate::ops::{self, Res};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// One set of build files, fixed at the commit the user reviews.
#[derive(Clone, Debug)]
pub struct Item { pub base: String, pub commit: String, pub wanted: Vec<String>, pub maintainer: String }
/// Everything needed for one install, dependencies first.
#[derive(Clone, Debug, Default)]
pub struct Plan { pub items: Vec<Item>, pub repo_deps: Vec<String>, pub warnings: Vec<String>, pub text: String, pub root_scripts: bool }

fn dir(base: &str) -> PathBuf { index::cache().join("aur").join(base) }
fn seen(base: &str) -> PathBuf { index::data().join("aur").join(base) }

fn git(repo: &Path, args: &[&str]) -> Res<String> {
    // The files come from strangers: no hooks, no filters from user config, no symlinks out of the folder.
    let out = Command::new("git").arg("-C").arg(repo).args(["-c", "core.hooksPath=/dev/null", "-c", "core.symlinks=false"]).args(args)
        .env("GIT_TERMINAL_PROMPT", "0").env("GIT_CONFIG_GLOBAL", "/dev/null").output()?;
    if !out.status.success() { return Err(String::from_utf8_lossy(&out.stderr).trim().to_string().into()) }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
fn fetch(base: &str) -> Res<String> {
    let repo = dir(base).join("repo");
    if !repo.join(".git").exists() {
        fs::create_dir_all(&repo)?;
        git(&repo, &["init", "-q"])?;
        git(&repo, &["remote", "add", "origin", &format!("https://aur.archlinux.org/{base}.git")])?;
    }
    git(&repo, &["fetch", "-q", "--no-recurse-submodules", "origin", "master"])?;
    Ok(git(&repo, &["rev-parse", "FETCH_HEAD"])?.trim().into())
}

#[derive(Default, Debug, PartialEq)]
struct Info { names: Vec<String>, deps: Vec<String> }
fn srcinfo(text: &str) -> Info {
    let mut i = Info::default();
    for (k, v) in text.lines().filter_map(|l| l.trim().split_once(" = ")) {
        match k { "pkgname" => i.names.push(v.into()), "depends" | "makedepends" | "depends_x86_64" | "makedepends_x86_64" => i.deps.push(v.into()), _ => {} }
    }
    i
}

/// Look-alike names were used to spread malware: one letter away from a repository package deserves a warning.
fn near(a: &str, b: &str) -> bool {
    if a == b || a.len() < 4 || a.len().abs_diff(b.len()) > 1 { return false }
    let (a, b) = if a.len() <= b.len() { (a.as_bytes(), b.as_bytes()) } else { (b.as_bytes(), a.as_bytes()) };
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    if a.len() == b.len() { a[start + 1..] == b[start + 1..] || (start + 1 < a.len() && a[start] == b[start + 1] && a[start + 1] == b[start] && a[start + 2..] == b[start + 2..]) }
    else { a[start..] == b[start + 1..] }
}

pub fn plan(index: &Index, name: &str, status: &dyn Fn(&str)) -> Res<Plan> {
    let db = ops::pacman()?;
    let mut plan = Plan::default();
    visit(index, &db, name, &mut plan, &mut Vec::new(), status)?;
    plan.repo_deps.sort();
    plan.repo_deps.dedup();
    Ok(plan)
}
fn visit(index: &Index, db: &alpm::Alpm, name: &str, plan: &mut Plan, open: &mut Vec<String>, status: &dyn Fn(&str)) -> Res<()> {
    let (_, s) = index.find(Kind::Aur, name).ok_or_else(|| format!("“{name}” is needed but is in neither the repositories nor the AUR list"))?;
    if !ops::safe(s.id) || !ops::safe(s.base) { return Err(format!("Refusing the odd package name “{}”", s.id).into()) }
    if let Some(i) = plan.items.iter_mut().find(|i| i.base == s.base) {
        if !i.wanted.iter().any(|w| w == s.id) { i.wanted.push(s.id.into()) }
        return Ok(());
    }
    if open.iter().any(|b| b == s.base) { return Err(format!("“{}” depends on itself", s.base).into()) }
    open.push(s.base.into());
    status(&format!("Fetching {} from the AUR…", s.base));
    let commit = fetch(s.base)?;
    let repo = dir(s.base).join("repo");
    let info = srcinfo(&git(&repo, &["show", &format!("{commit}:.SRCINFO")])?);
    if !info.names.iter().any(|n| n == s.id) { return Err(format!("The AUR files of “{}” do not contain “{}”", s.base, s.id).into()) }
    for dep in &info.deps {
        if db.localdb().pkgs().find_satisfier(dep.as_str()).is_some() { continue }
        if let Some(p) = db.syncdbs().find_satisfier(dep.as_str()) { plan.repo_deps.push(p.name().into()); continue }
        let bare = dep.split(['<', '>', '=', ':']).next().unwrap_or(dep);
        if !info.names.iter().any(|n| n == bare) { visit(index, db, bare, plan, open, status)? }
    }
    open.pop();
    review(db, &s, &commit, &repo, plan)?;
    plan.items.push(Item { base: s.base.into(), commit, wanted: vec![s.id.into()], maintainer: s.origin.into() });
    Ok(())
}

fn review(db: &alpm::Alpm, s: &index::Source, commit: &str, repo: &Path, plan: &mut Plan) -> Res<()> {
    let days = |t: u64| index::now().saturating_sub(t) / 86400;
    let mut warn = |w: String| plan.warnings.push(format!("{}: {w}", s.base));
    let before = fs::read_to_string(seen(s.base)).ok();
    let (old_maintainer, old_commit) = before.as_deref().and_then(|t| t.split_once('\n')).unwrap_or(("", ""));
    if s.origin.is_empty() { warn("nobody maintains this package".into()) }
    if before.is_some() && old_maintainer != s.origin { warn(format!("the maintainer changed from “{old_maintainer}” to “{}” since you installed it", s.origin)) }
    if days(s.first) < 30 { warn(format!("new to the AUR, added {} days ago", days(s.first))) }
    if days(s.modified) < 3 { warn("changed in the last 3 days, so few people have looked at it".into()) }
    if s.votes < 5 { warn(format!("only {} votes", s.votes)) }
    if s.outdated { warn("marked as out of date".into()) }
    if let Some(p) = db.syncdbs().iter().flat_map(|r| r.pkgs()).find(|p| near(s.id, p.name())) { warn(format!("the name is very close to “{}” from the Arch repositories. Make sure you want this one", p.name())) }

    let known = !old_commit.is_empty() && git(repo, &["cat-file", "-e", old_commit.trim()]).is_ok();
    if known {
        let diff = git(repo, &["diff", "--no-ext-diff", "--no-textconv", old_commit.trim(), commit])?;
        plan.text += &format!("━━━ {} · what changed since you last installed it ━━━\n{}\n\n", s.base, if diff.trim().is_empty() { "Nothing" } else { &diff });
    }
    for file in git(repo, &["ls-tree", "-r", "--name-only", commit])?.lines() {
        if file.ends_with(".install") { plan.root_scripts = true }
        if known || matches!(file, ".SRCINFO" | ".gitignore" | "LICENSE") { continue }
        let body = git(repo, &["show", &format!("{commit}:{file}")])?;
        let body = if body.contains('\0') { "(not a text file)".into() } else if body.len() > 40_000 { format!("{}\n(cut here: the file is {} kB)", body.chars().take(40_000).collect::<String>(), body.len() / 1000) } else { body };
        plan.text += &format!("━━━ {} · {file} ━━━\n{body}\n\n", s.base);
    }
    // install= can also be set from inside the build file.
    if git(repo, &["show", &format!("{commit}:PKGBUILD")])?.lines().any(sets_install) { plan.root_scripts = true }
    plan.text = visible(&plan.text);
    Ok(())
}

/// Shows characters that would make the code on screen differ from the code that runs.
fn visible(text: &str) -> String {
    text.chars().map(|c| match c { '\n' | '\t' => c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}' => '\u{FFFD}', c if c.is_control() => '\u{FFFD}', c => c }).collect()
}
fn sets_install(line: &str) -> bool {
    line.trim().strip_prefix("install=").is_some_and(|v| !v.trim_matches(['"', '\'']).is_empty())
}

/// Builds see the system read-only and an empty home. They keep the network, because most builds download their sources.
fn sandbox(build: &Path, out: &Path, home: &Path) -> Vec<String> {
    let p = |p: &Path| p.display().to_string();
    let mut a: Vec<String> = ["--unshare-all", "--share-net", "--die-with-parent", "--new-session", "--clearenv",
        "--ro-bind", "/usr", "/usr", "--symlink", "usr/bin", "/bin", "--symlink", "usr/bin", "/sbin", "--symlink", "usr/lib", "/lib", "--symlink", "usr/lib", "/lib64",
        "--ro-bind", "/etc", "/etc", "--ro-bind-try", "/opt", "/opt", "--ro-bind", "/var/lib/pacman", "/var/lib/pacman",
        "--ro-bind-try", "/run/systemd/resolve", "/run/systemd/resolve", "--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"].map(String::from).into();
    a.extend(["--bind".into(), p(build), "/build".into(), "--bind".into(), p(out), "/out".into(), "--bind".into(), p(home), "/home/build".into()]);
    for (k, v) in [("HOME", "/home/build"), ("USER", "build"), ("LOGNAME", "build"), ("PATH", "/usr/local/bin:/usr/bin:/usr/bin/core_perl"), ("LANG", "C.UTF-8"), ("PKGDEST", "/out"), ("TERM", "dumb")] {
        a.extend(["--setenv".into(), k.into(), v.into()]);
    }
    a.extend(["--chdir".into(), "/build".into()]);
    a
}

pub fn install(plan: &Plan, target: &str, line: &dyn Fn(&str)) -> Res<()> {
    if !plan.repo_deps.is_empty() {
        line("Installing what the build needs…");
        let mut args = vec!["pacman", "-S", "--needed", "--asdeps", "--noconfirm", "--noprogressbar", "--"];
        args.extend(plan.repo_deps.iter().filter(|d| ops::safe(d)).map(|s| s.as_str()));
        ops::run("pkexec", &args, line)?;
    }
    for item in &plan.items {
        let root = dir(&item.base);
        let (repo, build, out, home) = (root.join("repo"), root.join("build"), root.join("out"), root.join("home"));
        for d in [&build, &out] {
            let _ = fs::remove_dir_all(d);
            fs::create_dir_all(d)?;
        }
        fs::create_dir_all(home.join(".gnupg"))?;
        fs::write(home.join(".gnupg/gpg.conf"), "auto-key-retrieve\nkeyserver hkps://keyserver.ubuntu.com\n")?;
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(home.join(".gnupg"), fs::Permissions::from_mode(0o700))?;
        // The build gets a copy without .git: a hostile build could leave commands in there for our next git call.
        git(&repo, &["--work-tree", &build.display().to_string(), "checkout", "-q", "--force", &item.commit, "--", "."])?;
        line(&format!("Building {} in the sandbox…", item.base));
        let mut args = sandbox(&build, &out, &home);
        args.extend(["makepkg", "--force", "--noconfirm", "--nocheck", "--noprogressbar"].map(String::from));
        ops::run("bwrap", &args.iter().map(|s| s.as_str()).collect::<Vec<_>>(), line)?;

        let mut files = Vec::new();
        for f in fs::read_dir(&out)?.flatten().filter(|f| f.file_type().is_ok_and(|t| t.is_file())) {
            let path = f.path().display().to_string();
            let info = Command::new("pacman").args(["-Qp", "--", &path]).env("LC_ALL", "C.UTF-8").output()?;
            let text = String::from_utf8_lossy(&info.stdout).into_owned();
            // Only what was asked for: a build must not slip in a package with another name.
            if item.wanted.iter().any(|w| Some(w.as_str()) == text.split_whitespace().next()) {
                // The build file can hide this from the review, the finished package cannot.
                let script = Command::new("bsdtar").args(["-tqf", &path, ".INSTALL"]).output()?.status.success();
                if script && !plan.root_scripts { return Err(format!("{} contains an install script that the review did not show. It was not installed", item.base).into()) }
                files.push(path)
            }
        }
        if files.len() < item.wanted.len() { return Err(format!("{} did not produce the expected package", item.base).into()) }
        let mut args = vec!["pacman", "-U", "--noconfirm", "--noprogressbar"];
        if !item.wanted.iter().any(|w| w == target) { args.push("--asdeps") }
        args.push("--");
        args.extend(files.iter().map(|s| s.as_str()));
        ops::run("pkexec", &args, line)?;
        fs::create_dir_all(seen("x").parent().unwrap())?;
        fs::write(seen(&item.base), format!("{}\n{}", item.maintainer, item.commit))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn reads_srcinfo() {
        let i = srcinfo("pkgbase = a\n\tmakedepends = git\n\tdepends = glibc>=2\n\toptdepends = x: y\n\npkgname = a\n\npkgname = a-doc\n");
        assert_eq!(i, Info { names: vec!["a".into(), "a-doc".into()], deps: vec!["git".into(), "glibc>=2".into()] });
    }
    #[test] fn shows_hidden_characters() { assert_eq!(visible("a\u{202E}b\r\u{200B}\n"), "a\u{FFFD}b\u{FFFD}\u{FFFD}\n"); }
    #[test] fn sees_install_scripts() {
        assert!(sets_install("  install=x.install") && sets_install("install='$pkgname.install'"));
        assert!(!sets_install("install=") && !sets_install("install=\"\"") && !sets_install("install -Dm755 a b"));
    }
    #[test] fn spots_lookalikes() {
        for (a, b) in [("firefix", "firefox"), ("chromum", "chromium"), ("discrod", "discord"), ("steamm", "steam")] { assert!(near(a, b), "{a} {b}") }
        for (a, b) in [("firefox", "firefox"), ("vlc", "vlx"), ("spotify", "steam"), ("yay-bin", "paru")] { assert!(!near(a, b), "{a} {b}") }
    }
    /// The promise the review screen makes: a build cannot read the user's files or change the system.
    #[test] fn sandbox_hides_home_and_protects_the_system() {
        let t = std::env::temp_dir().join(format!("fable-sandbox-{}", std::process::id()));
        let home = std::env::var("HOME").unwrap();
        for d in ["b", "o", "h"] { fs::create_dir_all(t.join(d)).unwrap() }
        let sh = format!("ls -A '{home}' && echo LEAK-home; ls /run/user && echo LEAK-run; touch /usr/x && echo LEAK-usr; [ -n \"$DBUS_SESSION_BUS_ADDRESS$SSH_AUTH_SOCK\" ] && echo LEAK-env; ps -e | grep -c . ; echo done > /out/ok");
        let mut args = sandbox(&t.join("b"), &t.join("o"), &t.join("h"));
        args.extend(["sh".into(), "-c".into(), sh]);
        let out = std::cell::RefCell::new(String::new());
        ops::run("bwrap", &args.iter().map(|s| s.as_str()).collect::<Vec<_>>(), &|l| { out.borrow_mut().push_str(l); out.borrow_mut().push('\n') }).unwrap();
        let ok = t.join("o/ok").exists();
        fs::remove_dir_all(&t).unwrap();
        assert!(ok && !out.borrow().contains("LEAK"), "{}", out.borrow());
    }
}
