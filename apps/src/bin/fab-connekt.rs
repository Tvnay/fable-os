//! Fab Connekt's window. The work happens in `fab-connektd`, which this starts when it is not running.
//! `fab-connekt FILE…` sends files, `fab-connekt reply DEVICE TO NAME MESSAGE` answers a message on the phone.
#[path = "../kit.rs"]
#[macro_use]
mod kit;
window!("connekt");
use slint::{ComponentHandle, Model, ModelRc, PlatformError, VecModel};
use std::{
    fs::File,
    io::{BufRead, BufReader, Read, Write},
    os::unix::{ffi::OsStrExt, net::UnixStream},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

fn here(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or("/nowhere".into())).join(name)
}

/// Connects to the service. When there is none it is started, and what it says if that fails is the error.
fn service() -> Result<UnixStream, String> {
    let at = here("fab-connekt.sock");
    if let Ok(s) = UnixStream::connect(&at) {
        return Ok(s);
    }
    let words = here("fab-connekt.log");
    let log = File::create(&words).map_err(|e| e.to_string())?;
    let mut c = Command::new("fab-connektd").stdin(Stdio::null()).stdout(Stdio::null()).stderr(log).spawn().map_err(|e| format!("fab-connektd: {e}"))?;
    for _ in 0..60 {
        thread::sleep(Duration::from_millis(50));
        if let Ok(s) = UnixStream::connect(&at) {
            // Collects it when it ends.
            thread::spawn(move || c.wait());
            return Ok(s);
        }
        if c.try_wait().is_ok_and(|e| e.is_some()) {
            break;
        }
    }
    let said = std::fs::read_to_string(words).unwrap_or_default();
    Err(said.lines().last().unwrap_or("The service did not start.").trim_start_matches("fab-connektd: ").into())
}

fn order(line: &str, rest: &[u8]) {
    // In one go: the service reads to the end.
    let _ = service().map(|mut s| s.write_all(format!("{line}\n").as_bytes()).and_then(|_| s.write_all(rest)));
}

fn phone(line: &str) -> Option<Phone> {
    let f: Vec<&str> = line.split('\t').collect();
    let [id, name, kind, state, code, charge, plugged, busy, says] = f[..] else { return None };
    Some(Phone { id: id.into(), name: name.into(), kind: kind.into(), state: state.into(), code: code.into(), charge: charge.parse().unwrap_or(-1), plugged: plugged == "1", busy: busy == "1", says: says.into() })
}

/// Paired ones first, then those that are there.
fn sorted(mut all: Vec<Phone>) -> Vec<Phone> {
    all.sort_by_key(|p| ["asks", "asked", "here", "away", "new"].iter().position(|s| p.state == *s));
    all
}

fn give(id: &str, files: &[PathBuf]) {
    if !files.is_empty() {
        order(&format!("send {id}"), &files.iter().map(|f| f.as_os_str().as_bytes()).collect::<Vec<_>>().join(&0));
    }
}

fn reply(words: &[String]) -> Result<(), PlatformError> {
    let [id, to, name, message] = words else { return Err("usage: fab-connekt reply DEVICE TO NAME MESSAGE".into()) };
    let ui = Reply::new()?;
    slint::set_xdg_app_id("fab-connekt")?;
    ui.global::<C>().set_accent(slint::Color::from_argb_encoded(0xff00_0000 | kit::theme::current().accent));
    ui.set_name(name.into());
    ui.set_message(message.into());
    let line = format!("reply {id} {to}");
    ui.on_send(move |t| {
        if !t.trim().is_empty() {
            order(&line, t.as_bytes());
            let _ = slint::quit_event_loop();
        }
    });
    ui.on_cancel(|| drop(slint::quit_event_loop()));
    ui.run()
}

fn watch(ui: slint::Weak<App>) {
    let mut found = false;
    loop {
        let mut listen = || -> Result<(), String> {
            let mut s = service()?;
            s.write_all(b"watch\n").map_err(|e| e.to_string())?;
            if !std::mem::replace(&mut found, true) {
                order("find", b"");
            }
            let mut all = vec![];
            for l in BufReader::new(s).lines().map_while(Result::ok) {
                if !l.is_empty() {
                    all.extend(phone(&l));
                    continue;
                }
                let new = sorted(std::mem::take(&mut all));
                let shown = ui.upgrade_in_event_loop(move |ui| {
                    ui.set_error("".into());
                    ui.set_paired(new.iter().any(|p| p.state == "here" || p.state == "away"));
                    // Keeps buttons that are being pressed when only words change.
                    let old = ui.get_phones();
                    if old.row_count() == new.len() && old.iter().zip(&new).all(|(a, b)| a.id == b.id) {
                        for (i, p) in new.into_iter().enumerate() {
                            if old.row_data(i).as_ref() != Some(&p) {
                                old.set_row_data(i, p);
                            }
                        }
                    } else {
                        ui.set_sure(-1);
                        ui.set_phones(ModelRc::new(VecModel::from(new)));
                    }
                });
                if shown.is_err() {
                    std::process::exit(0)
                }
            }
            Err("The connection to the service ended.".into())
        };
        let words = listen().err().unwrap_or_default();
        let _ = ui.upgrade_in_event_loop(move |ui| {
            ui.set_phones(Default::default());
            ui.set_error(words.into());
        });
        thread::sleep(Duration::from_secs(3));
    }
}

fn main() -> Result<(), PlatformError> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    if words.first().is_some_and(|w| w == "reply") {
        return reply(&words[1..]);
    }
    let files: Vec<PathBuf> = std::env::args_os().skip(1).filter_map(|f| std::fs::canonicalize(f).ok()).filter(|f| f.is_file()).collect();
    if words.len() != files.len() {
        eprintln!("fab-connekt: only files can be sent");
    }
    if !files.is_empty() {
        let mut list = String::new();
        let _ = service().map(|mut s| s.write_all(b"list\n").and_then(|_| s.read_to_string(&mut list)));
        let near: Vec<Phone> = list.lines().filter_map(phone).filter(|p| p.state == "here").collect();
        // With one phone there is nothing to choose.
        if let [p] = &near[..] {
            give(&p.id, &files);
            return Ok(());
        }
    }
    let ui = App::new()?;
    slint::set_xdg_app_id("fab-connekt")?;
    colours(&ui);
    if !files.is_empty() {
        ui.set_waiting(format!("Choose where {} should go: press Send files.", if files.len() == 1 { "the file".into() } else { format!("the {} files", files.len()) }).into());
    }
    let waiting = Arc::new(Mutex::new(files));
    let w = ui.as_weak();
    ui.on_act(move |i, what| {
        let Some(ui) = w.upgrade() else { return };
        let Some(id) = ui.get_phones().row_data(i as usize).map(|p| p.id.to_string()) else { return };
        if what != "files" {
            return order(&format!("{what} {id}"), b"");
        }
        let ready = std::mem::take(&mut *waiting.lock().unwrap());
        ui.set_waiting("".into());
        thread::spawn(move || give(&id, &if ready.is_empty() { kit::choose(&["many", "--title", "Choose files to send"]) } else { ready }));
    });
    ui.on_find(|| order("find", b""));
    let w = ui.as_weak();
    thread::spawn(move || watch(w));
    ui.run()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_the_services_lines() {
        let p = phone("ab\tPixel\tphone\there\t\t76\t1\t0\tSent a.txt").unwrap();
        assert_eq!((p.name.as_str(), p.charge, p.plugged, p.busy, p.says.as_str()), ("Pixel", 76, true, false, "Sent a.txt"));
        assert!(phone("").is_none() && phone("a\tb").is_none());
        let l = |s: &str| phone(&format!("i\tn\tk\t{s}\t\t-1\t0\t0\t")).unwrap();
        assert_eq!(sorted(vec![l("new"), l("away"), l("asks"), l("here")]).iter().map(|p| p.state.to_string()).collect::<Vec<_>>(), ["asks", "here", "away", "new"]);
    }
}
