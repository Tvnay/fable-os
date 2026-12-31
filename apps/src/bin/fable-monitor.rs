#[path = "../kit.rs"]
#[macro_use]
mod kit;
window!("monitor");
use slint::{ComponentHandle, Model, VecModel};
use std::{cell::RefCell, collections::{HashMap, VecDeque}, fs, os::unix::fs::MetadataExt, rc::Rc, time::{Duration, Instant}};

/// One running program. `born` tells it from a later one with the same number.
#[derive(Clone, Debug, PartialEq)]
struct Task { pid: i32, born: u64, name: String, uid: u32, ticks: u64, mem: u64, cpu: f32 }

/// Name, ticks used and start time from /proc/<pid>/stat. The name may hold spaces and brackets.
fn read_stat(t: &str) -> Option<(String, u64, u64)> {
    let (a, b) = (t.find('(')?, t.rfind(')')?);
    let f: Vec<&str> = t.get(b + 2..)?.split(' ').collect();
    Some((t.get(a + 1..b)?.into(), f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?, f.get(19)?.parse().ok()?))
}
/// Busy and all ticks from the first line of /proc/stat.
fn read_cpu(t: &str) -> (u64, u64) {
    let n: Vec<u64> = t.lines().next().unwrap_or("").split_whitespace().skip(1).take(8).filter_map(|n| n.parse().ok()).collect();
    let all: u64 = n.iter().sum();
    (all - n.get(3).unwrap_or(&0) - n.get(4).unwrap_or(&0), all)
}
/// Bytes in and out of every real network card.
fn read_net(t: &str) -> (u64, u64) {
    t.lines().filter_map(|l| l.split_once(':')).filter(|(n, _)| !["lo", "docker", "veth", "br-", "virbr", "tun", "wg"].iter().any(|x| n.trim().starts_with(x))).fold((0, 0), |a, (_, v)| { let n: Vec<u64> = v.split_whitespace().map(|n| n.parse().unwrap_or(0)).collect(); (a.0 + n.first().unwrap_or(&0), a.1 + n.get(8).unwrap_or(&0)) })
}
fn field(t: &str, k: &str) -> u64 { t.lines().find_map(|l| l.strip_prefix(k)).and_then(|l| l.split_whitespace().next()?.parse().ok()).unwrap_or(0) }

fn tasks() -> Vec<Task> {
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64;
    fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|e| {
        let pid: i32 = e.file_name().to_str()?.parse().ok()?;
        let at = |f: &str| fs::read_to_string(format!("/proc/{pid}/{f}")).ok();
        let (name, ticks, born) = read_stat(&at("stat")?)?;
        let statm = at("statm")?;
        let mut m = statm.split(' ').skip(1).map(|n| n.parse::<u64>().unwrap_or(0));
        // What it does not share with others.
        let mem = m.next()?.saturating_sub(m.next()?) * page;
        // The kernel's own threads have none.
        if mem == 0 { return None }
        // The kernel cuts names after 15 letters; the whole one is the program's file name.
        let full = at("cmdline").and_then(|c| Some(c.split('\0').next()?.split(' ').next()?.rsplit('/').next()?.to_owned())).filter(|f| name.len() == 15 && f.starts_with(&name)).unwrap_or(name);
        Some(Task { pid, born, name: full, uid: e.metadata().ok()?.uid(), ticks, mem, cpu: 0. })
    }).collect()
}

struct State { cpu: (u64, u64), net: (u64, u64), at: Instant, tasks: Vec<Task>, shown: Vec<usize>, picked: Option<(i32, u64)>, find: String, sort: i32, users: HashMap<u32, String>, lines: [VecDeque<f32>; 4], net_top: f32 }
/// Two minutes.
const LONG: usize = 60;

impl State {
    fn look(&mut self) -> Vec<Meter> {
        let cpu = read_cpu(&fs::read_to_string("/proc/stat").unwrap_or_default());
        let net = read_net(&fs::read_to_string("/proc/net/dev").unwrap_or_default());
        let all = (cpu.1.saturating_sub(self.cpu.1)).max(1) as f32;
        let busy = cpu.0.saturating_sub(self.cpu.0) as f32 / all;
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f32;
        let old: HashMap<(i32, u64), u64> = self.tasks.iter().map(|t| ((t.pid, t.born), t.ticks)).collect();
        self.tasks = tasks();
        for t in &mut self.tasks { t.cpu = old.get(&(t.pid, t.born)).map_or(0., |o| t.ticks.saturating_sub(*o) as f32 / all * 100.) }
        let secs = self.at.elapsed().as_secs_f32().max(0.1);
        let (down, up) = ((net.0.saturating_sub(self.net.0)) as f32 / secs, (net.1.saturating_sub(self.net.1)) as f32 / secs);
        (self.cpu, self.net, self.at) = (cpu, net, Instant::now());
        self.net_top = self.net_top.max(down + up);
        let mem = fs::read_to_string("/proc/meminfo").unwrap_or_default();
        let (total, free) = (field(&mem, "MemTotal:") * 1024, field(&mem, "MemAvailable:") * 1024);
        let swap = (field(&mem, "SwapTotal:") - field(&mem, "SwapFree:").min(field(&mem, "SwapTotal:"))) * 1024;
        let mut d = unsafe { std::mem::zeroed::<libc::statvfs>() };
        unsafe { libc::statvfs(c"/home".as_ptr(), &mut d) };
        let (room, left) = (d.f_blocks * d.f_frsize, d.f_bavail * d.f_frsize);
        let part = |used: u64, all: u64| if all == 0 { 0. } else { used as f32 / all as f32 };
        let m = [
            ("Processor", format!("{:.0}%", busy * 100.), format!("{cores} cores"), busy),
            ("Memory", kit::size(total - free), format!("of {}{}", kit::size(total), if swap > 100_000_000 { format!(", {} set aside", kit::size(swap)) } else { String::new() }), part(total - free, total)),
            ("Disk", format!("{} free", kit::size(left)), format!("of {}", kit::size(room)), part(room - left, room)),
            ("Network", format!("{}/s", kit::size(down as u64)), format!("{}/s sent", kit::size(up as u64)), (down + up) / self.net_top.max(100_000.)),
        ];
        m.into_iter().enumerate().map(|(i, (name, value, sub, v))| {
            let l = &mut self.lines[i];
            l.push_back(v.clamp(0., 1.));
            if l.len() > LONG { l.pop_front(); }
            Meter { name: name.into(), value: value.into(), sub: sub.into(), line: Rc::new(VecModel::from_iter(l.iter().copied())).into() }
        }).collect()
    }
    fn list(&mut self) -> (Vec<Proc>, i32) {
        let find = self.find.to_lowercase();
        let mut s: Vec<usize> = (0..self.tasks.len()).filter(|i| self.tasks[*i].name.to_lowercase().contains(&find)).collect();
        s.sort_by(|a, b| { let (a, b) = (&self.tasks[*a], &self.tasks[*b]); match self.sort { 0 => a.name.to_lowercase().cmp(&b.name.to_lowercase()), 1 => b.cpu.total_cmp(&a.cpu).then(b.mem.cmp(&a.mem)), _ => b.mem.cmp(&a.mem) } });
        self.shown = s;
        let at = self.shown.iter().position(|i| Some((self.tasks[*i].pid, self.tasks[*i].born)) == self.picked);
        (self.shown.iter().map(|i| { let t = &self.tasks[*i]; Proc { name: t.name.as_str().into(), who: self.users.get(&t.uid).cloned().unwrap_or(t.uid.to_string()).into(), pid: t.pid.to_string().into(), cpu: format!("{:.1}%", t.cpu).into(), mem: kit::size(t.mem).into() } }).collect(), at.map_or(-1, |i| i as i32))
    }
}

/// Ends exactly this program, not another one that got its number meanwhile.
fn end(pid: i32, born: u64, force: bool) -> Result<(), String> {
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) } as i32;
    let same = fs::read_to_string(format!("/proc/{pid}/stat")).ok().and_then(|t| read_stat(&t)).is_some_and(|s| s.2 == born);
    if fd < 0 || !same { if fd >= 0 { unsafe { libc::close(fd) }; } return Ok(()) }
    let r = unsafe { libc::syscall(libc::SYS_pidfd_send_signal, fd, if force { libc::SIGKILL } else { libc::SIGTERM }, 0, 0) };
    let e = std::io::Error::last_os_error();
    unsafe { libc::close(fd) };
    if r == 0 || e.raw_os_error() == Some(libc::ESRCH) { Ok(()) } else if e.raw_os_error() == Some(libc::EPERM) { Err("This belongs to the system or to somebody else, so it stays.".into()) } else { Err(e.to_string()) }
}

fn main() -> Result<(), slint::PlatformError> {
    let ui = App::new()?;
    slint::set_xdg_app_id("fable-monitor")?;
    colours(&ui);
    let users = fs::read_to_string("/etc/passwd").unwrap_or_default().lines().filter_map(|l| { let p: Vec<&str> = l.split(':').collect(); Some((p.get(2)?.parse().ok()?, p[0].to_owned())) }).collect();
    let s = Rc::new(RefCell::new(State { cpu: (0, 0), net: read_net(&fs::read_to_string("/proc/net/dev").unwrap_or_default()), at: Instant::now(), tasks: vec![], shown: vec![], picked: None, find: String::new(), sort: 2, users, lines: Default::default(), net_top: 0. }));
    let rows = Rc::new(VecModel::<Proc>::default());
    ui.set_procs(rows.clone().into());
    let show = { let (w, s) = (ui.as_weak(), s.clone()); move || {
        let Some(ui) = w.upgrade() else { return };
        let (l, at) = s.borrow_mut().list();
        // Only what changed, so the list does not jump.
        if l.len() == rows.row_count() { for (i, r) in l.into_iter().enumerate() { if rows.row_data(i).as_ref() != Some(&r) { rows.set_row_data(i, r) } } } else { rows.set_vec(l) }
        ui.set_picked(at);
        ui.set_sort(s.borrow().sort);
    } };
    let look = { let (w, s, show) = (ui.as_weak(), s.clone(), show.clone()); move || { let m = s.borrow_mut().look(); if let Some(ui) = w.upgrade() { ui.set_meters(Rc::new(VecModel::from(m)).into()) } show() } };
    look();
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_secs(2), look);
    ui.on_pick({ let (s, show) = (s.clone(), show.clone()); move |i| { { let mut s = s.borrow_mut(); if let Some(k) = s.shown.get(i.max(0) as usize).copied() { s.picked = Some((s.tasks[k].pid, s.tasks[k].born)) } } show() } });
    ui.on_order({ let (s, show) = (s.clone(), show.clone()); move |i| { s.borrow_mut().sort = i; show() } });
    ui.on_search({ let (s, show) = (s.clone(), show.clone()); move |t| { s.borrow_mut().find = t.into(); show() } });
    ui.on_ask_end({ let (w, s) = (ui.as_weak(), s.clone()); move || { let s = s.borrow(); if let (Some(ui), Some(t)) = (w.upgrade(), s.tasks.iter().find(|t| Some((t.pid, t.born)) == s.picked)) { ui.set_asking(t.name.as_str().into()) } } });
    ui.on_end({ let w = ui.as_weak(); move |force| if let (Some(ui), Some((pid, born))) = (w.upgrade(), s.borrow().picked) { ui.set_said(end(pid, born, force).err().unwrap_or_default().into()) } });
    ui.run()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn reads_the_kernel() {
        assert_eq!(read_stat("7 (a (b) c) S 1 7 7 0 -1 4194560 1 0 0 0 30 12 0 0 20 0 1 0 555 1 1"), Some(("a (b) c".into(), 42, 555)));
        assert_eq!(read_cpu("cpu  10 0 5 80 5 0 0 0 0 0\ncpu0 1"), (15, 100));
        assert_eq!(read_net("Inter-|\n face |\n    lo: 9 0 0 0 0 0 0 0 9 0\n wlan0: 100 1 0 0 0 0 0 0 50 1\n"), (100, 50));
        let me = tasks().into_iter().find(|t| t.pid == std::process::id() as i32).unwrap();
        assert!(me.mem > 0 && me.uid == unsafe { libc::getuid() } && me.name.starts_with("fable_monitor"));
    }
    #[test] fn ends_only_the_right_one() {
        let mut c = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        let pid = c.id() as i32;
        let born = read_stat(&fs::read_to_string(format!("/proc/{pid}/stat")).unwrap()).unwrap().2;
        end(pid, born + 1, true).unwrap();
        assert!(c.try_wait().unwrap().is_none());
        end(pid, born, false).unwrap();
        assert!(!c.wait().unwrap().success());
        if unsafe { libc::getuid() } != 0 { assert!(end(1, read_stat(&fs::read_to_string("/proc/1/stat").unwrap()).unwrap().2, false).is_err()) }
    }
}
