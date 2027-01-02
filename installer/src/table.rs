//! The table of partitions a person puts together. The window edits it, the part that runs as root checks it against the disk and writes it.
use super::{Disk, MB, NEED, bytes};
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq)]
pub enum Use {
    /// A partition that is there and stays, perhaps smaller.
    Keep(String),
    /// New: Fable OS itself, the part computers start from, and room for files every system can read.
    System,
    Boot,
    Storage,
}
/// A piece of the disk, in bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct Part { pub start: u64, pub size: u64, pub what: Use }
impl Part {
    pub fn end(&self) -> u64 { self.start + self.size }
    pub fn json(&self) -> Value {
        let (what, path) = match &self.what { Use::Keep(p) => ("keep", p.as_str()), Use::System => ("system", ""), Use::Boot => ("boot", ""), Use::Storage => ("storage", "") };
        json!({"start": self.start, "size": self.size, "what": what, "path": path})
    }
    pub fn read(v: &Value) -> Option<Part> {
        let what = match v["what"].as_str()? { "keep" => Use::Keep(v["path"].as_str()?.into()), "system" => Use::System, "boot" => Use::Boot, "storage" => Use::Storage, _ => return None };
        Some(Part { start: v["start"].as_u64()?, size: v["size"].as_u64()?, what })
    }
}

/// A partition that is on the disk now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Old { pub path: String, pub start: u64, pub size: u64, pub fs: String, pub title: String, pub esp: bool }
impl Old {
    /// What can be made smaller without losing files.
    pub fn shrinks(&self) -> bool { ["ntfs", "ext4", "btrfs"].contains(&self.fs.as_str()) }
}

pub const BOOT: u64 = 512 * MB;

impl Disk {
    /// The table to start from. A disk with an old kind of table gets a new one, so nothing on it can stay.
    pub fn table(&self) -> Vec<Part> {
        if !self.gpt { return vec![] }
        self.parts.iter().map(|o| Part { start: o.start, size: o.size, what: Use::Keep(o.path.clone()) }).collect()
    }
    fn old(&self, path: &str) -> Option<&Old> { self.parts.iter().find(|o| o.path == path) }
    /// The partition that is there already for computers to start from, if it stays.
    pub fn boot(&self, table: &[Part]) -> Option<String> {
        table.iter().find_map(|p| match &p.what { Use::Keep(path) if self.old(path).is_some_and(|o| o.esp && o.fs == "vfat") => Some(path.clone()), _ => None })
    }
    pub fn check_table(&self, table: &[Part]) -> Result<(), String> {
        let no = |t: &str| Err(t.to_owned());
        let mut t: Vec<&Part> = table.iter().collect();
        t.sort_by_key(|p| p.start);
        if t.iter().any(|p| p.start.checked_add(p.size).is_none()) || t.windows(2).any(|w| w[0].end() > w[1].start) { return no("Two partitions overlap") }
        for (i, p) in t.iter().enumerate() {
            match &p.what {
                Use::Keep(path) => {
                    let Some(o) = self.old(path).filter(|o| self.gpt && o.start == p.start && p.size <= o.size && p.size > 0) else { return no("The disk has changed. Choose it again.") };
                    if p.size < o.size && !(o.shrinks() && p.size % MB == 0) { return Err(format!("{} cannot be made smaller", o.title)) }
                    if t[i + 1..].iter().any(|q| q.what == p.what) { return no("A partition is in the table twice") }
                }
                _ if p.start < MB || p.end() > self.size.saturating_sub(MB) || p.start % MB != 0 || p.size % MB != 0 || p.size < 100 * MB => return no("A new partition does not fit on the disk"),
                _ => {}
            }
        }
        let count = |u: Use| t.iter().filter(|p| p.what == u).count();
        if count(Use::System) != 1 { return no("Choose where Fable OS goes: select free space or a partition") }
        if t.iter().any(|p| p.what == Use::System && p.size < NEED) { return Err(format!("Fable OS needs at least {}", bytes(NEED))) }
        if count(Use::Boot) > 1 || (count(Use::Boot) == 0 && self.boot(table).is_none()) { return no("The computer needs one partition to start from") }
        Ok(())
    }
    /// What happens to the disk, for the person, and whether files are lost.
    pub fn changes(&self, table: &[Part]) -> (Vec<String>, bool) {
        let stays = |o: &Old| table.iter().find(|p| p.what == Use::Keep(o.path.clone()));
        let gone: Vec<String> = self.parts.iter().filter(|o| stays(o).is_none()).map(|o| format!("{} ({})", o.title, bytes(o.size))).collect();
        let mut l = vec![];
        if !gone.is_empty() { l.push(format!("DELETES {}.", gone.join(", "))) }
        for (o, p) in self.parts.iter().filter_map(|o| Some((o, stays(o)?))) {
            if p.size < o.size { l.push(format!("Makes {} smaller, from {} to {}. Its files stay.", o.title, bytes(o.size), bytes(p.size))) }
        }
        if l.iter().any(|x| x.starts_with("Makes")) { l.push("Copy important files somewhere else first: a power cut while a partition gets smaller can damage it.".into()) }
        for p in table { if let Some(n) = match p.what { Use::System => Some("Fable OS"), Use::Storage => Some("Storage"), _ => None } { l.push(format!("Adds {n}, {}.", bytes(p.size))) } }
        if self.parts.iter().any(|o| o.esp && stays(o).is_none()) && self.parts.iter().any(|o| stays(o).is_some()) { l.push("Other systems on this disk will not start any more, because the partition they start from is deleted.".into()) }
        (l, !gone.is_empty())
    }
}

/// The pieces between the partitions (start and size), in whole megabytes. The first and last megabyte hold the table.
pub fn gaps(mut taken: Vec<(u64, u64)>, size: u64) -> Vec<(u64, u64)> {
    taken.push((size.saturating_sub(MB), MB));
    taken.sort();
    let (mut from, mut out) = (MB, vec![]);
    for (start, len) in taken {
        let free = (start / MB * MB).saturating_sub(from);
        if free > 0 { out.push((from, free)) }
        from = from.max((start + len).div_ceil(MB) * MB);
    }
    out
}

/// The whole megabytes inside a partition that makes way for a new one: start and size.
pub fn inside(start: u64, size: u64, disk: u64) -> (u64, u64) {
    let from = start.div_ceil(MB) * MB;
    (from, ((start + size).min(disk.saturating_sub(MB)) / MB * MB).saturating_sub(from))
}

/// Puts Fable OS into a piece of free space, with a partition to start from in front of it when the disk has none. An earlier choice makes way.
pub fn place(disk: &Disk, table: &[Part], start: u64, size: u64) -> Result<Vec<Part>, String> {
    let mut t = table.to_vec();
    let boot = if disk.boot(&t).is_some() || t.iter().any(|p| p.what == Use::Boot) { 0 } else { BOOT };
    if size < NEED + boot { return Err(format!("Fable OS needs at least {}", bytes(NEED + boot))) }
    if boot > 0 { t.push(Part { start, size: boot, what: Use::Boot }) }
    t.push(Part { start: start + boot, size: size - boot, what: Use::System });
    t.sort_by_key(|p| p.start);
    Ok(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    const GB: u64 = 1 << 30;
    fn disk() -> Disk {
        let old = |n: u32, start, size, fs: &str, esp| Old { path: format!("/dev/sda{n}"), start, size, fs: fs.into(), title: format!("P{n}"), esp };
        Disk { path: "/dev/sda".into(), size: 200 * GB, gpt: true, parts: vec![old(1, MB, 300 * MB, "vfat", true), old(2, 301 * MB, 150 * GB, "ntfs", false), old(3, 151 * GB, 10 * GB, "BitLocker", false)], ..Default::default() }
    }
    #[test] fn only_takes_tables_that_fit_the_disk() {
        let d = disk();
        let good = place(&d, &d.table(), 162 * GB, 30 * GB).unwrap();
        assert_eq!((d.check_table(&good), good.len()), (Ok(()), 4), "starts from the partition that is there");
        let change = |f: &dyn Fn(&mut Vec<Part>)| { let mut t = good.clone(); f(&mut t); d.check_table(&t) };
        assert!(change(&|t| t[1].size = 60 * GB).is_ok(), "Windows smaller");
        assert!(change(&|t| t[2].size = 5 * GB).is_err(), "locked, so nobody can make it smaller");
        assert!(change(&|t| t[1].size = 151 * GB).is_err(), "larger");
        assert!(change(&|t| t[1].start += MB).is_err(), "moved");
        assert!(change(&|t| t[1].what = Use::Keep("/dev/sdb1".into())).is_err(), "of another disk");
        assert!(change(&|t| t[3].start = 155 * GB).is_err(), "on top of another");
        assert!(change(&|t| t[3].size = 60 * GB).is_err(), "past the end");
        assert!(change(&|t| t[3].size = 10 * GB).is_err(), "too small");
        assert!(change(&|t| t[3].start += 512).is_err(), "crooked");
        assert!(change(&|t| t[3].size = u64::MAX).is_err());
        assert!(change(&|t| drop(t.remove(0))).is_err(), "nothing to start from");
        assert!(change(&|t| drop(t.pop())).is_err(), "no Fable OS");
        assert!(d.check_table(&[]).is_err());
    }
    #[test] fn makes_a_start_partition_when_there_is_none() {
        let empty = Disk { size: 100 * GB, ..Default::default() };
        let t = place(&empty, &empty.table(), MB, 99 * GB).unwrap();
        assert_eq!(t.iter().map(|p| p.what.clone()).collect::<Vec<_>>(), [Use::Boot, Use::System]);
        assert_eq!(empty.check_table(&t), Ok(()));
        assert!(place(&empty, &[], MB, NEED).is_err());
        // An old table cannot keep anything.
        let old = Disk { gpt: false, ..disk() };
        assert!(old.table().is_empty() && old.check_table(&disk().table()).is_err());
    }
    #[test] fn erases_a_partition_in_place() {
        // It starts crooked and runs up to the end of the disk, as old tools left them.
        assert_eq!(inside(5 * MB + 512, 10 * MB, 15 * MB + 512), (6 * MB, 8 * MB));
        let d = disk();
        let mut t = place(&d, &d.table(), 162 * GB, 30 * GB).unwrap();
        let (start, size) = inside(t[1].start, t[1].size, d.size);
        t[1] = Part { start, size, what: Use::Storage };
        let (l, lost) = d.changes(&t);
        assert!(d.check_table(&t).is_ok() && lost && l[0].starts_with("DELETES P2") && l[1].starts_with("Adds Storage"), "{l:?}");
    }
    #[test] fn says_what_happens() {
        let d = disk();
        let mut t = place(&d, &d.table(), 162 * GB, 30 * GB).unwrap();
        assert_eq!(d.changes(&t), (vec!["Adds Fable OS, 32 GB.".into()], false));
        t[1].size = 60 * GB;
        t.remove(0);
        let (l, lost) = d.changes(&t);
        assert!(lost && l[0].starts_with("DELETES P1") && l[1].contains("P2 smaller") && l[2].contains("power cut") && l[4].contains("will not start"), "{l:?}");
        assert_eq!(t.iter().map(|p| Part::read(&p.json()).unwrap()).collect::<Vec<_>>(), t);
    }
    #[test] fn finds_the_gaps() {
        // Out of order, and one of them not on a whole megabyte.
        let parts = vec![(30 * GB, 5 * GB), (MB, 300 * MB + 512)];
        assert_eq!(gaps(parts, 40 * GB), [(302 * MB, 30 * GB - 302 * MB), (35 * GB, 5 * GB - MB)]);
        assert_eq!(gaps(vec![(MB, 10 * GB - 2 * MB)], 10 * GB), [], "full");
        assert_eq!(gaps(vec![], 10 * GB), [(MB, 10 * GB - 2 * MB)]);
    }
}
