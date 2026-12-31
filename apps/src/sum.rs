//! Works out what was typed: 2+3×4, 200+10%, √9, 5!, 2π, sin(30) in degrees.

struct Read<'a> { c: std::iter::Peekable<std::str::Chars<'a>>, deep: usize }
type Res<T = f64> = Result<T, &'static str>;
const BAD: &str = "This is not finished";

pub fn work_out(s: &str) -> Res {
    let mut r = Read { c: s.chars().peekable(), deep: 0 };
    let v = r.sum()?;
    if r.c.next().is_some() { return Err("I cannot read this") }
    if v.is_nan() { Err("There is no answer") } else if v.is_infinite() { Err("Too large") } else { Ok(v) }
}
impl Read<'_> {
    fn next_is(&mut self, any: &str) -> Option<char> { while self.c.next_if(|c| c.is_whitespace()).is_some() {} self.c.next_if(|c| any.contains(*c)) }
    fn sum(&mut self) -> Res {
        self.deep += 1;
        if self.deep > 60 { return Err("Too many brackets") }
        let mut a = self.product()?.0;
        while let Some(op) = self.next_is("+-−") {
            let (b, percent) = self.product()?;
            // 200 + 10% is a tenth more, as on every pocket calculator.
            let b = if percent { a * b } else { b };
            a = if op == '+' { a + b } else { a - b };
        }
        self.deep -= 1;
        Ok(a)
    }
    /// The value, and whether it is nothing but a percentage.
    fn product(&mut self) -> Res<(f64, bool)> {
        let (mut a, mut percent) = self.signed()?;
        loop {
            if self.next_is("*×·").is_some() { a *= self.signed()?.0 }
            else if self.next_is("/÷:").is_some() { let b = self.signed()?.0; if b == 0. { return Err("Nothing can be divided by 0") } a /= b }
            // 2π and 3(4+1)
            else if self.c.peek().is_some_and(|c| *c == '(' || *c == '√' || c.is_alphabetic()) { a *= self.signed()?.0 }
            else { return Ok((a, percent)) }
            percent = false;
        }
    }
    fn signed(&mut self) -> Res<(f64, bool)> {
        let mut minus = false;
        while let Some(s) = self.next_is("+-−") { minus ^= s != '+' }
        let (v, p) = self.power()?;
        Ok((if minus { -v } else { v }, p))
    }
    fn power(&mut self) -> Res<(f64, bool)> {
        let (a, p) = self.value()?;
        if self.next_is("^").is_none() { return Ok((a, p)) }
        self.deep += 1;
        if self.deep > 60 { return Err("Too large") }
        let v = a.powf(self.signed()?.0);
        self.deep -= 1;
        Ok((v, false))
    }
    fn value(&mut self) -> Res<(f64, bool)> {
        let mut v = self.first()?;
        let mut percent = false;
        while let Some(c) = self.next_is("%!") {
            if c == '%' { v /= 100.; percent = true; continue }
            if v < 0. || v.fract() != 0. { return Err("! needs a whole number") }
            if v > 170. { return Err("Too large") }
            v = (1..=v as u32).map(f64::from).product();
            percent = false;
        }
        Ok((v, percent))
    }
    fn first(&mut self) -> Res {
        if self.next_is("(").is_some() { return self.inside() }
        if self.next_is("√").is_some() { return Ok(self.value()?.0.sqrt()) }
        let mut n = String::new();
        while let Some(c) = self.c.next_if(|c| c.is_ascii_digit() || *c == '.' || *c == ',') { if c != ',' { n.push(c) } }
        if !n.is_empty() {
            // 1.5e-7, which is how very small answers are written.
            let mut ahead = self.c.clone();
            if ahead.next() == Some('e') {
                let sign = ahead.next_if(|c| "+-−".contains(*c));
                if ahead.peek().is_some_and(|c| c.is_ascii_digit()) {
                    n.push('e');
                    if sign.is_some_and(|s| s != '+') { n.push('-') }
                    while let Some(c) = ahead.next_if(char::is_ascii_digit) { n.push(c) }
                    self.c = ahead;
                }
            }
            return n.parse().map_err(|_| "This is not a number");
        }
        let mut word = String::new();
        while let Some(c) = self.c.next_if(|c| c.is_alphabetic()) { word.push(c); if word == "π" { break } }
        let f: fn(f64) -> f64 = match word.as_str() {
            "" => return Err(BAD),
            "π" | "pi" => return Ok(std::f64::consts::PI),
            "e" => return Ok(std::f64::consts::E),
            "sqrt" => f64::sqrt, "ln" => f64::ln, "log" => f64::log10, "abs" => f64::abs,
            // Exact where the answer is, so sin(180) is 0.
            "sin" => |d| if d % 180. == 0. { 0. } else { d.to_radians().sin() },
            "cos" => |d| if (d - 90.) % 180. == 0. { 0. } else { d.to_radians().cos() },
            "tan" => |d| if d % 180. == 0. { 0. } else if (d - 90.) % 180. == 0. { f64::NAN } else { d.to_radians().tan() },
            _ => return Err("I do not know this word"),
        };
        if self.next_is("(").is_none() { return Err("A ( is missing") }
        Ok(f(self.inside()?))
    }
    /// After "(". A missing ")" at the end is fine.
    fn inside(&mut self) -> Res {
        let v = self.sum()?;
        if self.next_is(")").is_none() && self.c.peek().is_some() { return Err("A ) is missing") }
        Ok(v)
    }
}

/// Twelve digits, which hides that computers cannot write 0.1 exactly.
pub fn write(v: f64) -> String {
    if v == 0. { return "0".into() }
    let whole = v.abs().log10().floor() as i32 + 1;
    let cut = |s: String| if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_owned() } else { s };
    if !(-7..=16).contains(&whole) {
        let s = format!("{v:.11e}");
        let (n, e) = s.split_once('e').unwrap_or((&s, "0"));
        return format!("{}e{e}", cut(n.into())).replace('-', "−");
    }
    let s = cut(format!("{:.*}", (12 - whole).clamp(0, 20) as usize, v));
    if s == "-0" { "0".into() } else { s.replace('-', "−") }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn is(s: &str) -> String { work_out(s).map(write).unwrap_or_else(|e| e.into()) }
    #[test] fn calculates() {
        for (s, r) in [("2+3×4", "14"), ("0.1+0.2", "0.3"), ("-2^2", "−4"), ("2^3^2", "512"), ("200+10%", "220"), ("200×10%", "20"), ("50%", "0.5"), ("2π", "6.28318530718"), ("3(4+1)", "15"), ("√9+1", "4"), ("5!", "120"), ("sin(30)", "0.5"), ("sin(180)", "0"), ("cos(90)", "0"), ("(2+3", "5"), ("8÷2÷2", "2"), ("7−−2", "9"), ("1,000+1", "1001"), ("log(1000)", "3"), ("2^-1", "0.5"), ("1.5e-9×2", "3e−9"), ("3e−9×2", "6e−9"), ("10^20", "1e20"), ("999999999999999+1", "1000000000000000"), ("1−1", "0"), ("2e", "5.43656365692")] { assert_eq!(is(s), r, "{s}") }
    }
    #[test] fn says_what_is_wrong() {
        for (s, r) in [("1÷0", "Nothing can be divided by 0"), ("2+", BAD), ("√−1", BAD), ("√(−1)", "There is no answer"), ("tan(90)", "There is no answer"), ("999!", "Too large"), ("1.2.3", "This is not a number"), ("foo(1)", "I do not know this word"), ("2)", "I cannot read this")] { assert_eq!(is(s), r, "{s}") }
        assert!(work_out(&"(".repeat(9999)).is_err() && work_out(&"2^".repeat(9999)).is_err());
    }
}
