#[path = "../kit.rs"]
#[macro_use]
mod kit;
#[path = "../sum.rs"]
mod sum;
window!("calc");
use slint::{ComponentHandle, Model, VecModel};
use std::{io::Write, process::{Command, Stdio}, rc::Rc};

fn main() -> Result<(), slint::PlatformError> {
    let ui = App::new()?;
    slint::set_xdg_app_id("fable-calc")?;
    colours(&ui);
    let past = Rc::new(VecModel::<Past>::default());
    ui.set_past(past.clone().into());
    // Shows what it comes to while one types; only "=" complains.
    let show = |ui: &App, s: &str| {
        ui.set_sum(s.into());
        ui.set_wrong(false);
        ui.set_result(sum::work_out(s).ok().map(sum::write).filter(|r| r != s).map(|r| format!("= {r}")).unwrap_or_default().into());
    };
    let (w, p) = (ui.as_weak(), past.clone());
    // The next digit starts anew after "=", an operator goes on with the answer.
    let done = Rc::new(std::cell::Cell::new(false));
    ui.on_press(move |k| {
        let Some(ui) = w.upgrade() else { return };
        let mut s = ui.get_sum().to_string();
        let k = match k.as_str() { "*" => "×", "/" => "÷", "-" => "−", "," => ".", k => k };
        match k {
            "C" => s.clear(),
            "⌫" => { let long = ["sin(", "cos(", "tan(", "log(", "ln("].iter().find(|f| s.ends_with(**f)).map_or(1, |f| f.len()); for _ in 0..long { s.pop(); } }
            "=" => return match sum::work_out(&s) {
                Ok(v) => { let r = sum::write(v); if r != s { p.insert(0, Past { sum: s.into(), result: r.as_str().into() }); if p.row_count() > 100 { p.remove(100); } } show(&ui, &r); done.set(true) }
                Err(e) if !s.is_empty() => { ui.set_wrong(true); ui.set_result(e.into()) }
                Err(_) => {}
            },
            "copy" => {
                let text = ui.get_result().trim_start_matches("= ").to_owned();
                let text = if ui.get_wrong() || text.is_empty() { s } else { text }.replace('−', "-");
                if let Ok(mut c) = Command::new("wl-copy").stdin(Stdio::piped()).spawn() { let _ = c.stdin.take().map(|mut i| i.write_all(text.as_bytes())); let _ = c.wait(); }
                return
            }
            "paste" => {
                let t = Command::new("wl-paste").args(["-n", "-t", "text"]).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
                s.extend(t.trim().chars().filter(|c| !c.is_control()).take(300));
            }
            "quit" => { let _ = slint::quit_event_loop(); return }
            // Function keys and the like have codes of their own.
            k if k.chars().any(|c| c.is_control() || ('\u{e000}'..='\u{f8ff}').contains(&c)) || s.len() > 400 => return,
            k => { if done.get() && k.starts_with(|c: char| c.is_ascii_digit() || c == '.' || c.is_alphabetic() || c == '√' || c == '(') { s.clear() } s += k }
        }
        done.set(false);
        show(&ui, &s);
    });
    let w = ui.as_weak();
    ui.on_again(move |i| if let (Some(ui), Some(p)) = (w.upgrade(), past.row_data(i as usize)) { show(&ui, &p.sum) });
    ui.run()
}
