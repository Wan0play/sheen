//! The calculator inside search: `2*(3+4)`, `sqrt(2)`, `15% of 80`, unit/currency conversions, and colour swatches.
use crate::color::Color;
use std::collections::BTreeMap;

pub fn eval(src: &str) -> Option<f64> {
    let s = src.trim().trim_end_matches('=').replace(',', ".").replace('×', "*").replace('÷', "/").replace(" of ", "*").replace(" z ", "*");
    if !s.chars().any(|c| c.is_ascii_digit()) && !s.contains("pi") {
        return None;
    }
    // A bare number is not a calculation.
    if s.parse::<f64>().is_ok() {
        return None;
    }
    let mut p = P { c: s.chars().filter(|c| !c.is_whitespace()).collect(), i: 0, depth: 0 };
    let v = p.sum()?;
    (p.i == p.c.len() && v.is_finite()).then_some(v)
}

pub fn show(v: f64) -> String {
    if !v.is_finite() {
        return String::new();
    }
    if v == v.trunc() && v.abs() < 1e15 {
        return format!("{}", v as i64);
    }
    if v.abs() >= 1e15 {
        return format!("{v:.6e}");
    }
    let s = format!("{v:.10}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    // What rounds away to nothing has no sign either: `1-0.9-0.1` is a hair below zero.
    if s == "-0" { "0" } else { s }.to_string()
}

struct P {
    c: Vec<char>,
    i: usize,
    depth: u32,
}

impl P {
    fn peek(&self) -> Option<char> {
        self.c.get(self.i).copied()
    }
    fn eat(&mut self, c: char) -> bool {
        let ok = self.peek() == Some(c);
        self.i += ok as usize;
        ok
    }
    fn sum(&mut self) -> Option<f64> {
        self.depth += 1;
        if self.depth > 64 {
            return None;
        }
        let mut v = self.product()?;
        loop {
            if self.eat('+') {
                v += self.product()?
            } else if self.eat('-') {
                v -= self.product()?
            } else {
                self.depth -= 1;
                return Some(v);
            }
        }
    }
    fn product(&mut self) -> Option<f64> {
        let mut v = self.unary()?;
        loop {
            if self.eat('*') {
                v *= self.unary()?
            } else if self.eat('/') {
                v /= self.unary()?
            } else if self.peek().is_some_and(|c| c == '(' || c.is_ascii_alphabetic()) {
                v *= self.unary()?
            } else {
                return Some(v);
            }
        }
    }
    fn unary(&mut self) -> Option<f64> {
        let mut neg = false;
        while let Some(c @ ('-' | '+')) = self.peek() {
            neg ^= c == '-';
            self.i += 1;
        }
        let v = self.power()?;
        Some(if neg { -v } else { v })
    }
    fn power(&mut self) -> Option<f64> {
        let mut b = self.atom()?;
        while self.eat('%') {
            b /= 100.0;
        }
        if self.eat('^') {
            self.depth += 1;
            if self.depth > 64 {
                return None;
            }
            b = b.powf(self.unary()?);
            self.depth -= 1;
        }
        Some(b)
    }
    fn atom(&mut self) -> Option<f64> {
        if self.eat('(') {
            let v = self.sum()?;
            return self.eat(')').then_some(v);
        }
        let s = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
            self.i += 1;
        }
        if self.i > s {
            if matches!(self.peek(), Some('e' | 'E')) {
                let exp = self.i + 1;
                let after_sign = if matches!(self.c.get(exp), Some('+' | '-')) { exp + 1 } else { exp };
                if self.c.get(after_sign).is_some_and(|c| c.is_ascii_digit()) {
                    self.i = after_sign;
                    while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                        self.i += 1;
                    }
                }
            }
            return self.c[s..self.i].iter().collect::<String>().parse().ok();
        }
        while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            self.i += 1;
        }
        let name: String = self.c[s..self.i].iter().collect();
        match name.as_str() {
            "pi" => return Some(std::f64::consts::PI),
            "e" => return Some(std::f64::consts::E),
            _ => {}
        }
        if !self.eat('(') {
            return None;
        }
        let v = self.sum()?;
        if !self.eat(')') {
            return None;
        }
        Some(match name.as_str() {
            "sqrt" => v.sqrt(),
            "sin" => v.sin(),
            "cos" => v.cos(),
            "tan" => v.tan(),
            "ln" => v.ln(),
            "log" => v.log10(),
            "abs" => v.abs(),
            "round" => v.round(),
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConversionResult {
    pub value: f64,
    pub unit: &'static str,
    pub category: &'static str,
    pub formatted: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CurrencyResult {
    pub value: f64,
    pub from: String,
    pub to: String,
    pub formatted: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColorInfo {
    pub color: Color,
    pub hex: String,
    pub rgb: String,
    pub hsl: String,
    pub oklch: String,
}

fn format_compact(v: f64) -> String {
    if !v.is_finite() {
        return String::new();
    }
    if (v - v.round()).abs() < 1e-9 && v.abs() < 1e15 {
        return format!("{}", v.round() as i64);
    }
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".into()
    } else {
        s.into()
    }
}

fn split_conversion(query: &str) -> Option<(f64, String, String)> {
    let q = query.trim();
    if q.is_empty() {
        return None;
    }
    let lower = q.to_ascii_lowercase();
    let (lhs, rhs) = [lower.rfind(" in ").map(|i| (i, 4)), lower.rfind(" to ").map(|i| (i, 4)), lower.rfind(" as ").map(|i| (i, 4)), q.rfind("->").map(|i| (i, 2))]
        .into_iter()
        .flatten()
        .max_by_key(|&(i, _)| i)
        .map(|(i, len)| (&q[..i], &q[i + len..]))?;
    let lhs = lhs.trim();
    let rhs = rhs.trim();
    if lhs.is_empty() || rhs.is_empty() {
        return None;
    }

    // Support prefix currency symbols like "$120 to eur", "€50 in pln", "£40 to usd".
    let (prefix_unit, num_and_unit) = if let Some(rest) = lhs.strip_prefix('$') {
        (Some("usd"), rest.trim_start())
    } else if let Some(rest) = lhs.strip_prefix('€') {
        (Some("eur"), rest.trim_start())
    } else if let Some(rest) = lhs.strip_prefix('£') {
        (Some("gbp"), rest.trim_start())
    } else {
        (None, lhs)
    };

    let mut num_end = 0usize;
    for (idx, ch) in num_and_unit.char_indices() {
        let valid = ch.is_ascii_digit() || matches!(ch, '.' | ',' | '+' | '-') && (idx == 0 || ch == '.' || ch == ',');
        if valid {
            num_end = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    if num_end == 0 {
        return None;
    }
    let val: f64 = num_and_unit[..num_end].replace(',', ".").parse().ok()?;
    if !val.is_finite() {
        return None;
    }
    let from_unit = num_and_unit[num_end..].trim();
    let from = if !from_unit.is_empty() { from_unit.to_ascii_lowercase() } else { prefix_unit?.to_string() };
    Some((val, from, rhs.to_ascii_lowercase()))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum UnitKind {
    Length,
    Mass,
    Temp,
    Data,
    Speed,
    Time,
    Area,
    Volume,
}

#[derive(Clone, Copy)]
struct UnitDef {
    kind: UnitKind,
    canonical: &'static str,
    factor: f64,
}

fn lookup_unit(raw: &str) -> Option<UnitDef> {
    let u = raw.trim().trim_start_matches("°").to_ascii_lowercase();
    let u = u.as_str();
    Some(match u {
        // Length -> meters
        "mm" | "millimeter" | "millimeters" | "millimetre" | "millimetres" => UnitDef { kind: UnitKind::Length, canonical: "mm", factor: 0.001 },
        "cm" | "centimeter" | "centimeters" | "centimetre" | "centimetres" => UnitDef { kind: UnitKind::Length, canonical: "cm", factor: 0.01 },
        "m" | "meter" | "meters" | "metre" | "metres" => UnitDef { kind: UnitKind::Length, canonical: "m", factor: 1.0 },
        "km" | "kilometer" | "kilometers" | "kilometre" | "kilometres" => UnitDef { kind: UnitKind::Length, canonical: "km", factor: 1000.0 },
        "in" | "inch" | "inches" => UnitDef { kind: UnitKind::Length, canonical: "in", factor: 0.0254 },
        "ft" | "foot" | "feet" => UnitDef { kind: UnitKind::Length, canonical: "ft", factor: 0.3048 },
        "yd" | "yard" | "yards" => UnitDef { kind: UnitKind::Length, canonical: "yd", factor: 0.9144 },
        "mi" | "mile" | "miles" => UnitDef { kind: UnitKind::Length, canonical: "mi", factor: 1609.344 },
        "nmi" => UnitDef { kind: UnitKind::Length, canonical: "nmi", factor: 1852.0 },

        // Weight / Mass -> grams
        "mg" | "milligram" | "milligrams" => UnitDef { kind: UnitKind::Mass, canonical: "mg", factor: 0.001 },
        "g" | "gram" | "grams" => UnitDef { kind: UnitKind::Mass, canonical: "g", factor: 1.0 },
        "kg" | "kilogram" | "kilograms" | "kilo" | "kilos" => UnitDef { kind: UnitKind::Mass, canonical: "kg", factor: 1000.0 },
        "t" | "tonne" | "tonnes" | "mt" => UnitDef { kind: UnitKind::Mass, canonical: "t", factor: 1_000_000.0 },
        "oz" | "ounce" | "ounces" => UnitDef { kind: UnitKind::Mass, canonical: "oz", factor: 28.349_523_125 },
        "lb" | "lbs" | "pound" | "pounds" => UnitDef { kind: UnitKind::Mass, canonical: "lb", factor: 453.592_37 },
        "st" | "stone" | "stones" => UnitDef { kind: UnitKind::Mass, canonical: "st", factor: 6_350.293_18 },

        // Temperature (special handling, factor unused)
        "c" | "celsius" => UnitDef { kind: UnitKind::Temp, canonical: "°C", factor: 1.0 },
        "f" | "fahrenheit" => UnitDef { kind: UnitKind::Temp, canonical: "°F", factor: 1.0 },
        "k" | "kelvin" => UnitDef { kind: UnitKind::Temp, canonical: "K", factor: 1.0 },

        // Data size -> bytes (decimal SI & binary IEC)
        "b" | "byte" | "bytes" => UnitDef { kind: UnitKind::Data, canonical: "B", factor: 1.0 },
        "kb" => UnitDef { kind: UnitKind::Data, canonical: "KB", factor: 1e3 },
        "mb" => UnitDef { kind: UnitKind::Data, canonical: "MB", factor: 1e6 },
        "gb" => UnitDef { kind: UnitKind::Data, canonical: "GB", factor: 1e9 },
        "tb" => UnitDef { kind: UnitKind::Data, canonical: "TB", factor: 1e12 },
        "pb" => UnitDef { kind: UnitKind::Data, canonical: "PB", factor: 1e15 },
        "kib" => UnitDef { kind: UnitKind::Data, canonical: "KiB", factor: 1024.0 },
        "mib" => UnitDef { kind: UnitKind::Data, canonical: "MiB", factor: 1024.0 * 1024.0 },
        "gib" => UnitDef { kind: UnitKind::Data, canonical: "GiB", factor: 1024.0 * 1024.0 * 1024.0 },
        "tib" => UnitDef { kind: UnitKind::Data, canonical: "TiB", factor: 1024.0 * 1024.0 * 1024.0 * 1024.0 },
        "pib" => UnitDef { kind: UnitKind::Data, canonical: "PiB", factor: 1024.0 * 1024.0 * 1024.0 * 1024.0 * 1024.0 },
        "bit" | "bits" => UnitDef { kind: UnitKind::Data, canonical: "bit", factor: 0.125 },
        "kbit" | "kbps" => UnitDef { kind: UnitKind::Data, canonical: "kbit", factor: 125.0 },
        "mbit" | "mbps" => UnitDef { kind: UnitKind::Data, canonical: "Mbit", factor: 125_000.0 },
        "gbit" | "gbps" => UnitDef { kind: UnitKind::Data, canonical: "Gbit", factor: 125_000_000.0 },

        // Speed -> m/s
        "m/s" | "mps" => UnitDef { kind: UnitKind::Speed, canonical: "m/s", factor: 1.0 },
        "km/h" | "kmh" | "kph" => UnitDef { kind: UnitKind::Speed, canonical: "km/h", factor: 1.0 / 3.6 },
        "mph" | "mi/h" => UnitDef { kind: UnitKind::Speed, canonical: "mph", factor: 0.44704 },
        "kn" | "kt" | "knot" | "knots" => UnitDef { kind: UnitKind::Speed, canonical: "kn", factor: 1852.0 / 3600.0 },
        "ft/s" | "fps" => UnitDef { kind: UnitKind::Speed, canonical: "ft/s", factor: 0.3048 },

        // Time -> seconds
        "ms" | "millisecond" | "milliseconds" => UnitDef { kind: UnitKind::Time, canonical: "ms", factor: 0.001 },
        "s" | "sec" | "secs" | "second" | "seconds" => UnitDef { kind: UnitKind::Time, canonical: "s", factor: 1.0 },
        "min" | "mins" | "minute" | "minutes" => UnitDef { kind: UnitKind::Time, canonical: "min", factor: 60.0 },
        "h" | "hr" | "hrs" | "hour" | "hours" => UnitDef { kind: UnitKind::Time, canonical: "h", factor: 3600.0 },
        "d" | "day" | "days" => UnitDef { kind: UnitKind::Time, canonical: "d", factor: 86400.0 },
        "wk" | "week" | "weeks" => UnitDef { kind: UnitKind::Time, canonical: "wk", factor: 604_800.0 },

        // Area -> m^2
        "mm2" | "mm²" => UnitDef { kind: UnitKind::Area, canonical: "mm²", factor: 1e-6 },
        "cm2" | "cm²" => UnitDef { kind: UnitKind::Area, canonical: "cm²", factor: 1e-4 },
        "m2" | "m²" | "sqm" => UnitDef { kind: UnitKind::Area, canonical: "m²", factor: 1.0 },
        "km2" | "km²" | "sqkm" => UnitDef { kind: UnitKind::Area, canonical: "km²", factor: 1e6 },
        "ha" | "hectare" | "hectares" => UnitDef { kind: UnitKind::Area, canonical: "ha", factor: 10_000.0 },
        "ft2" | "ft²" | "sqft" => UnitDef { kind: UnitKind::Area, canonical: "ft²", factor: 0.092_903_04 },
        "mi2" | "mi²" | "sqmi" => UnitDef { kind: UnitKind::Area, canonical: "mi²", factor: 2_589_988.110_336 },
        "acre" | "acres" => UnitDef { kind: UnitKind::Area, canonical: "acre", factor: 4_046.856_422_4 },

        // Volume -> liters
        "ml" | "milliliter" | "milliliters" => UnitDef { kind: UnitKind::Volume, canonical: "mL", factor: 0.001 },
        "l" | "liter" | "liters" | "litre" | "litres" => UnitDef { kind: UnitKind::Volume, canonical: "L", factor: 1.0 },
        "m3" | "m³" => UnitDef { kind: UnitKind::Volume, canonical: "m³", factor: 1000.0 },
        "tsp" => UnitDef { kind: UnitKind::Volume, canonical: "tsp", factor: 0.004_928_921_593_75 },
        "tbsp" => UnitDef { kind: UnitKind::Volume, canonical: "tbsp", factor: 0.014_786_764_781_25 },
        "floz" | "fl oz" => UnitDef { kind: UnitKind::Volume, canonical: "fl oz", factor: 0.029_573_529_562_5 },
        "cup" | "cups" => UnitDef { kind: UnitKind::Volume, canonical: "cup", factor: 0.236_588_236_5 },
        "pt" | "pint" | "pints" => UnitDef { kind: UnitKind::Volume, canonical: "pt", factor: 0.473_176_473 },
        "qt" | "quart" | "quarts" => UnitDef { kind: UnitKind::Volume, canonical: "qt", factor: 0.946_352_946 },
        "gal" | "gallon" | "gallons" => UnitDef { kind: UnitKind::Volume, canonical: "gal", factor: 3.785_411_784 },

        _ => return None,
    })
}

/// Pure-Rust unit converter: `"180 cm in ft"`, `"72 f to c"`, `"500 mb to gb"`, `"100 km to mi"`.
pub fn convert_unit(query: &str) -> Option<ConversionResult> {
    let (val, from_s, to_s) = split_conversion(query)?;
    let from = lookup_unit(&from_s)?;
    let to = lookup_unit(&to_s)?;
    if from.kind != to.kind {
        return None;
    }
    let out = if from.kind == UnitKind::Temp {
        let celsius = match from.canonical {
            "°C" => val,
            "°F" => (val - 32.0) * 5.0 / 9.0,
            "K" => val - 273.15,
            _ => return None,
        };
        match to.canonical {
            "°C" => celsius,
            "°F" => celsius * 9.0 / 5.0 + 32.0,
            "K" => celsius + 273.15,
            _ => return None,
        }
    } else {
        val * from.factor / to.factor
    };
    if !out.is_finite() {
        return None;
    }
    let category = match to.kind {
        UnitKind::Length => "Length",
        UnitKind::Mass => "Mass",
        UnitKind::Temp => "Temperature",
        UnitKind::Data => "Data",
        UnitKind::Speed => "Speed",
        UnitKind::Time => "Time",
        UnitKind::Area => "Area",
        UnitKind::Volume => "Volume",
    };
    let formatted = format!("{} {}", format_compact(out), to.canonical);
    Some(ConversionResult { value: out, unit: to.canonical, category, formatted })
}

/// Baseline units per 1 USD (offline fallback when no live cache is available).
pub const BASELINE_CURRENCY_RATES: &[(&str, f64)] =
    &[("USD", 1.0), ("EUR", 0.92), ("GBP", 0.79), ("PLN", 3.98), ("JPY", 154.0), ("CHF", 0.88), ("CAD", 1.39), ("AUD", 1.53), ("CNY", 7.24), ("SEK", 10.65), ("NOK", 10.95), ("CZK", 23.45)];

pub fn default_currency_rates() -> BTreeMap<String, f64> {
    BASELINE_CURRENCY_RATES.iter().map(|&(k, v)| (k.to_string(), v)).collect()
}

fn normalize_currency(code: &str) -> Option<&'static str> {
    match code.trim().to_ascii_lowercase().as_str() {
        "usd" | "$" | "dollar" | "dollars" => Some("USD"),
        "eur" | "€" | "euro" | "euros" => Some("EUR"),
        "gbp" | "£" | "pound" | "pounds" => Some("GBP"),
        "pln" | "zł" | "zl" | "zloty" => Some("PLN"),
        "jpy" | "¥" | "yen" => Some("JPY"),
        "chf" | "franc" => Some("CHF"),
        "cad" => Some("CAD"),
        "aud" => Some("AUD"),
        "cny" | "rmb" => Some("CNY"),
        "sek" => Some("SEK"),
        "nok" => Some("NOK"),
        "czk" => Some("CZK"),
        _ => None,
    }
}

fn currency_rate(code: &str, overrides: Option<&BTreeMap<String, f64>>) -> Option<f64> {
    if let Some(map) = overrides {
        if let Some(&r) = map.get(code).filter(|r| r.is_finite() && **r > 0.0) {
            return Some(r);
        }
    }
    BASELINE_CURRENCY_RATES.iter().find(|&&(k, _)| k == code).map(|&(_, r)| r)
}

/// Offline/cached currency converter: `"120 usd to eur"`, `"50 eur in pln"`, `"$100 to jpy"`.
pub fn convert_currency(query: &str, overrides: Option<&BTreeMap<String, f64>>) -> Option<CurrencyResult> {
    let (val, from_s, to_s) = split_conversion(query)?;
    let from = normalize_currency(&from_s)?;
    let to = normalize_currency(&to_s)?;
    let r_from = currency_rate(from, overrides)?;
    let r_to = currency_rate(to, overrides)?;
    let out = val / r_from * r_to;
    if !out.is_finite() {
        return None;
    }
    let rounded = if to == "JPY" { format!("{:.0}", out) } else { format!("{out:.2}") };
    let formatted = format!("{rounded} {to}");
    Some(CurrencyResult { value: out, from: from.to_string(), to: to.to_string(), formatted })
}

/// Parses `#3b82f6`, `#rgb`, or `rgb(59, 130, 246)` and formats Hex, RGB, HSL, and OKLCH strings.
pub fn parse_color(query: &str) -> Option<ColorInfo> {
    let s = query.trim();
    let color = if let Some(c) = Color::parse(s) {
        c
    } else if let Some(hex) = s.strip_prefix('#').filter(|h| h.len() == 3 && h.bytes().all(|b| b.is_ascii_hexdigit())) {
        let b = hex.as_bytes();
        let expand = |ch: u8| -> Option<u8> {
            let v = u8::from_str_radix(std::str::from_utf8(&[ch]).ok()?, 16).ok()?;
            Some(v * 17)
        };
        Color { r: expand(b[0])? as f32 / 255.0, g: expand(b[1])? as f32 / 255.0, b: expand(b[2])? as f32 / 255.0, a: 1.0 }
    } else {
        let inner = s.strip_prefix("rgb(").or_else(|| s.strip_prefix("RGB(")).and_then(|r| r.strip_suffix(')'))?;
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.len() != 3 {
            return None;
        }
        let r: u8 = parts[0].parse().ok()?;
        let g: u8 = parts[1].parse().ok()?;
        let b: u8 = parts[2].parse().ok()?;
        Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: 1.0 }
    };

    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let hex = color.hex();
    let rgb = format!("rgb({}, {}, {})", q(color.r), q(color.g), q(color.b));
    let (h, sat, l) = color.hsl();
    let hsl = format!("hsl({}, {}%, {}%)", h.round() as i32, (sat * 100.0).round() as i32, (l * 100.0).round() as i32);
    let lch = color.to_oklch();
    let oklch = format!("oklch({:.3} {:.3} {:.1})", lch.l, lch.c, lch.h);
    Some(ColorInfo { color, hex, rgb, hsl, oklch })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn works() {
        let ok = |s: &str, v: &str| assert_eq!(eval(s).map(show).as_deref(), Some(v), "{s}");
        ok("2*(3+4)", "14");
        ok("2+3*4-1", "13");
        ok("-2^2", "-4");
        ok("15% of 80", "12");
        ok("1,5 * 2", "3");
        ok("0.1+0.2", "0.3");
        ok("sqrt(2)*10", "14.1421356237");
        ok("2(3)", "6");
        for bad in ["42", "disc", "3+", "1/0", "c++", "2026-", "x64"] {
            assert_eq!(eval(bad), None, "{bad}");
        }
        assert_eq!(eval(&"(".repeat(100_000)), None);
        assert_eq!(eval(&"2^".repeat(100_000)), None);
        ok("2^3^2", "512");
        ok("1-0.9-0.1", "0");
        ok("-sin(pi)", "0");
        ok("1e5+1", "100001");
        ok("2^1000", "1.071509e301");
        assert!((eval("2pi").unwrap() - 2.0 * std::f64::consts::PI).abs() < 1e-12);
    }

    #[test]
    fn unit_conversions_cover_all_categories() {
        let len = convert_unit("180 cm in ft").unwrap();
        assert!((len.value - 5.9055).abs() < 1e-3 && len.unit == "ft");

        let temp = convert_unit("72 f to c").unwrap();
        assert!((temp.value - 22.2222).abs() < 1e-3 && temp.unit == "°C");

        let data = convert_unit("500 mb to gb").unwrap();
        assert!((data.value - 0.5).abs() < 1e-9 && data.unit == "GB");

        let bin = convert_unit("1 gib in mib").unwrap();
        assert!((bin.value - 1024.0).abs() < 1e-9 && bin.unit == "MiB");

        let dist = convert_unit("100 km to mi").unwrap();
        assert!((dist.value - 62.1371).abs() < 1e-3 && dist.unit == "mi");

        assert!((convert_unit("10 kg to lb").unwrap().value - 22.0462).abs() < 1e-3);
        assert!((convert_unit("36 km/h to m/s").unwrap().value - 10.0).abs() < 1e-9);
        assert!((convert_unit("2 h to min").unwrap().value - 120.0).abs() < 1e-9);
        assert!((convert_unit("1 ha to m2").unwrap().value - 10_000.0).abs() < 1e-9);
        assert!((convert_unit("2 l to ml").unwrap().value - 2000.0).abs() < 1e-9);
        assert!((convert_unit("10 in to cm").unwrap().value - 25.4).abs() < 1e-9);
        assert!((convert_unit("10 in in cm").unwrap().value - 25.4).abs() < 1e-9);
        assert!((convert_unit("25.4 cm in in").unwrap().value - 10.0).abs() < 1e-9);
        assert_eq!(convert_unit("10 kg to km"), None);
    }

    #[test]
    fn currency_conversions_support_baseline_and_overrides() {
        let r = convert_currency("120 usd to eur", None).unwrap();
        assert!((r.value - 110.4).abs() < 1e-6);
        assert_eq!(r.formatted, "110.40 EUR");

        let mut custom = BTreeMap::new();
        custom.insert("EUR".into(), 0.5);
        let r2 = convert_currency("100 usd to eur", Some(&custom)).unwrap();
        assert_eq!(r2.formatted, "50.00 EUR");
        assert_eq!(convert_currency("$100 to pln", None).unwrap().to, "PLN");
    }

    #[test]
    fn color_parser_supports_hex_short_hex_and_rgb() {
        let a = parse_color("#3b82f6").unwrap();
        assert_eq!(a.hex, "#3b82f6");
        assert_eq!(a.rgb, "rgb(59, 130, 246)");
        assert!(a.hsl.starts_with("hsl("));
        assert!(a.oklch.starts_with("oklch("));

        let b = parse_color("#0af").unwrap();
        assert_eq!(b.hex, "#00aaff");
        assert_eq!(b.rgb, "rgb(0, 170, 255)");

        let c = parse_color("rgb(59, 130, 246)").unwrap();
        assert_eq!(c.hex, "#3b82f6");

        assert_eq!(parse_color("rgb(300, 0, 0)"), None);
        assert_eq!(parse_color("#12345"), None);
    }
}
