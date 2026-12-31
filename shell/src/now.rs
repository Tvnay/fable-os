//! Date and time in the user's language. The shell and the lock screen both use it.
use std::time::{Duration, Instant};

/// Local time from the C library, which knows the user's timezone and language.
pub struct Now {
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub day: i32,
    /// 0 is Sunday.
    pub weekday: i32,
    pub month_days: i32,
    tm: libc::tm,
}

impl Now {
    pub fn get() -> Self {
        let (tm, month_days) = unsafe {
            let t = libc::time(std::ptr::null_mut());
            let mut tm: libc::tm = std::mem::zeroed();
            libc::localtime_r(&t, &mut tm);
            // Day 0 of the next month is the last day of this one.
            let mut end = tm;
            (end.tm_mday, end.tm_mon, end.tm_hour, end.tm_isdst) = (0, tm.tm_mon + 1, 12, -1);
            libc::mktime(&mut end);
            (tm, end.tm_mday)
        };
        Now { hour: tm.tm_hour as u32, minute: tm.tm_min as u32, second: tm.tm_sec as u32, day: tm.tm_mday, weekday: tm.tm_wday, month_days, tm }
    }
    pub fn format(&self, f: &std::ffi::CStr) -> String {
        let mut b = [0u8; 128];
        let n = unsafe { libc::strftime(b.as_mut_ptr().cast(), b.len(), f.as_ptr(), &self.tm) };
        String::from_utf8_lossy(&b[..n]).trim().to_owned()
    }
    /// The first letter of each day, Sunday first, and which of them the user's language starts the week with.
    pub fn week() -> ([String; 7], i32) {
        let letter = |i| unsafe { std::ffi::CStr::from_ptr(libc::nl_langinfo(libc::ABDAY_1 + i)) }.to_string_lossy().chars().next().map_or(String::new(), |c| c.to_uppercase().to_string());
        static FIRST: std::sync::OnceLock<i32> = std::sync::OnceLock::new();
        let first = *FIRST.get_or_init(|| {
            let o = std::process::Command::new("locale").args(["week-1stday", "first_weekday"]).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
            first_day(&o)
        });
        (std::array::from_fn(|i| letter(i as i32)), first)
    }
    /// The time the way the user's language writes it, 12 or 24 hours.
    pub fn clock(&self) -> String {
        let f = unsafe { std::ffi::CStr::from_ptr(libc::nl_langinfo(libc::T_FMT)) }.to_string_lossy().into_owned();
        let twelve = ["%I", "%l", "%r", "%p", "%P"].iter().any(|x| f.contains(x));
        self.format(if twelve { c"%-I:%M %p" } else { c"%H:%M" })
    }
}

pub fn until_next_minute(now: &Now) -> Instant {
    Instant::now() + Duration::from_secs(60 - now.second.min(59) as u64)
}

/// The C library names a day that starts a week, 1997-11-30 (a Sunday) or the day after, and counts from there.
fn first_day(text: &str) -> i32 {
    let mut l = text.lines();
    let monday = l.next() == Some("19971201");
    (l.next().and_then(|n| n.parse::<i32>().ok()).unwrap_or(1) - 1 + monday as i32).rem_euclid(7)
}

#[cfg(test)]
mod tests {
    #[test]
    fn finds_the_first_day_of_the_week() {
        assert_eq!(["19971130\n1", "19971130\n2", "19971201\n1", "19971130\n7", ""].map(super::first_day), [0, 1, 1, 6, 0]);
    }
}
