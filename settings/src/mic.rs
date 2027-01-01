//! Fable Microphone: PipeWire's echo canceller (the one from web browsers) between the real microphone and the apps.
//! It runs as a small program of its own, and works only while an app listens.
use crate::{conf, radio::{Done, run}};
use std::{fs, time::Duration};

pub const NAME: &str = "fable_microphone";
const FILE: &str = "microphone.conf";
const UNIT: &str = "fable-microphone.service";

/// Which microphone it listens to, and what it does besides taking the echo out.
#[derive(Clone, Debug, PartialEq)]
pub struct Mic { pub from: String, pub noise: bool, pub level: bool }

impl Mic {
    pub fn load() -> Option<Mic> { Mic::read(&conf::text(FILE)) }
    fn read(t: &str) -> Option<Mic> {
        let is = |k: &str| t.contains(&format!("webrtc.{k} = true"));
        let from = t.lines().find_map(|l| l.trim().strip_prefix("target.object = "))?;
        Some(Mic { from: serde_json::from_str(from).ok()?, noise: is("noise_suppression"), level: is("gain_control") })
    }
    fn text(&self) -> String {
        format!(r#"# Written by Fable Settings, Sound.
context.properties = {{ log.level = 0 }}
context.spa-libs = {{
    audio.convert.* = audioconvert/libspa-audioconvert
    support.* = support/libspa-support
}}
context.modules = [
    {{ name = libpipewire-module-rt flags = [ ifexists nofail ] }}
    {{ name = libpipewire-module-protocol-native }}
    {{ name = libpipewire-module-client-node }}
    {{ name = libpipewire-module-adapter }}
    {{ name = libpipewire-module-echo-cancel
        args = {{
            library.name = aec/libspa-aec-webrtc
            # Listens to what the speakers play, so apps play as always.
            monitor.mode = true
            audio.rate = 48000
            audio.channels = 1
            audio.position = [ MONO ]
            aec.args = {{
                webrtc.high_pass_filter = true
                webrtc.noise_suppression = {noise}
                webrtc.gain_control = {level}
            }}
            capture.props = {{
                node.name = "{NAME}.in"
                node.passive = true
                target.object = {from}
            }}
            sink.props = {{ node.name = "{NAME}.speakers" node.passive = true }}
            source.props = {{ node.name = "{NAME}" node.description = "Fable Microphone" }}
        }}
    }}
]"#, noise = self.noise, level = self.level, from = serde_json::json!(self.from))
    }
    /// Writes it down and starts it again. Apps that listen right now miss about half a second.
    pub fn save(&self) -> Done {
        conf::save(FILE, &self.text())?;
        run(&["systemctl", "--user", "enable", UNIT])?;
        run(&["systemctl", "--user", "restart", UNIT])?;
        for _ in 0..30 {
            if run(&["pactl", "list", "short", "sources"])?.lines().any(|l| l.split('\t').nth(1) == Some(NAME)) { return run(&["pactl", "set-default-source", NAME]) }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = self.off();
        Err("It did not start".into())
    }
    pub fn off(&self) -> Done {
        run(&["systemctl", "--user", "disable", "--now", UNIT])?;
        let _ = fs::remove_file(conf::dir().join(FILE));
        run(&["pactl", "set-default-source", &self.from])
    }
}

/// Records for a few seconds and plays it back.
pub fn try_it() -> Done {
    let file = std::env::temp_dir().join(format!("fable-voice-{}.wav", std::process::id()));
    let path = file.to_string_lossy();
    // It is stopped from outside, which counts as a failure; what matters is the recording.
    let _ = run(&["timeout", "-s", "INT", "4", "pw-record", &path]);
    let r = if file.exists() { run(&["pw-play", &path]) } else { Err("Nothing was recorded".into()) };
    let _ = fs::remove_file(&file);
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn reads_what_it_wrote() {
        for m in [Mic { from: "alsa_input.pci \"x\"".into(), noise: true, level: false }, Mic { from: "b".into(), noise: false, level: true }] { assert_eq!(Mic::read(&m.text()), Some(m)) }
        assert_eq!(Mic::read(""), None);
    }
}
