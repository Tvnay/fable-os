//! Fab Connekt's service: speaks KDE Connect's protocol, so the KDE Connect app on the phone works as it is.
//! `fab-connektd` runs it. Windows talk to it through a socket: one line with the order, and what belongs to it behind that.
mod desk;
mod files;
mod hub;
mod net;
mod packet;
mod plug;
mod tls;

use hub::hub;
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::{net::{UnixListener, UnixStream}, process::CommandExt},
    path::PathBuf,
    process::{Command, Stdio, exit},
    thread, time::Duration,
};

fn socket() -> PathBuf {
    PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or("/nowhere".into())).join("fab-connekt.sock")
}

fn main() {
    let end = match std::env::args().nth(1).as_deref() {
        None => serve(),
        Some("clip") => clip(),
        Some(_) => Err(tls::other("usage: fab-connektd")),
    };
    if let Err(e) = end {
        eprintln!("fab-connektd: {e}");
        exit(1)
    }
}

/// `wl-paste` starts this for everything that is copied.
fn clip() -> io::Result<()> {
    // Passwords from a password manager, and an emptied clipboard, stay here.
    if std::env::var("CLIPBOARD_STATE").is_ok_and(|s| s != "data") {
        return Ok(());
    }
    let mut text = vec![];
    io::stdin().take((1 << 20) + 1).read_to_end(&mut text)?;
    if text.len() > 1 << 20 {
        return Ok(());
    }
    let mut s = UnixStream::connect(socket())?;
    s.write_all(b"copied\n")?;
    s.write_all(&text)
}

fn serve() -> io::Result<()> {
    if UnixStream::connect(socket()).is_ok() {
        return Err(tls::other("it is running already"));
    }
    hub::start()?;
    net::start()?;
    let _ = fs::remove_file(socket());
    let l = UnixListener::bind(socket())?;
    if let Err(e) = desk::start() {
        eprintln!("no notifications: {e}");
    }
    let mut watch = Command::new("wl-paste");
    watch.args(["--type", "text", "--watch"]).arg(std::env::current_exe()?).arg("clip").stdin(Stdio::null());
    // It must not outlive this program.
    unsafe { watch.pre_exec(|| if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }) };
    if let Err(e) = watch.spawn() {
        eprintln!("no clipboard: {e}");
    }
    thread::spawn(|| {
        for n in 1u32.. {
            thread::sleep(Duration::from_secs(3));
            hub().expire();
            if n.is_multiple_of(10) {
                plug::tell_battery();
            }
        }
    });
    for s in l.incoming().flatten() {
        thread::spawn(move || order(s));
    }
    Ok(())
}

fn order(s: UnixStream) -> io::Result<()> {
    let mut r = BufReader::new(&s);
    let mut line = String::new();
    r.read_line(&mut line)?;
    let words: Vec<&str> = line.split_whitespace().collect();
    let mut rest = || {
        let mut t = String::new();
        r.read_to_string(&mut t).map(|_| t)
    };
    match words[..] {
        ["watch"] => {
            let mut seen = 0;
            while (&s).write_all(hub().list().as_bytes()).is_ok() {
                seen = hub().wait(seen);
            }
            // Without a phone there is nothing to do once the window is closed, and nobody on the network needs to see this computer.
            if hub().paired().is_empty() {
                let _ = fs::remove_file(socket());
                exit(0)
            }
        }
        ["list"] => (&s).write_all(hub().list().as_bytes())?,
        ["find"] => net::call(),
        ["copied"] => plug::copied(rest()?),
        ["pair", id] => plug::pair(id, false),
        ["unpair", id] => plug::unpair(id),
        ["clip", id] => plug::send_clip(id),
        ["ring", id] => {
            hub().send(id, "findmyphone.request", serde_json::json!({}));
            hub().say(id, "It rings until someone picks it up");
        }
        ["ping", id] => hub().send(id, "ping", serde_json::json!({})),
        ["send", id] => files::send(id, rest()?.split('\0').filter(|p| !p.is_empty()).map(Into::into).collect()),
        ["stop", id] => {
            if let Some(d) = hub().devices().get(id) {
                d.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
        ["reply", id, to] => hub().send(id, "notification.reply", serde_json::json!({ "requestReplyId": to, "message": rest()? })),
        _ => {}
    }
    Ok(())
}
