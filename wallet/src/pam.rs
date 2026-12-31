//! pam_fable_wallet.so: passes the login password on to the wallet. It never decides about the login and never stops it.
mod hand;

use libc::{c_char, c_int, c_void};
use std::{ffi::CStr, ptr::null_mut};

const SUCCESS: c_int = 0;
const IGNORE: c_int = 25;
const AUTHTOK: c_int = 6;
const NAME: &CStr = c"fable-wallet";

#[link(name = "pam")]
unsafe extern "C" {
    fn pam_get_item(h: *mut c_void, item: c_int, to: *mut *const c_void) -> c_int;
    fn pam_get_user(h: *mut c_void, to: *mut *const c_char, prompt: *const c_char) -> c_int;
    fn pam_set_data(h: *mut c_void, name: *const c_char, data: *mut c_void, end: extern "C" fn(*mut c_void, *mut c_void, c_int)) -> c_int;
    fn pam_get_data(h: *mut c_void, name: *const c_char, to: *mut *const c_void) -> c_int;
}

extern "C" fn wipe(_: *mut c_void, data: *mut c_void, _: c_int) {
    if !data.is_null() {
        unsafe {
            libc::explicit_bzero(data, libc::strlen(data.cast()));
            libc::free(data)
        }
    }
}

/// Keeps the password until the desktop starts.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pam_sm_authenticate(h: *mut c_void, _: c_int, _: c_int, _: *const *const c_char) -> c_int {
    unsafe {
        let mut word = std::ptr::null();
        if pam_get_item(h, AUTHTOK, &mut word) == SUCCESS && !word.is_null() && *word.cast::<c_char>() != 0 {
            let copy = libc::strdup(word.cast());
            if !copy.is_null() && pam_set_data(h, NAME.as_ptr(), copy.cast(), wipe) != SUCCESS {
                wipe(null_mut(), copy.cast(), 0)
            }
        }
    }
    IGNORE
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pam_sm_open_session(h: *mut c_void, _: c_int, _: c_int, _: *const *const c_char) -> c_int {
    unsafe {
        let (mut word, mut user) = (std::ptr::null(), std::ptr::null());
        if pam_get_data(h, NAME.as_ptr(), &mut word) != SUCCESS || word.is_null() || pam_get_user(h, &mut user, std::ptr::null()) != SUCCESS || user.is_null() {
            return IGNORE;
        }
        let who = libc::getpwnam(user);
        if who.is_null() || (*who).pw_uid == 0 {
            return IGNORE;
        }
        let (uid, gid) = ((*who).pw_uid, (*who).pw_gid);
        // The keyring belongs to whoever adds to it, so a short-lived copy becomes that person first.
        match libc::fork() {
            0 => {
                let fine = libc::setgroups(0, std::ptr::null()) == 0 && libc::setresgid(gid, gid, gid) == 0 && libc::setresuid(uid, uid, uid) == 0;
                let fine = fine && hand::give(CStr::from_ptr(word.cast()).to_bytes());
                libc::_exit(!fine as c_int)
            }
            pid if pid > 0 => drop(libc::waitpid(pid, null_mut(), 0)),
            _ => {}
        }
        pam_set_data(h, NAME.as_ptr(), null_mut(), wipe);
    }
    IGNORE
}

#[unsafe(no_mangle)]
pub extern "C" fn pam_sm_setcred(_: *mut c_void, _: c_int, _: c_int, _: *const *const c_char) -> c_int {
    IGNORE
}
#[unsafe(no_mangle)]
pub extern "C" fn pam_sm_close_session(_: *mut c_void, _: c_int, _: c_int, _: *const *const c_char) -> c_int {
    IGNORE
}
