//! Finding devices, and the links to them.
use crate::{hub::{Device, Link, Pair, Paired, hub}, packet::{Packet, VERSION, clean_name, now, valid_id}, plug, tls::{Stream, other}};
use std::{
    collections::HashMap,
    io::{self, Read, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket},
    os::{fd::{AsRawFd, FromRawFd, OwnedFd}, unix::net::UnixStream},
    sync::{Arc, Mutex, atomic::{AtomicUsize, Ordering}},
    thread, time::Duration,
};

pub const PORT: u16 = 1716;
const LAST_PORT: u16 = 1764;
const LINE: usize = 8192;
/// Strangers may hold this many connections in total.
const STRANGERS: usize = 40;

/// Listens on the first free port that phones and firewalls expect.
pub fn listen(from: u16) -> io::Result<(TcpListener, u16)> {
    (from..=LAST_PORT).find_map(|p| Some((TcpListener::bind((Ipv4Addr::UNSPECIFIED, p)).ok()?, p))).ok_or_else(|| other("no free port"))
}

pub fn start() -> io::Result<()> {
    let udp = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, PORT)).map_err(|e| other(format!("Port {PORT} is taken, probably by KDE Connect: {e}")))?;
    let (tcp, port) = listen(PORT)?;
    hub().port.store(port, Ordering::Relaxed);
    thread::spawn(move || {
        for s in tcp.incoming().flatten() {
            let Ok(ip) = s.peer_addr().map(|a| a.ip()) else { continue };
            guarded(ip, move || accepted(s));
        }
    });
    thread::spawn(move || {
        let mut b = [0; LINE];
        loop {
            let Ok((n, from)) = udp.recv_from(&mut b) else { continue };
            let Some(p) = Packet::read(&b[..n]).filter(|p| p.kind == "identity") else { continue };
            let id = p.text("deviceId").to_owned();
            let port = p.number("tcpPort").and_then(|p| u16::try_from(p).ok()).unwrap_or(0);
            if id == hub().id || !valid_id(&id) || !(PORT..=LAST_PORT).contains(&port) || p.number("protocolVersion").unwrap_or(0) < VERSION {
                continue;
            }
            guarded(from.ip(), move || {
                let mut s = TcpStream::connect_timeout(&SocketAddr::new(from.ip(), port), Duration::from_secs(5))?;
                s.write_all(&hub().hello_to(&id))?;
                greet(s, true, &id)
            });
        }
    });
    thread::spawn(watch);
    call();
    Ok(())
}

/// Runs a greeting on its own, but not two at once for the same address and never too many.
fn guarded(ip: IpAddr, f: impl FnOnce() -> io::Result<()> + Send + 'static) {
    static LAST: Mutex<Option<HashMap<IpAddr, i64>>> = Mutex::new(None);
    static BUSY: AtomicUsize = AtomicUsize::new(0);
    {
        let mut last = LAST.lock().unwrap();
        let last = last.get_or_insert_default();
        last.retain(|_, t| (0..500).contains(&(now() - *t)));
        if last.contains_key(&ip) || last.len() > 1000 || BUSY.load(Ordering::Relaxed) >= 16 {
            return;
        }
        last.insert(ip, now());
    }
    BUSY.fetch_add(1, Ordering::Relaxed);
    thread::spawn(move || {
        if let Err(e) = f() {
            eprintln!("{ip}: {e}");
        }
        BUSY.fetch_sub(1, Ordering::Relaxed);
    });
}

/// Reads up to the end of a line. What comes behind it is returned too.
fn line(s: &mut impl Read) -> io::Result<(Packet, Vec<u8>)> {
    let (mut all, mut b, end) = (vec![], [0; LINE], now() + 10_000);
    loop {
        let n = s.read(&mut b)?;
        all.extend(&b[..n]);
        if let Some(at) = all.iter().position(|b| *b == b'\n') {
            let rest = all.split_off(at + 1);
            return Ok((Packet::read(&all).filter(|p| p.kind == "identity").ok_or_else(|| other("it did not say who it is"))?, rest));
        }
        if n == 0 || all.len() > LINE || now() > end {
            return Err(other("it did not say who it is"));
        }
    }
}

fn accepted(mut s: TcpStream) -> io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    // One byte at a time: behind this line the encryption begins, and that has to stay in the socket.
    let mut text = vec![];
    while text.last() != Some(&b'\n') {
        let mut b = [0];
        s.read_exact(&mut b)?;
        text.push(b[0]);
        if text.len() > LINE {
            return Err(other("it did not say who it is"));
        }
    }
    let p = Packet::read(&text).filter(|p| p.kind == "identity").ok_or_else(|| other("it did not say who it is"))?;
    let id = p.text("deviceId").to_owned();
    if !valid_id(&id) || id == hub().id || p.number("protocolVersion").unwrap_or(0) < VERSION {
        return Err(other("it needs a newer KDE Connect"));
    }
    let wrong = |key: &str, ours: &str| !p.body[key].is_null() && p.text(key) != ours;
    if wrong("targetDeviceId", &hub().id) || p.number("targetProtocolVersion").is_some_and(|v| v != VERSION) {
        return Err(other("it looks for someone else"));
    }
    greet(s, false, &id)
}

/// Encrypts, checks and keeps a connection.
fn greet(s: TcpStream, server: bool, id: &str) -> io::Result<()> {
    keep_alive(&s);
    let ip = s.peer_addr()?.ip();
    let pinned = hub().pinned(id);
    let mut s = Stream::open(&hub().keys, s, server, pinned.as_deref())?;
    if !crate::tls::named(&s.cert, id) {
        return Err(other("its certificate has another name"));
    }
    s.write_all(&hub().full())?;
    let (p, rest) = line(&mut s)?;
    // The first, readable hello may have been changed on the way; this one cannot.
    if p.text("deviceId") != id || p.number("protocolVersion") != Some(VERSION) {
        return Err(other("it says two different things about itself"));
    }
    let name = Some(clean_name(p.text("deviceName"))).filter(|n| !n.is_empty()).ok_or_else(|| other("it has no name"))?;
    let kind = Some(p.text("deviceType")).filter(|k| ["phone", "tablet", "laptop", "desktop", "tv"].contains(k)).unwrap_or("phone").to_owned();
    let takes: Vec<String> = p.body["incomingCapabilities"].as_array().into_iter().flatten().filter_map(|v| v.as_str()).take(200).map(Into::into).collect();
    let (link, woken) = Link::new(ip, s.cert.clone())?;
    {
        let mut all = hub().devices();
        // Forgotten or paired with someone else in the meantime.
        if hub().pinned(id) != pinned {
            return Err(other("pairing changed meanwhile"));
        }
        if pinned.is_none() && !all.contains_key(id) && all.values().filter(|d| d.pair != Pair::Yes).count() >= STRANGERS {
            return Err(other("too many devices"));
        }
        let d = all.entry(id.into()).or_insert_with(|| Device { name: String::new(), kind: String::new(), pair: Pair::No, link: None, takes: vec![], battery: None, says: String::new(), stop: Default::default(), sending: false });
        if let Some(old) = d.link.replace(link.clone()) {
            // Another certificate cannot take over a pairing that is under way.
            if old.cert != link.cert {
                d.link = Some(old);
                return Err(other("someone else uses its name"));
            }
            old.close();
        }
        (d.name, d.kind, d.takes) = (name.clone(), kind.clone(), takes);
    }
    if let Some(cert) = pinned {
        hub().remember(id, Some(Paired { id: id.into(), name, kind, cert, ip: Some(ip) }))?;
        plug::connected(id);
    }
    hub().touch();
    let id = id.to_owned();
    thread::spawn(move || {
        if let Err(e) = linked(&id, s, rest, link, woken) {
            eprintln!("{ip}: {e}");
        }
    });
    Ok(())
}

/// The whole life of a link, and what is left to do after it.
fn linked(id: &str, s: Stream, rest: Vec<u8>, link: Arc<Link>, woken: UnixStream) -> io::Result<()> {
    let end = run(id, s, rest, &link, &woken);
    let mut all = hub().devices();
    let Some(d) = all.get_mut(id) else { return end };
    if !d.link.as_ref().is_some_and(|l| Arc::ptr_eq(l, &link)) {
        return end;
    }
    d.link = None;
    let known = d.pair == Pair::Yes;
    if !known {
        all.remove(id);
    }
    drop(all);
    crate::desk::pair_over(id);
    hub().touch();
    if known {
        // Often only the Wi-Fi changed: ask right where it was.
        thread::sleep(Duration::from_secs(1));
        call_at(link.ip);
    }
    end
}

/// Passes packets on in both directions until the link ends. Sleeps while there are none.
fn run(id: &str, mut s: Stream, mut have: Vec<u8>, link: &Link, woken: &UnixStream) -> io::Result<()> {
    s.sock.set_nonblocking(true)?;
    s.conn.set_buffer_limit(None);
    let again = |e: io::Error| if e.kind() == io::ErrorKind::WouldBlock { Ok(0) } else { Err(e) };
    let mut b = vec![0; 32 * 1024];
    loop {
        while let Some(at) = have.iter().position(|b| *b == b'\n') {
            let rest = have.split_off(at + 1);
            if let Some(p) = Packet::read(&have) {
                plug::got(id, p, link);
            }
            have = rest;
        }
        if have.len() > if hub().pinned(id).is_some() { 16 << 20 } else { 64 << 10 } {
            return Err(other("a message was too long"));
        }
        // What was said last still goes out, for example that the pairing is over.
        s.conn.writer().write_all(&link.take())?;
        while s.conn.wants_write() && s.conn.write_tls(&mut s.sock).or_else(again)? > 0 {}
        if link.closed.load(Ordering::Relaxed) {
            s.conn.send_close_notify();
            let _ = s.conn.write_tls(&mut s.sock);
            return Ok(());
        }
        let events = libc::POLLIN | if s.conn.wants_write() { libc::POLLOUT } else { 0 };
        let mut fds = [libc::pollfd { fd: s.sock.as_raw_fd(), events, revents: 0 }, libc::pollfd { fd: woken.as_raw_fd(), events: libc::POLLIN, revents: 0 }];
        unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) };
        while (&*woken).read(&mut b).is_ok_and(|n| n > 0) {}
        if fds[0].revents & !libc::POLLOUT == 0 {
            continue;
        }
        match s.conn.read_tls(&mut s.sock) {
            Ok(0) => return Ok(()),
            r => drop(r.or_else(again)?),
        }
        s.conn.process_new_packets().map_err(other)?;
        loop {
            match s.conn.reader().read(&mut b) {
                Ok(0) => return Ok(()),
                Ok(n) => have.extend(&b[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
        }
    }
}

/// Notices within a minute that a phone is gone, instead of after hours.
fn keep_alive(s: &TcpStream) {
    let set = |level, name, v: libc::c_int| unsafe { libc::setsockopt(s.as_raw_fd(), level, name, (&raw const v).cast(), 4) };
    set(libc::SOL_SOCKET, libc::SO_KEEPALIVE, 1);
    set(libc::IPPROTO_TCP, libc::TCP_KEEPIDLE, 30);
    set(libc::IPPROTO_TCP, libc::TCP_KEEPINTVL, 10);
    set(libc::IPPROTO_TCP, libc::TCP_KEEPCNT, 3);
    set(libc::IPPROTO_TCP, libc::TCP_USER_TIMEOUT, 60_000);
}

fn own_addresses() -> Vec<Ipv4Addr> {
    let mut found = vec![];
    unsafe {
        let mut first = std::ptr::null_mut();
        if libc::getifaddrs(&mut first) != 0 {
            return found;
        }
        let mut at = first;
        while let Some(i) = at.as_ref() {
            let can = libc::IFF_UP | libc::IFF_BROADCAST;
            if i.ifa_flags as i32 & can == can && i.ifa_addr.as_ref().is_some_and(|a| a.sa_family as i32 == libc::AF_INET) {
                found.push(Ipv4Addr::from(u32::from_be((*i.ifa_addr.cast::<libc::sockaddr_in>()).sin_addr.s_addr)));
            }
            at = i.ifa_next;
        }
        libc::freeifaddrs(first);
    }
    found
}

fn call_at(ip: IpAddr) {
    if let Ok(s) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) {
        let _ = s.send_to(&hub().hello(), (ip, PORT));
    }
}

/// Tells every network this computer is in that it is here.
pub fn call() {
    for ip in hub().paired().iter().filter_map(|p| p.ip) {
        call_at(ip);
    }
    for ip in own_addresses() {
        let sent = UdpSocket::bind((ip, 0)).and_then(|s| s.set_broadcast(true).and_then(|_| s.send_to(&hub().hello(), (Ipv4Addr::BROADCAST, PORT))));
        if let Err(e) = sent {
            eprintln!("calling from {ip}: {e}");
        }
    }
}

/// Calls again whenever the computer gets an address: another Wi-Fi, or awake again.
fn watch() {
    unsafe {
        let fd = libc::socket(libc::AF_NETLINK, libc::SOCK_RAW | libc::SOCK_CLOEXEC, libc::NETLINK_ROUTE);
        if fd < 0 {
            return;
        }
        let fd = OwnedFd::from_raw_fd(fd);
        let mut a: libc::sockaddr_nl = std::mem::zeroed();
        a.nl_family = libc::AF_NETLINK as u16;
        a.nl_groups = libc::RTMGRP_IPV4_IFADDR as u32;
        if libc::bind(fd.as_raw_fd(), (&raw const a).cast(), size_of_val(&a) as u32) != 0 {
            return;
        }
        let mut b = [0u8; 8192];
        while libc::recv(fd.as_raw_fd(), b.as_mut_ptr().cast(), b.len(), 0) > 0 {
            if u16::from_ne_bytes([b[4], b[5]]) == libc::RTM_NEWADDR {
                // The routes come a moment after the address.
                thread::sleep(Duration::from_secs(1));
                call();
            }
        }
    }
}
