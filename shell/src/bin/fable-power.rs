//! Sets the processor's power mode as administrator: `fable-power saver|balanced|ultra`.
//! Only for computers where power-profiles-daemon has no performance mode of its own.
use std::{fs, process::ExitCode};

/// Clock boost, and the speed governors to use, best first.
fn plan(mode: &str) -> Option<(bool, &'static [&'static str])> {
    match mode {
        "saver" => Some((false, &["conservative", "schedutil", "ondemand"])),
        "balanced" => Some((true, &["schedutil", "ondemand"])),
        "ultra" => Some((true, &["performance"])),
        _ => None,
    }
}

fn main() -> ExitCode {
    let Some((boost, wanted)) = std::env::args().nth(1).as_deref().and_then(plan) else {
        eprintln!("usage: fable-power saver|balanced|ultra");
        return ExitCode::from(2);
    };
    let cpu = "/sys/devices/system/cpu";
    let mut fine = true;
    let mut set = |file: String, value: &str| {
        if let Err(e) = fs::write(&file, value) {
            eprintln!("{file}: {e}");
            fine = false;
        }
    };
    // Not every processor has clock boost.
    let switch = format!("{cpu}/cpufreq/boost");
    if fs::exists(&switch).unwrap_or(false) {
        set(switch, if boost { "1" } else { "0" });
    }
    for policy in fs::read_dir(format!("{cpu}/cpufreq")).into_iter().flatten().flatten().map(|p| p.path()) {
        let Ok(offered) = fs::read_to_string(policy.join("scaling_available_governors")) else { continue };
        if let Some(g) = wanted.iter().find(|g| offered.split_whitespace().any(|o| o == **g)) {
            set(policy.join("scaling_governor").to_string_lossy().into_owned(), g);
        }
    }
    if fine { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
