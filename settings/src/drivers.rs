//! Hardware that works better, or only, with a driver from the store. Everything else is in Fable OS already.
use std::{fs, path::Path};

/// What the person reads, and the package.
pub type Driver = (String, &'static str, &'static str);

/// `pci` is /sys/bus/pci/devices. `lts` says whether the spare kernel is there, which needs its own driver.
pub fn find(pci: &Path, lts: bool) -> Vec<Driver> {
    let mut out: Vec<Driver> = vec![];
    for dir in fs::read_dir(pci).into_iter().flatten().flatten().map(|e| e.path()) {
        let hex = |f: &str| u32::from_str_radix(fs::read_to_string(dir.join(f)).unwrap_or_default().trim().trim_start_matches("0x"), 16).unwrap_or(0);
        let (vendor, device, class) = (hex("vendor"), hex("device"), hex("class") >> 16);
        match (vendor, class) {
            // NVIDIA's open driver begins with the GTX 16 and RTX 20 cards (Turing, 0x1e00). Older cards run on nouveau, which is built in.
            (0x10de, 0x03) if device >= 0x1e00 => {
                out.push(("NVIDIA graphics card".into(), "Faster games and videos than with the built-in driver", "nvidia-open"));
                if lts { out.push(("NVIDIA graphics card, spare kernel".into(), "So that it also works when you start with the spare kernel", "nvidia-open-lts")) }
            }
            // The Broadcom Wi-Fi chips the kernel has no driver for, or none that works without more files.
            (0x14e4, 0x02) if [0x4311, 0x4312, 0x4315, 0x4328, 0x4358, 0x4359, 0x4360, 0x4365, 0x43a0, 0x43b1].contains(&device) => {
                out.push(("Broadcom Wi-Fi, step 1 of 2".into(), "This Wi-Fi chip needs its maker's driver. Use a cable or a phone to get it", "linux-headers"));
                out.push(("Broadcom Wi-Fi, step 2 of 2".into(), "Restart the computer after this one", "broadcom-wl-dkms"));
            }
            _ => {}
        }
    }
    out.sort();
    out.dedup();
    out
}
pub fn missing() -> Vec<Driver> {
    let have = |p: &str| fs::read_dir("/var/lib/pacman/local").into_iter().flatten().flatten().any(|e| e.file_name().to_string_lossy().rsplitn(3, '-').nth(2) == Some(p));
    find(Path::new("/sys/bus/pci/devices"), have("linux-lts")).into_iter().filter(|d| !have(d.2)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_cards() {
        let dir = std::env::temp_dir().join(format!("fable-pci-{}", std::process::id()));
        let card = |at: &str, vendor: &str, device: &str, class: &str| {
            fs::create_dir_all(dir.join(at)).unwrap();
            for (f, t) in [("vendor", vendor), ("device", device), ("class", class)] { fs::write(dir.join(at).join(f), format!("{t}\n")).unwrap() }
        };
        card("0", "0x1002", "0x15d8", "0x030000"); // AMD
        card("1", "0x10de", "0x1c82", "0x030000"); // GTX 1050 Ti, too old
        assert_eq!(find(&dir, true), []);
        card("2", "0x10de", "0x2504", "0x030200"); // RTX 3060
        card("3", "0x10de", "0x228e", "0x040300"); // its sound
        card("4", "0x14e4", "0x43a0", "0x028000");
        assert_eq!(find(&dir, true).iter().map(|d| d.2).collect::<Vec<_>>(), ["linux-headers", "broadcom-wl-dkms", "nvidia-open", "nvidia-open-lts"]);
        assert_eq!(find(&dir, false).len(), 3);
        fs::remove_dir_all(dir).unwrap();
    }
}
