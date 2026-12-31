//! Windows of their own process that answer one question for a D-Bus service, which can take the question back.
use std::{
    collections::HashMap,
    io::{Read, Write},
    process::{Command, Stdio},
    sync::Mutex,
};

/// Each open question by its name, with the process that asks it once there is one.
pub type Open = Mutex<HashMap<String, Option<i32>>>;

/// Runs the window for a question that is already in the list. What it printed, or nothing when it ended without an answer.
pub fn run(open: &Open, name: &str, cmd: &mut Command, input: &str) -> Option<Vec<u8>> {
    let mut child = {
        let mut open = open.lock().unwrap();
        // Taken back while it waited for its turn.
        let place = open.get_mut(name)?;
        let child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().inspect_err(|e| eprintln!("{cmd:?}: {e}")).ok();
        let Some(child) = child else {
            open.remove(name);
            return None;
        };
        *place = Some(child.id() as i32);
        child
    };
    let _ = child.stdin.take().map(|mut i| i.write_all(input.as_bytes()));
    let mut out = vec![];
    let _ = child.stdout.take().map(|mut o| o.read_to_end(&mut out));
    // Leaves the process number taken until nobody can stop it by that number any more.
    unsafe { libc::waitid(libc::P_PID, child.id(), &mut std::mem::zeroed(), libc::WEXITED | libc::WNOWAIT) };
    open.lock().unwrap().remove(name);
    child.wait().is_ok_and(|s| s.success()).then_some(out)
}

/// Takes a question back.
pub fn stop(open: &Open, name: &str) {
    if let Some(Some(pid)) = open.lock().unwrap().remove(name) {
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_and_is_taken_back() {
        let open = Open::default();
        let ask = |name: &str, what: &str| run(&open, name, Command::new("sh").args(["-c", what]), "hi");
        assert_eq!(ask("nobody", "echo x"), None, "taken back before its turn");
        open.lock().unwrap().insert("a".into(), None);
        assert_eq!(ask("a", "cat"), Some(b"hi".to_vec()));
        open.lock().unwrap().insert("b".into(), None);
        std::thread::scope(|s| {
            s.spawn(|| while open.lock().unwrap().contains_key("b") { if open.lock().unwrap()["b"].is_some() { stop(&open, "b") } });
            assert_eq!(ask("b", "exec sleep 9"), None);
        });
        assert!(open.lock().unwrap().is_empty());
    }
}
