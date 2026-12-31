//! A password in memory, for the lock screen, the login page and the password prompt.

/// The password while it is typed. It never moves in memory and is wiped afterwards.
pub struct Secret(pub Vec<u8>);
impl Secret {
    pub const MOST: usize = 500;
    pub fn new() -> Self {
        let s = Secret(Vec::with_capacity(Self::MOST + 1));
        // Keeps the password out of the swap file.
        unsafe { libc::mlock(s.0.as_ptr().cast(), s.0.capacity()) };
        s
    }
    pub fn push(&mut self, s: &str) {
        if !s.chars().any(char::is_control) && self.0.len() + s.len() <= Self::MOST {
            self.0.extend_from_slice(s.as_bytes());
        }
    }
    /// Takes away one letter, which can be several bytes.
    pub fn pop(&mut self) {
        while let Some(b) = self.0.pop() {
            // The byte is still there behind the end.
            self.0.push(0);
            self.0.pop();
            if b & 0xc0 != 0x80 {
                break;
            }
        }
    }
    pub fn letters(&self) -> usize {
        self.0.iter().filter(|b| **b & 0xc0 != 0x80).count()
    }
    pub fn wipe(&mut self) {
        for b in &mut self.0 {
            unsafe { std::ptr::write_volatile(b, 0) }
        }
        self.0.clear();
    }
}
impl Drop for Secret {
    fn drop(&mut self) {
        self.wipe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_and_wipes_the_password() {
        let mut s = Secret::new();
        let place = s.0.as_ptr();
        ["a", "é", "€", "\n"].iter().for_each(|t| s.push(t));
        assert_eq!((s.letters(), s.0.len()), (3, 6));
        s.pop();
        assert_eq!(s.0, "aé".as_bytes());
        s.push(&"x".repeat(Secret::MOST));
        assert_eq!(s.letters(), 2, "too long is not taken");
        (0..5).for_each(|_| s.pop());
        assert_eq!(s.letters(), 0);
        s.push("secret");
        s.wipe();
        assert_eq!(unsafe { std::slice::from_raw_parts(place, 6) }, [0; 6]);
        assert_eq!(s.0.as_ptr(), place, "it never moved");
    }
}
