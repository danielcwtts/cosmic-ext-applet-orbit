// SPDX-License-Identifier: GPL-3.0-only

//! Sums and unit conversions typed into the popup's search: "12*7",
//! "(3+4)^2", "15% of 80", "5 km in mi", "30°C to F".

/// What's typed, worked out: the number (to copy) and its unit, as
/// ("84", "") or ("3.10686", "mi"); None when it's neither.
/// `comma`: the region writes "1,5", so a comma is a decimal point too.
pub fn answer(query: &str, comma: bool) -> Option<(String, &'static str)> {
    let query = query.trim();
    if let Some((value, unit)) = convert(query, comma) {
        return Some((format(value, comma), unit));
    }
    let tokens = tokens(query, comma)?;
    // A number alone (or a minus before it) isn't a sum.
    if !tokens.iter().skip(1).any(|t| matches!(t, Tok::Op(_))) {
        return None;
    }
    let mut parser = Parser { tokens, at: 0 };
    let value = parser.sum()?;
    (parser.at == parser.tokens.len() && value.is_finite()).then(|| (format(value, comma), ""))
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tok {
    Num(f64),
    /// + - * / ^ ( ), 'm' modulo, 'p' percent.
    Op(char),
}

fn number(s: &str, comma: bool) -> Option<f64> {
    let s = if comma { s.replace(',', ".") } else { s.to_string() };
    s.parse().ok().filter(|v: &f64| v.is_finite())
}

fn tokens(s: &str, comma: bool) -> Option<Vec<Tok>> {
    let chars: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            _ if c.is_whitespace() => i += 1,
            '0'..='9' | '.' | ',' if c != ',' || comma => {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.' || (comma && chars[i] == ',')) {
                    i += 1;
                }
                out.push(Tok::Num(number(&chars[start..i].iter().collect::<String>(), comma)?));
            }
            '+' | '-' | '*' | '/' | '^' | '(' | ')' | '×' | '÷' => {
                out.push(Tok::Op(match c {
                    '×' => '*',
                    '÷' => '/',
                    _ => c,
                }));
                i += 1;
            }
            // A number or a bracket next: the remainder ("10 % 3"); else
            // a percent ("15% of 80", "50%*4").
            '%' => {
                let next = chars[i + 1..].iter().find(|c| !c.is_whitespace());
                let modulo = next.is_some_and(|c| c.is_ascii_digit() || *c == '(' || *c == '.');
                out.push(Tok::Op(if modulo { 'm' } else { 'p' }));
                i += 1;
            }
            _ if chars[i..].starts_with(&['o', 'f']) => {
                out.push(Tok::Op('*'));
                i += 2;
            }
            _ => return None,
        }
    }
    Some(out)
}

/// sum := product (± product)*; product := unary ((* / %) unary)*;
/// unary := -unary | power; power := percent (^ unary)?;
/// percent := atom %?; atom := number | (sum).
struct Parser {
    tokens: Vec<Tok>,
    at: usize,
}

impl Parser {
    fn peek(&self) -> Option<Tok> {
        self.tokens.get(self.at).copied()
    }

    fn eat(&mut self, op: char) -> bool {
        let found = self.peek() == Some(Tok::Op(op));
        self.at += found as usize;
        found
    }

    fn sum(&mut self) -> Option<f64> {
        let mut value = self.product()?;
        loop {
            if self.eat('+') {
                value += self.product()?;
            } else if self.eat('-') {
                value -= self.product()?;
            } else {
                return Some(value);
            }
        }
    }

    fn product(&mut self) -> Option<f64> {
        let mut value = self.unary()?;
        loop {
            if self.eat('*') {
                value *= self.unary()?;
            } else if self.eat('/') {
                value /= self.unary()?;
            } else if self.eat('m') {
                value %= self.unary()?;
            } else {
                return Some(value);
            }
        }
    }

    fn unary(&mut self) -> Option<f64> {
        if self.eat('-') {
            return Some(-self.unary()?);
        }
        if self.eat('+') {
            return self.unary();
        }
        self.power()
    }

    fn power(&mut self) -> Option<f64> {
        let base = self.percent()?;
        // Right to left: 2^3^2 is 2^9.
        if self.eat('^') { Some(base.powf(self.unary()?)) } else { Some(base) }
    }

    fn percent(&mut self) -> Option<f64> {
        let value = self.atom()?;
        Some(if self.eat('p') { value / 100.0 } else { value })
    }

    fn atom(&mut self) -> Option<f64> {
        match self.peek()? {
            Tok::Num(n) => {
                self.at += 1;
                Some(n)
            }
            Tok::Op('(') => {
                self.at += 1;
                let value = self.sum()?;
                // An unclosed bracket at the end: closed, as typing goes.
                (self.eat(')') || self.at == self.tokens.len()).then_some(value)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Length,
    Mass,
    Temperature,
    Volume,
    Time,
    Data,
}

/// A unit: its names, kind, shown name, and how it maps to its kind's
/// base: base = value * scale + offset.
struct Unit {
    names: &'static [&'static str],
    kind: Kind,
    shown: &'static str,
    scale: f64,
    offset: f64,
}

const fn unit(names: &'static [&'static str], kind: Kind, shown: &'static str, scale: f64) -> Unit {
    Unit { names, kind, shown, scale, offset: 0.0 }
}

const UNITS: &[Unit] = &[
    unit(&["km", "kilometer", "kilometers", "kilometre", "kilometres"], Kind::Length, "km", 1000.0),
    unit(&["m", "meter", "meters", "metre", "metres"], Kind::Length, "m", 1.0),
    unit(&["cm"], Kind::Length, "cm", 0.01),
    unit(&["mm"], Kind::Length, "mm", 0.001),
    unit(&["mi", "mile", "miles"], Kind::Length, "mi", 1609.344),
    unit(&["ft", "foot", "feet"], Kind::Length, "ft", 0.3048),
    unit(&["in", "inch", "inches"], Kind::Length, "in", 0.0254),
    unit(&["yd", "yard", "yards"], Kind::Length, "yd", 0.9144),
    unit(&["kg", "kilogram", "kilograms"], Kind::Mass, "kg", 1000.0),
    unit(&["g", "gram", "grams"], Kind::Mass, "g", 1.0),
    unit(&["lb", "lbs", "pound", "pounds"], Kind::Mass, "lb", 453.59237),
    unit(&["oz", "ounce", "ounces"], Kind::Mass, "oz", 28.349523125),
    unit(&["c", "celsius"], Kind::Temperature, "°C", 1.0),
    Unit { names: &["f", "fahrenheit"], kind: Kind::Temperature, shown: "°F", scale: 5.0 / 9.0, offset: -32.0 * 5.0 / 9.0 },
    Unit { names: &["k", "kelvin"], kind: Kind::Temperature, shown: "K", scale: 1.0, offset: -273.15 },
    unit(&["l", "liter", "liters", "litre", "litres"], Kind::Volume, "l", 1.0),
    unit(&["ml"], Kind::Volume, "ml", 0.001),
    unit(&["gal", "gallon", "gallons"], Kind::Volume, "gal", 3.785411784),
    unit(&["s", "sec", "second", "seconds"], Kind::Time, "s", 1.0),
    unit(&["min", "minute", "minutes"], Kind::Time, "min", 60.0),
    unit(&["h", "hr", "hour", "hours"], Kind::Time, "h", 3600.0),
    unit(&["d", "day", "days"], Kind::Time, "day", 86400.0),
    unit(&["b", "byte", "bytes"], Kind::Data, "B", 1.0),
    unit(&["kb"], Kind::Data, "KB", 1e3),
    unit(&["mb"], Kind::Data, "MB", 1e6),
    unit(&["gb"], Kind::Data, "GB", 1e9),
    unit(&["tb"], Kind::Data, "TB", 1e12),
    unit(&["kib"], Kind::Data, "KiB", 1024.0),
    unit(&["mib"], Kind::Data, "MiB", 1048576.0),
    unit(&["gib"], Kind::Data, "GiB", 1073741824.0),
    unit(&["tib"], Kind::Data, "TiB", 1099511627776.0),
];

fn find(name: &str) -> Option<&'static Unit> {
    let name = name.trim_start_matches('°').to_lowercase();
    UNITS.iter().find(|u| u.names.contains(&name.as_str()))
}

/// "5 km mi", "5km in mi", "30°C to F": the number in the second unit.
fn convert(query: &str, comma: bool) -> Option<(f64, &'static str)> {
    let end = query
        .char_indices()
        .find(|&(i, c)| !(c.is_ascii_digit() || c == '.' || (comma && c == ',') || (i == 0 && c == '-')))
        .map_or(query.len(), |(i, _)| i);
    let value = number(&query[..end], comma)?;
    let words: Vec<&str> = query[end..].split_whitespace().collect();
    let (from, to) = match words[..] {
        [from, to] => (from, to),
        // "in" between is a word; as one of two, inches.
        [from, "in" | "to" | "->" | "=" | "as", to] => (from, to),
        _ => return None,
    };
    let (from, to) = (find(from)?, find(to)?);
    (from.kind == to.kind).then(|| ((value * from.scale + from.offset - to.offset) / to.scale, to.shown))
}

/// Up to six significant digits, no trailing zeros: 3.10686, 84, 0.333333.
pub fn format(value: f64, comma: bool) -> String {
    let size = value.abs();
    let text = if size != 0.0 && !(1e-6..1e15).contains(&size) {
        // 1.5e20, not 1.50000e20.
        let text = format!("{value:.5e}");
        let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
        format!("{}e{exponent}", mantissa.trim_end_matches('0').trim_end_matches('.'))
    } else {
        let digits = if size == 0.0 { 1 } else { size.log10().floor() as i32 + 1 };
        let decimals = (6 - digits).clamp(0, 12) as usize;
        let text = format!("{:.*}", decimals, value + 0.0);
        let text = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').to_string() } else { text };
        // -0.0000001 rounds to "-0".
        if text == "-0" { "0".into() } else { text }
    };
    if comma { text.replace('.', ",") } else { text }
}

#[cfg(test)]
mod tests {
    use super::answer;

    fn sum(q: &str) -> Option<String> {
        answer(q, false).map(|(v, u)| if u.is_empty() { v } else { format!("{v} {u}") })
    }

    #[test]
    fn sums() {
        assert_eq!(sum("12*7").as_deref(), Some("84"));
        assert_eq!(sum("(3+4)^2").as_deref(), Some("49"));
        assert_eq!(sum("1 + 2 * 3").as_deref(), Some("7"));
        assert_eq!(sum("-2^2").as_deref(), Some("-4"));
        assert_eq!(sum("2^3^2").as_deref(), Some("512"));
        assert_eq!(sum("1/3").as_deref(), Some("0.333333"));
        assert_eq!(sum("10 % 3").as_deref(), Some("1"));
        assert_eq!(sum("15% of 80").as_deref(), Some("12"));
        assert_eq!(sum("50%*4").as_deref(), Some("2"));
        assert_eq!(sum("0.1+0.2").as_deref(), Some("0.3"));
        assert_eq!(sum("(1+2").as_deref(), Some("3"));
        assert_eq!(answer("1,5*2", true).map(|a| a.0).as_deref(), Some("3"));
        assert_eq!(answer("1/4", true).map(|a| a.0).as_deref(), Some("0,25"));
        // Not sums: words, a lone number, a division by zero.
        assert_eq!(sum("wi-fi"), None);
        assert_eq!(sum("42"), None);
        assert_eq!(sum("-5"), None);
        assert_eq!(sum("1/0"), None);
        assert_eq!(sum("3+"), None);
        assert_eq!(sum("1,5*2"), None);
    }

    #[test]
    fn conversions() {
        assert_eq!(sum("5 km mi").as_deref(), Some("3.10686 mi"));
        assert_eq!(sum("5 km in mi").as_deref(), Some("3.10686 mi"));
        assert_eq!(sum("5km to mi").as_deref(), Some("3.10686 mi"));
        assert_eq!(sum("30 c f").as_deref(), Some("86 °F"));
        assert_eq!(sum("30°C to F").as_deref(), Some("86 °F"));
        assert_eq!(sum("-40 f c").as_deref(), Some("-40 °C"));
        assert_eq!(sum("0 c k").as_deref(), Some("273.15 K"));
        assert_eq!(sum("70 kg lb").as_deref(), Some("154.324 lb"));
        assert_eq!(sum("2 h min").as_deref(), Some("120 min"));
        assert_eq!(sum("1 GB MB").as_deref(), Some("1000 MB"));
        assert_eq!(sum("1 GiB MiB").as_deref(), Some("1024 MiB"));
        assert_eq!(sum("12 in cm").as_deref(), Some("30.48 cm"));
        assert_eq!(sum("1 gal l").as_deref(), Some("3.78541 l"));
        assert_eq!(answer("2,5 km m", true).map(|a| a.0).as_deref(), Some("2500"));
        // Kinds that don't meet, and unknown units.
        assert_eq!(sum("5 km kg"), None);
        assert_eq!(sum("5 km parsec"), None);
    }
}
