//! What each key sends to the program in the terminal (xterm's codes).
use winit::keyboard::{Key, ModifiersState, NamedKey as N};

/// `text` is what the keyboard layout makes of the key, Ctrl included.
pub fn bytes(key: &Key, text: Option<&str>, m: ModifiersState, app_cursor: bool) -> Option<Vec<u8>> {
    let n = 1 + m.shift_key() as u8 + 2 * m.alt_key() as u8 + 4 * m.control_key() as u8;
    let letter = |c: char, ss3: bool| if n > 1 { format!("\x1b[1;{n}{c}") } else if ss3 { format!("\x1bO{c}") } else { format!("\x1b[{c}") };
    let number = |k: u8| if n > 1 { format!("\x1b[{k};{n}~") } else { format!("\x1b[{k}~") };
    let alt = |s: &str| if m.alt_key() { format!("\x1b{s}") } else { s.to_string() };
    let s = match key {
        Key::Named(k) => match k {
            N::Enter => alt("\r"),
            N::Backspace => alt(if m.control_key() { "\x08" } else { "\x7f" }),
            N::Tab => if m.shift_key() { "\x1b[Z".into() } else { alt("\t") },
            N::Escape => alt("\x1b"),
            N::Space => alt(if m.control_key() { "\0" } else { " " }),
            N::ArrowUp => letter('A', app_cursor), N::ArrowDown => letter('B', app_cursor),
            N::ArrowRight => letter('C', app_cursor), N::ArrowLeft => letter('D', app_cursor),
            N::Home => letter('H', app_cursor), N::End => letter('F', app_cursor),
            N::F1 => letter('P', true), N::F2 => letter('Q', true), N::F3 => letter('R', true), N::F4 => letter('S', true),
            N::Insert => number(2), N::Delete => number(3), N::PageUp => number(5), N::PageDown => number(6),
            N::F5 => number(15), N::F6 => number(17), N::F7 => number(18), N::F8 => number(19),
            N::F9 => number(20), N::F10 => number(21), N::F11 => number(23), N::F12 => number(24),
            _ => return None,
        },
        _ => alt(text.filter(|t| !t.is_empty())?),
    };
    Some(s.into_bytes())
}

/// Pasted text must not be able to press keys: no escape codes, and in plain mode no other control characters.
pub fn paste(s: &str, bracketed: bool) -> String {
    let s: String = s.replace("\r\n", "\n").chars().filter(|&c| c == '\n' || c == '\t' || !c.is_control()).collect();
    if bracketed { format!("\x1b[200~{s}\x1b[201~") } else { s.replace('\n', "\r") }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn named(k: N, m: ModifiersState, app: bool) -> String { String::from_utf8(bytes(&Key::Named(k), None, m, app).unwrap()).unwrap() }
    #[test] fn sends_xterm_codes() {
        let none = ModifiersState::empty();
        assert_eq!(named(N::ArrowUp, none, false), "\x1b[A");
        assert_eq!(named(N::ArrowUp, none, true), "\x1bOA");
        assert_eq!(named(N::ArrowRight, ModifiersState::CONTROL, true), "\x1b[1;5C");
        assert_eq!(named(N::Delete, ModifiersState::SHIFT, false), "\x1b[3;2~");
        assert_eq!(named(N::F1, none, false), "\x1bOP");
        assert_eq!(bytes(&Key::Character("b".into()), Some("b"), ModifiersState::ALT, false).unwrap(), b"\x1bb");
        assert_eq!(bytes(&Key::Character("c".into()), Some("\x03"), ModifiersState::CONTROL, false).unwrap(), [3]);
        assert_eq!(bytes(&Key::Named(N::Shift), None, none, false), None);
    }
    #[test] fn paste_cannot_press_keys() {
        assert_eq!(paste("a\r\nb\x1b[201~\x03", true), "\x1b[200~a\nb[201~\x1b[201~");
        assert_eq!(paste("ls\n", false), "ls\r");
    }
}
