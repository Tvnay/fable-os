//! The login hands the password over through the kernel's keyring: only this user can read it, it never touches a disk, and it is
//! gone once taken or after two minutes.
use libc::{c_long, syscall};
use std::ffi::CStr;
use zeroize::Zeroizing;

const KIND: &CStr = c"user";
const NAME: &CStr = c"fable-wallet";
/// The keyring that all logins of one user share.
const USERS: c_long = -4;
const SETPERM: c_long = 5;
const SEARCH: c_long = 10;
const READ: c_long = 11;
const TIMEOUT: c_long = 15;
const INVALIDATE: c_long = 21;

/// Only makes system calls, because the login page runs it in a fresh copy of itself.
#[allow(dead_code)]
pub fn give(password: &[u8]) -> bool {
    unsafe {
        let key = syscall(libc::SYS_add_key, KIND.as_ptr(), NAME.as_ptr(), password.as_ptr(), password.len(), USERS);
        // Its owner may view, read, write, find and change it; nobody else anything.
        key > 0 && syscall(libc::SYS_keyctl, SETPERM, key, 0x3f3f0000 as c_long) == 0 && syscall(libc::SYS_keyctl, TIMEOUT, key, 120 as c_long) == 0
    }
}

#[allow(dead_code)]
pub fn take() -> Option<Zeroizing<Vec<u8>>> {
    unsafe {
        let key = syscall(libc::SYS_keyctl, SEARCH, USERS, KIND.as_ptr(), NAME.as_ptr(), 0 as c_long);
        if key <= 0 {
            return None;
        }
        let mut b = Zeroizing::new(vec![0; 4096]);
        let n = syscall(libc::SYS_keyctl, READ, key, b.as_mut_ptr(), b.len());
        syscall(libc::SYS_keyctl, INVALIDATE, key);
        let n = usize::try_from(n).ok().filter(|n| (1..=b.len()).contains(n))?;
        b.truncate(n);
        Some(b)
    }
}
