//! Conversión de unidades: "10 km a millas", "72 f en c", "2 tazas a ml".
use crate::calc::{number, Decimal};
use crate::search::folded;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind { Length, Mass, Volume, Area, Speed, Time, Data, Temperature }
struct Unit { kind: Kind, /// Cuántas unidades base vale.
    factor: f64, /// Cómo se enseña.
    symbol: &'static str, /// Sin acentos, en minúsculas.
    names: &'static [&'static str] }
const fn u(kind: Kind, factor: f64, symbol: &'static str, names: &'static [&'static str]) -> Unit { Unit { kind, factor, symbol, names } }

use Kind::*;
/// kB, MB… son de 1000 y KiB, MiB… de 1024, como en los discos y en la norma; el Explorador llama "KB" a los de 1024.
const UNITS: &[Unit] = &[
    u(Length, 0.001, "mm", &["mm", "milimetro", "milimetros"]), u(Length, 0.01, "cm", &["cm", "centimetro", "centimetros"]), u(Length, 1.0, "m", &["m", "metro", "metros", "mts"]),
    u(Length, 1000.0, "km", &["km", "kms", "kilometro", "kilometros"]), u(Length, 0.0254, "in", &["in", "\"", "″", "pulgada", "pulgadas", "inch", "inches", "pulg"]),
    u(Length, 0.3048, "ft", &["ft", "'", "′", "pie", "pies", "foot", "feet"]), u(Length, 0.9144, "yd", &["yd", "yarda", "yardas", "yard", "yards"]),
    u(Length, 1609.344, "mi", &["mi", "milla", "millas", "mile", "miles"]), u(Length, 1852.0, "nmi", &["nmi", "milla nautica", "millas nauticas"]),
    u(Mass, 1e-6, "mg", &["mg", "miligramo", "miligramos"]), u(Mass, 0.001, "g", &["g", "gr", "grs", "gramo", "gramos"]), u(Mass, 1.0, "kg", &["kg", "kgs", "kilo", "kilos", "kilogramo", "kilogramos"]),
    u(Mass, 1000.0, "t", &["t", "tonelada", "toneladas"]), u(Mass, 0.45359237, "lb", &["lb", "lbs", "libra", "libras", "pound", "pounds"]), u(Mass, 0.028349523125, "oz", &["oz", "onza", "onzas", "ounce", "ounces"]),
    u(Volume, 0.001, "ml", &["ml", "mililitro", "mililitros", "cc", "cm3", "cm³"]), u(Volume, 1.0, "L", &["l", "lt", "lts", "litro", "litros"]), u(Volume, 1000.0, "m³", &["m3", "m³", "metro cubico", "metros cubicos"]),
    u(Volume, 3.785411784, "gal", &["gal", "galon", "galones", "gallon", "gallons"]), u(Volume, 0.2365882365, "tazas", &["taza", "tazas", "cup", "cups"]), u(Volume, 0.0295735295625, "fl oz", &["fl oz", "floz", "onza liquida", "onzas liquidas"]),
    u(Volume, 0.01478676478125, "cda", &["cda", "cucharada", "cucharadas", "tbsp"]), u(Volume, 0.00492892159375, "cdta", &["cdta", "cucharadita", "cucharaditas", "tsp"]),
    u(Area, 1e-4, "cm²", &["cm2", "cm²", "centimetro cuadrado", "centimetros cuadrados"]), u(Area, 1.0, "m²", &["m2", "m²", "metro cuadrado", "metros cuadrados"]), u(Area, 1e6, "km²", &["km2", "km²", "kilometro cuadrado", "kilometros cuadrados"]),
    u(Area, 10_000.0, "ha", &["ha", "hectarea", "hectareas"]), u(Area, 4046.8564224, "ac", &["ac", "acre", "acres"]), u(Area, 0.09290304, "ft²", &["ft2", "ft²", "pie cuadrado", "pies cuadrados"]),
    u(Speed, 1.0, "m/s", &["m/s", "metros por segundo"]), u(Speed, 1.0 / 3.6, "km/h", &["km/h", "kmh", "kph", "kilometros por hora"]), u(Speed, 0.44704, "mph", &["mph", "mi/h", "millas por hora"]), u(Speed, 1852.0 / 3600.0, "kn", &["kn", "nudo", "nudos", "knots"]),
    u(Time, 0.001, "ms", &["ms", "milisegundo", "milisegundos"]), u(Time, 1.0, "s", &["s", "seg", "segs", "segundo", "segundos"]), u(Time, 60.0, "min", &["min", "mins", "minuto", "minutos"]), u(Time, 3600.0, "h", &["h", "hr", "hrs", "hora", "horas"]),
    u(Time, 86_400.0, "días", &["d", "dia", "dias"]), u(Time, 604_800.0, "semanas", &["semana", "semanas"]), u(Time, 31_557_600.0, "años", &["ano", "anos"]),
    u(Data, 0.125, "bits", &["bit", "bits"]), u(Data, 1.0, "B", &["b", "byte", "bytes"]), u(Data, 1e3, "kB", &["kb"]), u(Data, 1e6, "MB", &["mb", "mega", "megas"]), u(Data, 1e9, "GB", &["gb", "giga", "gigas"]), u(Data, 1e12, "TB", &["tb", "tera", "teras"]),
    u(Data, 1024.0, "KiB", &["kib"]), u(Data, 1_048_576.0, "MiB", &["mib"]), u(Data, 1_073_741_824.0, "GiB", &["gib"]), u(Data, 1_099_511_627_776.0, "TiB", &["tib"]),
    u(Temperature, 1.0, "°C", &["c", "°c", "ºc", "celsius", "centigrado", "centigrados", "grados centigrados", "grados celsius", "grados c"]), u(Temperature, 1.0, "°F", &["f", "°f", "ºf", "fahrenheit", "grados fahrenheit", "grados f"]), u(Temperature, 1.0, "K", &["k", "kelvin"]),
];
fn find(name: &str) -> Option<&'static Unit> { let name = name.trim(); UNITS.iter().find(|u| u.names.contains(&name)) }

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Converted { pub from: f64, pub from_unit: &'static str, pub value: f64, pub unit: &'static str }

pub fn convert(text: &str, decimal: Decimal) -> Option<Converted> {
    if text.len() > 120 { return None; }
    let text = folded(text.trim().trim_end_matches(['=', '?']));
    let text = text.strip_prefix("convertir ").or_else(|| text.strip_prefix("convierte ")).unwrap_or(&text).trim();
    let (negative, text) = text.strip_prefix(['-', '−']).map_or((false, text), |t| (true, t));
    let cut = text.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ',' | ' ' | '\u{a0}')))?;
    let from = number(text[..cut].trim(), decimal)? * if negative { -1.0 } else { 1.0 };
    let words: Vec<&str> = text[cut..].split_whitespace().collect();
    // "in" y "a" también podrían ser unidades: vale el primer corte con sentido a los dos lados.
    let (a, b) = words.iter().enumerate().filter(|(_, w)| ["a", "en", "to", "in", "=", "->", "→"].contains(w))
        .find_map(|(i, _)| Some((find(&words[..i].join(" "))?, find(&words[i + 1..].join(" "))?)))?;
    if a.kind != b.kind { return None; }
    let value = if a.kind == Temperature { temperature(from, a.symbol, b.symbol)? } else {
        if from < 0.0 { return None; }
        from * a.factor / b.factor
    };
    value.is_finite().then_some(Converted { from, from_unit: a.symbol, value, unit: b.symbol })
}
fn temperature(v: f64, from: &str, to: &str) -> Option<f64> {
    let celsius = match from { "°F" => (v - 32.0) / 1.8, "K" => v - 273.15, _ => v };
    // Bajo el cero absoluto no hay temperatura.
    if celsius < -273.15 - 1e-9 { return None; }
    Some(match to { "°F" => celsius * 1.8 + 32.0, "K" => celsius + 273.15, _ => celsius })
}

/// Redondeo para leer: cuatro decimales, o cuatro cifras si es muy pequeño.
pub(crate) fn round(v: f64) -> f64 {
    if v.abs() >= 0.01 || v == 0.0 { (v * 1e4).round() / 1e4 } else { format!("{v:.3e}").parse().unwrap_or(v) }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn c(s: &str) -> Option<(f64, &'static str)> { convert(s, Decimal::Dot).map(|c| (round(c.value), c.unit)) }

    #[test]
    fn convierte() {
        for (s, v, unit) in [
            ("10 km a millas", 6.2137, "mi"), ("10km a mi", 6.2137, "mi"), ("5 in a cm", 12.7, "cm"), ("5 in in cm", 12.7, "cm"), ("30 cm in in", 11.811, "in"), ("6 pies en metros", 1.8288, "m"), ("5' a cm", 152.4, "cm"),
            ("70 kg a libras", 154.3236, "lb"), ("1,5 L a ml", 1500.0, "ml"), ("2 tazas a ml", 473.1765, "ml"), ("100 km/h a mph", 62.1371, "mph"), ("90 min a h", 1.5, "h"), ("2 años en días", 730.5, "días"),
            ("1 GB a MB", 1000.0, "MB"), ("1 gib a mib", 1024.0, "MiB"), ("8 bits a bytes", 1.0, "B"), ("100 °C a °F", 212.0, "°F"), ("-40 f a c", -40.0, "°C"), ("0 k en c", -273.15, "°C"), ("72 grados fahrenheit a celsius", 22.2222, "°C"),
            ("1,234 m a km", 1.234, "km"), ("50 m² a ft²", 538.1955, "ft²"), ("3 hectáreas a m2", 30000.0, "m²"), ("convertir 1 kg a g", 1000.0, "g"), ("1 mm a km", 1e-6, "km"), ("20 millas por hora a km/h", 32.1869, "km/h"),
        ] { assert_eq!(c(s), Some((v, unit)), "{s}"); }
    }
    #[test]
    fn no_convierte() {
        for s in ["", "10 km", "10 km a kg", "km a mi", "10 a 20", "-5 kg a g", "-300 c a k", "10 manzanas a peras", "a", "10 km a", "a km", "ir a casa", "9 a.m. a 5 p.m.", "5 min té"] { assert_eq!(c(s), None, "{s}"); }
        c(&"ñ".repeat(100));
        c(&format!("1{} a m", " in".repeat(30)));
    }
    #[test]
    fn nombres_unicos_y_doblados() {
        let mut seen = std::collections::HashSet::new();
        for u in UNITS { for n in u.names { assert!(seen.insert(*n), "repetido: {n}"); assert_eq!(folded(n), *n); } }
    }
}
