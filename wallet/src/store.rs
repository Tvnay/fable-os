//! The wallet's file: one readable line, then everything else encrypted. XChaCha20-Poly1305 with a key that Argon2id makes from the password.
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, aead::{Aead, Payload}};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
use zeroize::{Zeroize, Zeroizing};

pub type Attributes = BTreeMap<String, String>;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Item {
    pub id: u64,
    pub label: String,
    pub attributes: Attributes,
    pub secret: Vec<u8>,
    pub kind: String,
    pub created: u64,
    pub modified: u64,
}
impl Drop for Item {
    fn drop(&mut self) {
        self.secret.zeroize()
    }
}

/// The readable line. Changing any of it makes the rest unreadable, because it is signed along.
#[derive(Serialize, Deserialize, Clone)]
struct Head {
    fable_wallet: u32,
    memory: u32,
    rounds: u32,
    salt: [u8; 16],
    nonce: [u8; 24],
    /// Fingerprints of the attributes, so that a locked wallet can say what it has. A program told "nothing" would make a new key
    /// and lose what the old one protects.
    index: Vec<(u64, Vec<[u8; 32]>)>,
    /// KDE's wallet has been copied.
    imported: bool,
}

struct Open {
    key: Zeroizing<[u8; 32]>,
    items: Vec<Item>,
}

pub struct Store {
    path: PathBuf,
    head: Option<Head>,
    open: Option<Open>,
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    getrandom::fill(&mut b).expect("the system gives no random numbers");
    b
}
fn bad(e: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e.to_string())
}

impl Head {
    fn new() -> Self {
        Head { fable_wallet: 1, memory: 64 * 1024, rounds: 3, salt: random(), nonce: [0; 24], index: vec![], imported: false }
    }
    fn key(&self, password: &[u8]) -> io::Result<Zeroizing<[u8; 32]>> {
        // A changed file must not use up the memory.
        if self.memory > 1024 * 1024 || self.rounds > 64 {
            return Err(bad("the wallet asks for too much memory"));
        }
        let mut key = Zeroizing::new([0; 32]);
        let p = Params::new(self.memory, self.rounds, 1, Some(32)).map_err(bad)?;
        Argon2::new(Algorithm::Argon2id, Version::V0x13, p).hash_password_into(password, &self.salt, &mut *key).map_err(bad)?;
        Ok(key)
    }
    fn print(&self, k: &str, v: &str) -> [u8; 32] {
        let mut h = Sha256::new();
        for part in [&self.salt[..], &(k.len() as u64).to_le_bytes(), k.as_bytes(), normal(k, v).as_bytes()] {
            h.update(part)
        }
        h.finalize().into()
    }
}

/// Chromium's relatives write their name with or without a capital.
fn normal(k: &str, v: &str) -> String {
    if k == "application" { v.to_lowercase() } else { v.into() }
}
pub fn fits(has: &Attributes, wanted: &Attributes) -> bool {
    wanted.iter().all(|(k, v)| has.get(k).is_some_and(|h| normal(k, h) == normal(k, v)))
}

impl Store {
    /// Reads the readable line. A file that cannot be understood is an error, never an empty wallet.
    pub fn load(path: &Path) -> io::Result<Self> {
        let head = match fs::read(path) {
            Ok(b) => Some(split(&b)?.0),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        Ok(Store { path: path.into(), head, open: None })
    }
    pub fn exists(&self) -> bool {
        self.head.is_some()
    }
    pub fn locked(&self) -> bool {
        self.open.is_none()
    }
    pub fn lock(&mut self) {
        self.open = None
    }

    /// Opens the wallet, or makes it when there is none. False: the password is wrong.
    pub fn unlock(&mut self, password: &[u8]) -> io::Result<bool> {
        if password.is_empty() {
            return Ok(false);
        }
        if self.head.is_none() {
            let head = Head::new();
            self.open = Some(Open { key: head.key(password)?, items: vec![] });
            self.head = Some(head);
            self.save().inspect_err(|_| (self.head, self.open) = (None, None))?;
            return Ok(true);
        }
        let bytes = fs::read(&self.path)?;
        let (head, line, secret) = split(&bytes)?;
        let key = head.key(password)?;
        let Ok(text) = XChaCha20Poly1305::new((&*key).into()).decrypt((&head.nonce).into(), Payload { msg: secret, aad: line }) else { return Ok(false) };
        let text = Zeroizing::new(text);
        self.open = Some(Open { key, items: serde_json::from_slice(&text).map_err(bad)? });
        self.head = Some(head);
        Ok(true)
    }

    /// Encrypts an open wallet with another password.
    pub fn change(&mut self, password: &[u8]) -> io::Result<()> {
        let imported = self.imported();
        let (Some(open), false) = (&mut self.open, password.is_empty()) else { return Err(bad("the wallet is locked")) };
        let head = Head { imported, ..Head::new() };
        let (old_key, old_head) = (std::mem::replace(&mut open.key, head.key(password)?), self.head.replace(head));
        self.save().inspect_err(|_| {
            self.open.as_mut().unwrap().key = old_key;
            self.head = old_head;
        })
    }

    pub fn items(&self) -> &[Item] {
        self.open.as_ref().map_or(&[], |o| &o.items)
    }
    pub fn imported(&self) -> bool {
        self.head.as_ref().is_some_and(|h| h.imported)
    }
    pub fn ids(&self) -> Vec<u64> {
        self.head.iter().flat_map(|h| &h.index).map(|i| i.0).collect()
    }
    /// Which items have these attributes. Works while locked, too.
    pub fn search(&self, wanted: &Attributes) -> Vec<u64> {
        if self.open.is_some() {
            return self.items().iter().filter(|i| fits(&i.attributes, wanted)).map(|i| i.id).collect();
        }
        let Some(h) = &self.head else { return vec![] };
        let prints: Vec<_> = wanted.iter().map(|(k, v)| h.print(k, v)).collect();
        h.index.iter().filter(|(_, has)| prints.iter().all(|p| has.contains(p))).map(|i| i.0).collect()
    }

    /// Changes the contents and writes them. What cannot be written is taken back, so nobody believes it was kept.
    pub fn edit<T>(&mut self, change: impl FnOnce(&mut Vec<Item>) -> T) -> io::Result<T> {
        let Some(o) = &mut self.open else { return Err(bad("the wallet is locked")) };
        let before = o.items.clone();
        let out = change(&mut o.items);
        self.save().inspect_err(|_| self.open.as_mut().unwrap().items = before)?;
        Ok(out)
    }
    pub fn mark_imported(&mut self) -> io::Result<()> {
        let (Some(h), Some(_)) = (&mut self.head, &self.open) else { return Err(bad("the wallet is locked")) };
        h.imported = true;
        self.save()
    }

    fn save(&mut self) -> io::Result<()> {
        let (Some(open), Some(head)) = (&self.open, &mut self.head) else { return Err(bad("the wallet is locked")) };
        // A nonce may never be used twice with one key; 24 random bytes are enough to be sure.
        head.nonce = random();
        head.index = open.items.iter().map(|i| (i.id, i.attributes.iter().map(|(k, v)| head.print(k, v)).collect())).collect();
        let text = Zeroizing::new(serde_json::to_vec(&open.items)?);
        let line = serde_json::to_vec(head)?;
        let secret = XChaCha20Poly1305::new((&*open.key).into()).encrypt((&head.nonce).into(), Payload { msg: &text, aad: &line }).map_err(bad)?;
        let dir = self.path.parent().ok_or_else(|| bad("no folder"))?;
        fs::create_dir_all(dir)?;
        let part = self.path.with_extension("part");
        let _ = fs::remove_file(&part);
        let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&part)?;
        f.write_all(&[&line[..], b"\n", &secret].concat())?;
        f.sync_all()?;
        // The version before stays beside it.
        let old = self.path.with_extension("old");
        if self.path.exists() {
            let _ = fs::remove_file(&old);
            fs::hard_link(&self.path, &old)?;
        }
        fs::rename(&part, &self.path)?;
        fs::File::open(dir)?.sync_all()
    }
}

fn split(b: &[u8]) -> io::Result<(Head, &[u8], &[u8])> {
    let end = b.iter().position(|c| *c == b'\n').ok_or_else(|| bad("the wallet file is damaged"))?;
    let head: Head = serde_json::from_slice(&b[..end]).map_err(|_| bad("the wallet file is damaged"))?;
    if head.fable_wallet != 1 {
        return Err(bad("the wallet is from a newer version"));
    }
    Ok((head, &b[..end], &b[end + 1..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn at(pairs: &[(&str, &str)]) -> Attributes {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }
    fn item(id: u64, a: &[(&str, &str)], secret: &str) -> Item {
        Item { id, label: "x".into(), attributes: at(a), secret: secret.into(), kind: "text/plain".into(), created: 1, modified: 1 }
    }
    fn place(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("fable-wallet-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d.join("wallet")
    }

    #[test]
    fn keeps_what_it_was_given() {
        let p = place("keeps");
        let mut s = Store::load(&p).unwrap();
        assert!(!s.exists() && !s.unlock(b"").unwrap() && s.unlock(b"right").unwrap());
        s.edit(|i| i.push(item(1, &[("application", "Claude"), ("n", "1")], "hunter2"))).unwrap();
        s.edit(|i| i.push(item(2, &[("application", "brave")], "other"))).unwrap();
        let file = fs::read(&p).unwrap();
        let shows = |b: &[u8], t: &str| b.windows(t.len()).any(|w| w == t.as_bytes());
        assert!(!["hunter2", "Claude", "claude", "brave"].iter().any(|t| shows(&file, t)), "nothing readable in the file");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);

        let mut s = Store::load(&p).unwrap();
        assert!(s.locked() && s.items().is_empty());
        // Locked, it still knows what it has.
        assert_eq!((s.search(&at(&[("application", "claude")])), s.search(&at(&[("application", "firefox")])), s.search(&at(&[]))), (vec![1], vec![], vec![1, 2]));
        assert!(s.search(&at(&[("n", "1"), ("application", "brave")])).is_empty());
        assert!(s.edit(|i| i.clear()).is_err(), "a locked wallet cannot be changed");
        assert!(!s.unlock(b"wrong").unwrap() && s.locked());
        assert!(s.unlock(b"right").unwrap());
        assert_eq!((s.items()[0].secret.as_slice(), s.search(&at(&[("application", "CLAUDE")]))), (&b"hunter2"[..], vec![1]));

        s.mark_imported().unwrap();
        s.change(b"new").unwrap();
        let mut s = Store::load(&p).unwrap();
        assert!(!s.unlock(b"right").unwrap() && s.unlock(b"new").unwrap());
        assert!(s.items().len() == 2 && s.imported());
    }

    #[test]
    fn notices_changes_and_never_starts_over() {
        let p = place("damage");
        let mut s = Store::load(&p).unwrap();
        s.unlock(b"pw").unwrap();
        s.edit(|i| i.push(item(1, &[("a", "b")], "s"))).unwrap();
        let good = fs::read(&p).unwrap();
        for at in [good.len() - 1, good.iter().position(|c| *c == b'\n').unwrap() + 3] {
            let mut b = good.clone();
            b[at] ^= 1;
            fs::write(&p, b).unwrap();
            assert!(!Store::load(&p).unwrap().unlock(b"pw").unwrap());
        }
        // The readable line is signed along.
        let text = String::from_utf8_lossy(&good).into_owned();
        let at = text.find("\"index\":[[1").unwrap() + 10;
        let mut b = good.clone();
        b[at] = b'7';
        fs::write(&p, b).unwrap();
        assert!(!Store::load(&p).unwrap().unlock(b"pw").unwrap());
        for broken in [&b""[..], b"no wallet", b"{}\nx"] {
            fs::write(&p, broken).unwrap();
            assert!(Store::load(&p).is_err());
        }
        // The version before is still there.
        assert!(Store::load(&p.with_extension("old")).unwrap().unlock(b"pw").unwrap());
    }

    #[test]
    fn takes_back_what_it_cannot_write() {
        let p = place("full");
        let mut s = Store::load(&p).unwrap();
        s.unlock(b"pw").unwrap();
        fs::remove_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p.parent().unwrap(), "in the way").unwrap();
        assert!(s.edit(|i| i.push(item(1, &[], "s"))).is_err());
        assert!(s.items().is_empty());
        fs::remove_file(p.parent().unwrap()).unwrap();
    }
}
