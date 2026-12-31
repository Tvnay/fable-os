//! Puts Fable OS on a disk. The live system starts it as root; it reads the plan from its input and says how far it is:
//! "42 Copying the system", and at the end "done" or "failed …".
#[allow(dead_code)] // the window uses the rest
#[path = "../plan.rs"]
mod plan;

use plan::{Disk, Plan, output};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Stdio},
};

type Res<T = ()> = Result<T, String>;
const ROOT: &str = "/run/fable-install";
/// The untouched system on the USB stick, without what this session changed.
const FROM: &str = "/run/archiso/airootfs";

fn main() {
    let mut t = String::new();
    let end = std::io::stdin().read_to_string(&mut t).map_err(|e| e.to_string()).and_then(|_| Plan::read(&t)).and_then(|p| {
        if unsafe { libc::getuid() } != 0 { return Err("This has to run as root".into()) }
        // An installed system has no copy of itself to install, so this cannot erase anything there.
        if !Path::new(FROM).join("usr").is_dir() { return Err("This only works in the live system on the USB stick".into()) }
        p.check()?;
        let r = install(&p);
        let _ = run("umount", &["-R", ROOT]);
        r
    });
    match end { Ok(()) => println!("done"), Err(e) => { println!("failed {}", e.replace('\n', " ")); std::process::exit(1) } }
}

fn say(percent: usize, what: &str) { println!("{percent} {what}"); let _ = std::io::stdout().flush(); }

fn run(cmd: &str, args: &[&str]) -> Res { feed(cmd, args, "") }
/// Runs a program and gives it `input`. What it complains about goes to the person.
fn feed(cmd: &str, args: &[&str], input: &str) -> Res {
    eprintln!("+ {cmd} {}", args.join(" "));
    let mut c = Command::new(cmd).env("LC_ALL", "C.UTF-8").args(args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| format!("{cmd}: {e}"))?;
    let _ = c.stdin.take().map(|mut i| i.write_all(input.as_bytes()));
    let mut said = String::new();
    let _ = c.stderr.take().map(|mut e| e.read_to_string(&mut said));
    eprint!("{said}");
    if c.wait().is_ok_and(|s| s.success()) { Ok(()) } else { Err(format!("{cmd}: {}", said.trim().lines().last().unwrap_or("did not work"))) }
}
fn inside(args: &[&str]) -> Res { inside_with(args, "") }
fn inside_with(args: &[&str], input: &str) -> Res { feed("arch-chroot", &[&[ROOT], args].concat(), input) }
fn write(path: &str, text: &str) -> Res {
    let p = Path::new(ROOT).join(path);
    fs::create_dir_all(p.parent().unwrap_or(&p)).and_then(|_| fs::write(&p, text)).map_err(|e| format!("{path}: {e}"))
}

/// The table for a whole disk: one part for old computers to start from, one for new ones, and the system.
const WHOLE: &str = "label: gpt\nsize=1MiB, type=21686148-6449-6E6F-744E-656564454649\nsize=512MiB, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, name=EFI\ntype=0FC63DAF-8483-4772-8E79-3D69D8477DE4, name=Fable\n";
fn beside(d: &Disk) -> String { format!("start={}, size={}, type=0FC63DAF-8483-4772-8E79-3D69D8477DE4, name=Fable\n", d.gap.0, d.gap.1) }
fn partitions(disk: &str) -> Vec<String> { output("lsblk", &["-nrpo", "NAME,TYPE", disk]).lines().filter_map(|l| l.strip_suffix(" part")).map(String::from).collect() }

/// Makes the partitions. Gives the one to start from and the one for the system.
fn divide(p: &Plan, d: &Disk) -> Res<(String, String)> {
    let before = partitions(&d.path);
    if p.beside {
        feed("sfdisk", &["--append", "--no-reread", "--wipe-partitions", "always", &d.path], &beside(d))?;
    } else {
        for part in &before { run("wipefs", &["-af", part])? }
        run("wipefs", &["-af", &d.path])?;
        feed("sfdisk", &["--wipe", "always", "--wipe-partitions", "always", &d.path], WHOLE)?;
    }
    let _ = run("partprobe", &[&d.path]).or_else(|_| run("blockdev", &["--rereadpt", &d.path]));
    run("udevadm", &["settle"])?;
    let now = partitions(&d.path);
    if p.beside {
        let new: Vec<&String> = now.iter().filter(|n| !before.contains(n)).collect();
        let [system] = new[..] else { return Err("The new partition did not appear".into()) };
        return Ok((d.esp.clone().ok_or("No partition to start from")?, system.clone()));
    }
    let [_, esp, system] = &now[..] else { return Err("The new partitions did not appear".into()) };
    run("mkfs.fat", &["-F", "32", "-n", "EFI", esp])?;
    Ok((esp.clone(), system.clone()))
}

/// Parts of the system that updates may change (@) and that going back must not touch.
const PARTS: [(&str, &str); 5] = [("@", ""), ("@home", "home"), ("@log", "var/log"), ("@pkg", "var/cache/pacman/pkg"), ("@undo", "")];
const HOW: &str = "noatime,compress=zstd:1";

fn install(p: &Plan) -> Res {
    say(1, "Preparing the disk");
    let disk = plan::disks().into_iter().find(|d| d.path == p.disk).ok_or("This disk is not there any more")?;
    let (esp, system) = divide(p, &disk)?;
    run("mkfs.btrfs", &["-f", "-L", "Fable", &system])?;
    fs::create_dir_all(ROOT).map_err(|e| e.to_string())?;
    run("mount", &[&system, ROOT])?;
    for (part, _) in PARTS { run("btrfs", &["subvolume", "create", &format!("{ROOT}/{part}")])? }
    run("umount", &[ROOT])?;
    for (part, at) in PARTS.iter().filter(|x| x.0 != "@undo") {
        let to = format!("{ROOT}/{at}");
        fs::create_dir_all(&to).map_err(|e| e.to_string())?;
        run("mount", &["-o", &format!("{HOW},subvol={part}"), &system, &to])?;
    }
    fs::create_dir_all(format!("{ROOT}/efi")).map_err(|e| e.to_string())?;
    run("mount", &["-o", "umask=0077", &esp, &format!("{ROOT}/efi")])?;

    copy()?;

    say(72, "Setting up your account");
    let uuid = |part: &str| Some(output("blkid", &["-s", "UUID", "-o", "value", part]).trim().to_owned()).filter(|u| !u.is_empty()).ok_or(format!("{part} has no name"));
    write("etc/fstab", &fstab(&uuid(&system)?, &uuid(&esp)?))?;
    write("etc/hostname", &format!("{}\n", p.host))?;
    write("etc/hosts", &format!("127.0.0.1 localhost\n::1 localhost\n127.0.1.1 {}\n", p.host))?;
    let locale = format!("{}.UTF-8", p.locale.trim_end_matches(".UTF-8").split('@').next().unwrap_or("en_US"));
    let locale = if p.locale.contains('@') { p.locale.clone() } else { locale };
    write("etc/locale.gen", &format!("en_US.UTF-8 UTF-8\n{} UTF-8\n", p.locale))?;
    write("etc/locale.conf", &format!("LANG={locale}\n"))?;
    let console = output("find", &["/usr/share/kbd/keymaps", "-name", &format!("{}.map.gz", p.layout)]);
    write("etc/vconsole.conf", &format!("KEYMAP={}\n", if console.is_empty() { "us" } else { &p.layout }))?;
    let _ = fs::remove_file(format!("{ROOT}/etc/localtime"));
    std::os::unix::fs::symlink(format!("/usr/share/zoneinfo/{}", p.zone), format!("{ROOT}/etc/localtime")).map_err(|e| e.to_string())?;
    let _ = fs::remove_file(format!("{ROOT}/etc/machine-id"));
    run("systemd-machine-id-setup", &["--root", ROOT])?;
    // Networks joined in the live system stay known.
    for f in fs::read_dir("/etc/NetworkManager/system-connections").into_iter().flatten().flatten() {
        let to = Path::new(ROOT).join("etc/NetworkManager/system-connections").join(f.file_name());
        fs::copy(f.path(), &to).and_then(|_| fs::set_permissions(&to, fs::Permissions::from_mode(0o600))).map_err(|e| format!("Wi-Fi: {e}"))?;
    }

    inside(&["locale-gen"])?;
    let _ = inside(&["userdel", "-r", "live"]);
    inside(&["pacman", "-Rns", "--noconfirm", "fable-live"])?;
    inside(&["useradd", "-m", "-G", "wheel", "-s", "/usr/bin/fish", "-c", &p.name, &p.login])?;
    inside_with(&["chpasswd"], &format!("{}:{}\n", p.login, p.password))?;
    let keyboard = format!("(\n    rules: \"\",\n    model: \"\",\n    layout: {:?},\n    variant: \"\",\n    options: None,\n    repeat_delay: 600,\n    repeat_rate: 25,\n)\n", p.layout);
    let to = ".config/cosmic/com.system76.CosmicComp/v1/xkb_config";
    write(&format!("home/{}/{to}", p.login), &keyboard)?;
    write(&format!("var/lib/fable-login/{to}"), &keyboard)?;
    inside(&["chown", "-R", &format!("{0}:{0}", p.login), &format!("/home/{}", p.login)])?;
    inside(&["chown", "-R", "greeter:greeter", "/var/lib/fable-login"])?;

    say(80, "Preparing updates");
    inside(&["pacman-key", "--init"])?;
    inside(&["pacman-key", "--populate"])?;
    let _ = run("hwclock", &["--systohc"]);

    say(86, "Preparing the start");
    inside(&["mkinitcpio", "-P"])?;
    say(94, "Installing the boot menu");
    let new = Path::new("/sys/firmware/efi").exists();
    if new { inside(&["grub-install", "--target=x86_64-efi", "--efi-directory=/efi", "--bootloader-id=Fable"])? }
    if !p.beside {
        // The place every computer looks at, so the disk also starts in another one.
        inside(&["grub-install", "--target=x86_64-efi", "--efi-directory=/efi", "--removable", "--no-nvram"])?;
        inside(&["grub-install", "--target=i386-pc", &p.disk])?;
    }
    // The stick holds a start file for Macs, which would stay in the menu as "Mac OS X".
    let from = output("findmnt", &["-no", "SOURCE", "/run/archiso/bootmnt"]);
    let stick = output("lsblk", &["-nrspo", "NAME,TYPE", from.trim()]).lines().find_map(|l| l.strip_suffix(" disk").map(partitions)).unwrap_or_default();
    let skip: Vec<String> = stick.iter().map(|d| output("grub-probe", &["--target=fs_uuid", "--device", d]).trim().to_owned()).filter(|u| !u.is_empty()).collect();
    inside(&["env", &format!("GRUB_OS_PROBER_SKIP_LIST={}", skip.join(" ")), "grub-mkconfig", "-o", "/boot/grub/grub.cfg"])?;
    say(99, "Finishing");
    run("sync", &[])
}

/// Copies the system from the stick. The image says how many files that is.
fn copy() -> Res {
    say(4, "Copying the system");
    let all = fs::read_to_string(format!("{FROM}/usr/share/fable-live/files")).ok().and_then(|t| t.trim().parse::<usize>().ok()).unwrap_or(300_000).max(1);
    let mut c = Command::new("cp").args(["-av", "--", &format!("{FROM}/."), ROOT]).env("LC_ALL", "C.UTF-8").stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let mut errors = c.stderr.take().ok_or("cp has no output")?;
    let words = std::thread::spawn(move || { let mut s = String::new(); let _ = errors.read_to_string(&mut s); s });
    let mut last = 4;
    for (i, _) in BufReader::new(c.stdout.take().ok_or("cp has no output")?).split(b'\n').enumerate() {
        let now = 4 + 67 * i.min(all) / all;
        if now != last { last = now; say(now, "Copying the system") }
    }
    let ok = c.wait().is_ok_and(|s| s.success());
    let words = words.join().unwrap_or_default();
    eprint!("{words}");
    if ok { Ok(()) } else { Err(format!("Copying stopped. {}", words.lines().last().unwrap_or(""))) }
}

fn fstab(system: &str, esp: &str) -> String {
    let mut t = String::from("# <file system> <dir> <type> <options> <dump> <pass>\n");
    for (part, at) in PARTS.iter().filter(|x| x.0 != "@undo") { t += &format!("UUID={system} /{at} btrfs rw,{HOW},subvol=/{part} 0 0\n") }
    t + &format!("UUID={esp} /efi vfat rw,noatime,umask=0077,nofail 0 2\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn writes_the_table_of_places() {
        let t = fstab("aaa", "BBB");
        assert!(t.contains("UUID=aaa / btrfs rw,noatime,compress=zstd:1,subvol=/@ 0 0\n") && t.contains("UUID=aaa /var/log btrfs") && t.contains("UUID=BBB /efi vfat") && !t.contains("@undo"));
    }
    /// Works on files that stand for disks: nothing here touches a real one.
    #[test] fn divides_disks() {
        let f = std::env::temp_dir().join(format!("fable-disk-{}", std::process::id()));
        let path = f.to_str().unwrap();
        fs::File::create(&f).unwrap().set_len(4 << 30).unwrap();
        feed("sfdisk", &[path], WHOLE).unwrap();
        let list = |p: &str| output("sfdisk", &["-d", p]);
        assert_eq!(list(path).matches("start=").count(), 3);
        feed("sfdisk", &[path], "label: gpt\nsize=1GiB, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B\n").unwrap();
        let old = list(path);
        let first = old.lines().last().unwrap();
        feed("sfdisk", &["--append", "--no-reread", path], &beside(&Disk { gap: (2_099_200, 4_194_304), ..Default::default() })).unwrap();
        let new = list(path);
        assert!(new.contains(first) && new.contains("start=     2099200, size=     4194304"), "{new}");
        fs::remove_file(&f).unwrap();
    }
}
