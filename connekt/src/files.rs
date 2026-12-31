//! Files in both directions. Each goes through its own encrypted connection: whoever sends opens a port, the other one fetches.
use crate::{desk, hub::hub, net, packet::{Packet, file_name, now}, tls::{Stream, other}};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs::{self, File, FileTimes, OpenOptions},
    io::{self, Read, Write},
    net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream},
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}, mpsc::{self, RecvTimeoutError, Sender}},
    thread, time::{Duration, Instant, UNIX_EPOCH},
};

const PIECE: usize = 256 * 1024;

pub fn fetch(id: &str, ip: IpAddr, port: u16) -> io::Result<Stream> {
    let pinned = hub().pinned(id).ok_or_else(|| other("not paired"))?;
    Stream::open(&hub().keys, TcpStream::connect_timeout(&SocketAddr::new(ip, port), Duration::from_secs(10))?, false, Some(&pinned))
}

/// Copies exactly `size` bytes and tells how far it is.
fn copy(from: &mut impl Read, to: &mut impl Write, size: u64, stop: &AtomicBool, mut far: impl FnMut(u64)) -> io::Result<()> {
    let (mut b, mut done) = (vec![0; PIECE], 0);
    while done < size {
        if stop.load(Ordering::Relaxed) {
            return Err(other("stopped"));
        }
        let want = PIECE.min((size - done).try_into().unwrap_or(PIECE));
        match from.read(&mut b[..want]) {
            Ok(0) => return Err(other("it ended too early")),
            Ok(n) => {
                to.write_all(&b[..n])?;
                done += n as u64;
                far(done);
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// A new file that replaces nothing: "a.txt", then "a (2).txt".
fn fresh(dir: &Path, name: &str) -> io::Result<(File, PathBuf)> {
    let (stem, end) = name.rsplit_once('.').filter(|(s, _)| !s.is_empty()).map_or((name, String::new()), |(s, e)| (s, format!(".{e}")));
    for n in 1..10_000 {
        let at = dir.join(if n == 1 { name.into() } else { format!("{stem} ({n}){end}") });
        match OpenOptions::new().write(true).create_new(true).open(&at) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            r => return r.map(|f| (f, at)),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

pub fn downloads() -> PathBuf {
    let said = Command::new("xdg-user-dir").arg("DOWNLOAD").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned()).unwrap_or_default();
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    // It answers with the home folder when it does not know.
    if said.starts_with('/') && home != *said { said.into() } else { home.join("Downloads") }
}

/// Says how far a file is, a few times a second.
fn progress(id: &str, what: String, size: u64) -> impl FnMut(u64) {
    let (id, mut last) = (id.to_owned(), Instant::now());
    move |done| {
        if last.elapsed() > Duration::from_millis(250) {
            last = Instant::now();
            hub().say(&id, format!("{what}, {} %", done * 100 / size.max(1)));
        }
    }
}

fn begin(id: &str) -> Arc<AtomicBool> {
    let stop = Arc::<AtomicBool>::default();
    if let Some(d) = hub().devices().get_mut(id) {
        (d.stop, d.sending) = (stop.clone(), true);
    }
    stop
}

fn end(id: &str, words: String) {
    if let Some(d) = hub().devices().get_mut(id) {
        d.sending = false;
    }
    hub().say(id, words);
}

fn save(id: &str, p: &Packet, ip: IpAddr, stop: &AtomicBool) -> io::Result<PathBuf> {
    let dir = downloads();
    fs::create_dir_all(&dir)?;
    let name = file_name(p.text("filename"));
    let (mut f, at) = fresh(&dir, &name)?;
    let done = match p.load {
        // An empty file comes without a connection.
        None | Some((_, 0)) => Ok(()),
        Some((port, size)) => fetch(id, ip, port).and_then(|mut s| copy(&mut s, &mut f, size, stop, progress(id, format!("Receiving {name}"), size))),
    };
    if let Err(e) = done {
        let _ = fs::remove_file(&at);
        return Err(e);
    }
    if let Some(t) = p.number("lastModified").and_then(|t| u64::try_from(t).ok()).filter(|t| *t > 0).and_then(|t| UNIX_EPOCH.checked_add(Duration::from_millis(t))) {
        let _ = f.set_times(FileTimes::new().set_modified(t));
    }
    Ok(at)
}

/// Takes files one after the other, in the order they were announced: that is how the other side hands them out.
pub fn receive(id: &str, name: &str, p: Packet, ip: IpAddr) {
    static QUEUES: Mutex<Option<HashMap<String, Sender<(Packet, IpAddr)>>>> = Mutex::new(None);
    let mut q = QUEUES.lock().unwrap();
    let queue = q.get_or_insert_default().entry(id.into()).or_insert_with(|| {
        let (tx, rx) = mpsc::channel::<(Packet, IpAddr)>();
        let (id, name) = (id.to_owned(), name.to_owned());
        thread::spawn(move || {
            while let Ok(first) = rx.recv() {
                let stop = begin(&id);
                let (mut next, mut got, mut failed) = (Some(first), vec![], None);
                while let Some((p, ip)) = next.take() {
                    match save(&id, &p, ip, &stop) {
                        Ok(at) => got.push(at),
                        Err(e) => failed = Some(format!("{} was not received: {e}", file_name(p.text("filename")))),
                    }
                    // More of the same bunch follow at once.
                    next = match rx.recv_timeout(Duration::from_millis(700)) {
                        Ok(p) => Some(p),
                        Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => None,
                    };
                }
                let one = got.first().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let what = if got.len() == 1 { one } else { format!("{} files", got.len()) };
                if !got.is_empty() {
                    desk::received(&name, &what, &got);
                }
                if let Some(f) = &failed {
                    desk::tell(&name, "dialog-error", "A file did not arrive", f);
                }
                end(&id, failed.unwrap_or(format!("Received {what}")));
            }
        });
        tx
    });
    let _ = queue.send((p, ip));
}

fn hand_over(l: &TcpListener, id: &str, ip: IpAddr, path: &Path, size: u64, stop: &AtomicBool, far: impl FnMut(u64)) -> io::Result<()> {
    let end = now() + 30_000;
    let s = loop {
        match l.accept() {
            // Nobody else's business.
            Ok((s, from)) if from.ip() == ip => break s,
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(3)),
            Err(e) => return Err(e),
        }
        if stop.load(Ordering::Relaxed) {
            return Err(other("stopped"));
        }
        if now() > end {
            return Err(other("the other device did not fetch it"));
        }
    };
    s.set_nonblocking(false)?;
    let mut s = Stream::open(&hub().keys, s, true, Some(&hub().pinned(id).ok_or_else(|| other("not paired"))?))?;
    // A phone may be slow to write; a minute without a single byte is the end.
    s.sock.set_write_timeout(Some(Duration::from_secs(60)))?;
    copy(&mut File::open(path)?, &mut s, size, stop, far)?;
    s.conn.send_close_notify();
    s.flush()?;
    s.sock.shutdown(Shutdown::Write)?;
    // Closing at once could throw away what is still on the way: waits until the other side has it all, or hangs up.
    s.sock.set_read_timeout(Some(Duration::from_millis(50)))?;
    for _ in 0..1200 {
        let mut left: libc::c_int = 0;
        unsafe { libc::ioctl(s.sock.as_raw_fd(), libc::TIOCOUTQ, &mut left) };
        match s.sock.read(&mut [0; 1024]) {
            Ok(0) => return Ok(()),
            Err(e) if left == 0 && matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => return Ok(()),
            Err(e) if !matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => return Err(e),
            _ => {}
        }
    }
    Err(other("the other device stopped listening"))
}

/// Sends files, each announced by a packet of this kind with these words.
pub fn give(id: &str, kind: &str, files: &[(PathBuf, Value)], stop: &AtomicBool, loud: bool) -> io::Result<()> {
    let link = hub().link(id).ok_or_else(|| other("the device is not here"))?;
    let (l, port) = net::listen(net::PORT + 23)?;
    l.set_nonblocking(true)?;
    let sizes = files.iter().map(|(p, _)| fs::metadata(p).and_then(|m| if m.is_file() { Ok(m.len()) } else { Err(other("folders cannot be sent")) })).collect::<io::Result<Vec<_>>>()?;
    let total: u64 = sizes.iter().sum();
    let announce = |n: usize| {
        let mut body = files[n].1.clone();
        if files.len() > 1 {
            body["numberOfFiles"] = files.len().into();
            body["totalPayloadSize"] = total.into();
        }
        link.send(kind, body, (sizes[n] > 0).then_some((port, sizes[n])));
    };
    announce(0);
    for (n, (path, _)) in files.iter().enumerate() {
        // The next one is known before this one is through, which saves a trip through the air for each file.
        if n + 1 < files.len() {
            announce(n + 1);
        }
        if sizes[n] == 0 {
            continue;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let of = if files.len() > 1 { format!(" ({} of {})", n + 1, files.len()) } else { String::new() };
        let mut tell = progress(id, format!("Sending {name}{of}"), sizes[n]);
        hand_over(&l, id, link.ip, path, sizes[n], stop, |done| if loud { tell(done) })?;
    }
    Ok(())
}

pub fn send(id: &str, paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    let id = id.to_owned();
    thread::spawn(move || {
        let time = |t: io::Result<std::time::SystemTime>| t.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64);
        let files: Vec<_> = paths.into_iter().map(|p| {
            let changed = time(fs::metadata(&p).and_then(|m| m.modified()));
            let body = json!({ "filename": p.file_name().unwrap_or_default().to_string_lossy(), "lastModified": changed, "creationTime": changed, "open": false });
            (p, body)
        }).collect();
        let stop = begin(&id);
        hub().say(&id, "Sending …");
        let what = if files.len() == 1 { files[0].1["filename"].as_str().unwrap_or("").to_owned() } else { format!("{} files", files.len()) };
        end(&id, match give(&id, "share.request", &files, &stop, true) {
            Ok(()) => format!("Sent {what}"),
            Err(e) => format!("{what}: {e}"),
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_nothing_and_notices_a_cut() {
        let dir = std::env::temp_dir().join(format!("fab-connekt-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let names: Vec<_> = ["a.txt", "a.txt", "a.txt", ".b", ".b"].iter().map(|n| fresh(&dir, n).unwrap().1.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["a.txt", "a (2).txt", "a (3).txt", ".b", ".b (2)"]);
        fs::remove_dir_all(dir).unwrap();
        let (go, mut out) = (AtomicBool::new(false), vec![]);
        copy(&mut &[7u8; 10][..], &mut out, 4, &go, |_| {}).unwrap();
        assert_eq!(out, [7; 4]);
        assert!(copy(&mut &[7u8; 3][..], &mut out, 4, &go, |_| {}).is_err());
        go.store(true, Ordering::Relaxed);
        assert!(copy(&mut &[7u8; 10][..], &mut out, 4, &go, |_| {}).is_err());
    }
}
