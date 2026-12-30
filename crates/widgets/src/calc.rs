//! Calculadora de bolsillo: encadena operaciones en el orden en que se teclean. Lógica pura.
#[derive(Clone, Debug, PartialEq)]
pub struct Calc {
    /// Lo que se está tecleando, con coma decimal. Vacío: se muestra `value`.
    typing: String,
    value: f64,
    /// Operación pendiente y su primer número.
    pending: Option<(char, f64)>,
    /// Última operación con su segundo número, para repetirla con "=".
    last: Option<(char, f64)>,
    error: bool,
}
impl Default for Calc {
    fn default() -> Self {
        Self { typing: String::new(), value: 0.0, pending: None, last: None, error: false }
    }
}
const DIGITS: usize = 12;

impl Calc {
    /// Teclas: 0-9 `,` `+` `-` `*` `/` `=` `%` `C` (todo) `<` (borrar) `~` (signo).
    pub fn press(&mut self, k: char) {
        if self.error && k != 'C' {
            *self = Self::default();
        }
        match k {
            '0'..='9' => {
                if self.typing == "0" {
                    self.typing.clear();
                }
                if self.typing.chars().filter(char::is_ascii_digit).count() < DIGITS {
                    self.typing.push(k);
                }
            }
            ',' if !self.typing.contains(',') => {
                if self.typing.is_empty() {
                    self.typing.push('0');
                }
                self.typing.push(',');
            }
            '<' => {
                self.typing.pop();
                if self.typing.is_empty() || self.typing == "-" {
                    self.typing.clear();
                    self.value = 0.0;
                }
            }
            '~' => {
                if self.typing.is_empty() {
                    self.value = -self.value;
                } else if let Some(rest) = self.typing.strip_prefix('-') {
                    self.typing = rest.to_owned();
                } else {
                    self.typing.insert(0, '-');
                }
            }
            '%' => {
                // "200 + 10 %" suma el 10 % de 200, como en las de bolsillo.
                let v = self.current() / 100.0;
                let v = match self.pending {
                    Some(('+' | '-', a)) => a * v,
                    _ => v,
                };
                self.set(v);
            }
            '+' | '-' | '*' | '/' => {
                if !self.typing.is_empty() || self.pending.is_none() {
                    self.solve();
                }
                if !self.error {
                    self.pending = Some((k, self.value));
                    self.last = None;
                }
            }
            '=' => {
                if self.pending.is_none() {
                    if let Some((op, b)) = self.last {
                        self.pending = Some((op, self.current()));
                        self.set(b);
                    }
                }
                self.solve();
            }
            'C' => *self = Self::default(),
            _ => {}
        }
    }
    fn current(&self) -> f64 {
        if self.typing.is_empty() { self.value } else { self.typing.replace(',', ".").parse().unwrap_or(0.0) }
    }
    fn set(&mut self, v: f64) {
        self.typing.clear();
        self.value = v;
    }
    fn solve(&mut self) {
        let b = self.current();
        let v = match self.pending.take() {
            Some((op, a)) => {
                self.last = Some((op, b));
                match op {
                    '+' => a + b,
                    '-' => a - b,
                    '*' => a * b,
                    _ => a / b,
                }
            }
            None => b,
        };
        self.set(v);
        self.error = !v.is_finite();
    }
    /// Operación pendiente, para resaltarla.
    pub fn op(&self) -> Option<char> {
        self.pending.map(|p| p.0)
    }
    pub fn text(&self) -> String {
        if self.error {
            "No se puede".into()
        } else if self.typing.is_empty() {
            show(self.value)
        } else {
            let (sign, body) = self.typing.strip_prefix('-').map_or(("", self.typing.as_str()), |r| ("−", r));
            let (int, frac) = body.split_once(',').map_or((body, None), |(a, b)| (a, Some(b)));
            format!("{sign}{}{}", group(int), frac.map_or(String::new(), |f| format!(",{f}")))
        }
    }
    /// "1 250 +" mientras hay una operación a medias.
    pub fn above(&self) -> String {
        self.pending.map_or(String::new(), |(op, a)| format!("{} {}", show(a), sign(op)))
    }
}
pub fn sign(op: char) -> char {
    match op {
        '*' => '×',
        '/' => '÷',
        '-' => '−',
        c => c,
    }
}
/// Miles separados con un espacio fino, desde cinco cifras.
fn group(int: &str) -> String {
    if int.len() < 5 {
        return int.to_owned();
    }
    let mut out = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i).is_multiple_of(3) {
            out.push('\u{2009}');
        }
        out.push(c);
    }
    out
}
fn show(v: f64) -> String {
    let a = v.abs();
    if a != 0.0 && !(1e-6..1e12).contains(&a) {
        let s = format!("{v:.5e}");
        let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
        return format!("{}e{e}", m.trim_end_matches('0').trim_end_matches('.')).replace('.', ",").replace('-', "−");
    }
    // Doce cifras significativas: 0,1 + 0,2 da 0,3.
    let whole = if a < 1.0 { 1 } else { a.log10().floor() as usize + 1 };
    let s = format!("{a:.*}", DIGITS.saturating_sub(whole).min(10));
    let (int, frac) = s.split_once('.').unwrap_or((&s, ""));
    let frac = frac.trim_end_matches('0');
    let minus = if v < 0.0 && (int != "0" || !frac.is_empty()) { "−" } else { "" };
    format!("{minus}{}{}{frac}", group(int), if frac.is_empty() { "" } else { "," })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(keys: &str) -> String {
        let mut c = Calc::default();
        keys.chars().for_each(|k| c.press(k));
        c.text().replace('\u{2009}', " ")
    }
    #[test]
    fn cuentas() {
        for (keys, out) in [
            ("", "0"), ("007", "7"), ("12+30=", "42"), ("2+3*4=", "20"), ("0,1+0,2=", "0,3"), ("1/3=", "0,3333333333"), ("5-8=", "−3"), ("200+10%=", "220"), ("50%", "0,5"),
            ("9~+4=", "−5"), ("2*5===", "250"), ("8/0=", "No se puede"), ("8/0=5", "5"), ("12<", "1"), ("1<", "0"), ("3,,14", "3,14"), (",5", "0,5"), ("1234567", "1 234 567"),
            ("999999999999*10=", "1e13"), ("123456789012*100=", "1,23457e13"), ("5+C", "0"), ("7+=", "14"), ("6*-2=", "4"), ("3=+4=", "7"), ("1234567890123456", "123 456 789 012"),
        ] {
            assert_eq!(run(keys), out, "{keys}");
        }
    }
    #[test]
    fn pendiente() {
        let mut c = Calc::default();
        "1250*".chars().for_each(|k| c.press(k));
        assert_eq!((c.above(), c.op()), ("1250 ×".into(), Some('*')));
        c.press('2');
        c.press('=');
        assert_eq!((c.above(), c.op(), c.text()), (String::new(), None, "2500".into()));
    }
}
