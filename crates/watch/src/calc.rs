//! Calculadora: + - × ÷ ^ % √ paréntesis y π, con coma o punto decimal. Lee y calcula; no ejecuta nada.

/// Signo decimal del usuario. Con "1,500" decide si son mil quinientos (México) o uno y medio (España).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Decimal { #[default] Dot, Comma }
impl Decimal {
    /// El de Windows.
    pub fn system() -> Self {
        let mut text = [0u16; 8];
        let len = unsafe { windows::Win32::Globalization::GetLocaleInfoEx(None, windows::Win32::Globalization::LOCALE_SDECIMAL, Some(&mut text)) };
        if len > 1 && text[0] == u16::from(b',') { Self::Comma } else { Self::Dot }
    }
    pub(crate) fn sign(self) -> char { if self == Self::Dot { '.' } else { ',' } }
    fn group(self) -> char { if self == Self::Dot { ',' } else { '.' } }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Token { Number(f64), Add, Sub, Mul, Div, Mod, Pow, Percent, Of, Open, Close, Root, Pi }

/// Un número como lo escribe la gente: "1,234.5", "1.234,5", "1 234", ".5", "3,".
pub fn number(s: &str, decimal: Decimal) -> Option<f64> {
    let s: String = s.chars().filter(|c| !matches!(c, ' ' | '\u{a0}' | '\u{202f}' | '\'')).collect();
    if s.len() > 40 || !s.bytes().any(|b| b.is_ascii_digit()) || !s.bytes().all(|b| b.is_ascii_digit() || b == b'.' || b == b',') { return None; }
    let grouped = |int: &str, sep: char| {
        let mut parts = int.split(sep);
        parts.next().is_some_and(|p| (1..=3).contains(&p.len())) && parts.all(|p| p.len() == 3)
    };
    let (dots, commas) = (s.matches('.').count(), s.matches(',').count());
    let plain = match (dots, commas) {
        (0, 0) => s,
        // De los dos, el último es el decimal.
        (1.., 1..) => {
            let (group, point) = if s.rfind('.') > s.rfind(',') { (',', '.') } else { ('.', ',') };
            let (int, frac) = s.split_once(point)?;
            if frac.contains(['.', ',']) || !grouped(int, group) { return None; }
            format!("{}.{frac}", int.replace(group, ""))
        }
        _ => {
            let sep = if dots > 0 { '.' } else { ',' };
            let groups = grouped(&s, sep) && !s.starts_with('0');
            if dots + commas > 1 || (groups && sep != decimal.sign()) {
                if !groups { return None; }
                s.replace(sep, "")
            } else { s.replace(sep, ".") }
        }
    };
    plain.parse().ok()
}

fn tokens(text: &str, decimal: Decimal) -> Option<Vec<Token>> {
    let c: Vec<char> = text.chars().collect();
    let mut list = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let start = i;
        i += 1;
        let token = match c[start] {
            ' ' | '\t' | '\u{a0}' => continue,
            '0'..='9' | '.' | ',' => {
                // Un espacio solo separa miles si después van justo tres cifras.
                let space = |i: usize| matches!(c[i], ' ' | '\u{a0}' | '\u{202f}') && c[i - 1].is_ascii_digit() && c.get(i + 1..i + 4).is_some_and(|d| d.iter().all(char::is_ascii_digit)) && !c.get(i + 4).is_some_and(char::is_ascii_digit);
                while i < c.len() && (c[i].is_ascii_digit() || matches!(c[i], '.' | ',') || space(i)) { i += 1; }
                Token::Number(number(&c[start..i].iter().collect::<String>(), decimal)?)
            }
            '+' => Token::Add,
            '-' | '−' | '–' => Token::Sub,
            '*' if c.get(i) == Some(&'*') => { i += 1; Token::Pow }
            '*' | '×' | '·' => Token::Mul,
            '/' | '÷' | ':' => Token::Div,
            '^' => Token::Pow,
            '²' => { list.push(Token::Pow); Token::Number(2.0) }
            '³' => { list.push(Token::Pow); Token::Number(3.0) }
            '%' => Token::Percent,
            '(' | '[' => Token::Open,
            ')' | ']' => Token::Close,
            '√' => Token::Root,
            'π' => Token::Pi,
            l if l.is_alphabetic() => {
                while i < c.len() && c[i].is_alphabetic() { i += 1; }
                match crate::search::folded(&c[start..i].iter().collect::<String>()).as_str() {
                    "x" | "por" => Token::Mul,
                    "entre" => Token::Div,
                    "mas" => Token::Add,
                    "menos" => Token::Sub,
                    "mod" => Token::Mod,
                    "de" | "of" => Token::Of,
                    "raiz" | "sqrt" => Token::Root,
                    "pi" => Token::Pi,
                    _ => return None,
                }
            }
            _ => return None,
        };
        list.push(token);
    }
    Some(list)
}

/// Valor de una parte y si fue un porcentaje suelto: en "200 + 10%" el 10 % es de los 200.
type Part = Option<(f64, bool)>;
struct Reader<'a> { t: &'a [Token], at: usize, depth: u32 }
impl Reader<'_> {
    fn peek(&self) -> Option<Token> { self.t.get(self.at).copied() }
    fn eat(&mut self, t: Token) -> bool { let hit = self.peek() == Some(t); self.at += usize::from(hit); hit }
    fn sum(&mut self) -> Part {
        let (mut total, mut percent) = self.product()?;
        loop {
            let sign = if self.eat(Token::Add) { 1.0 } else if self.eat(Token::Sub) { -1.0 } else { return Some((total, percent)) };
            let (v, p) = self.product()?;
            total += sign * if p && !percent { total * v } else { v };
            percent &= p;
        }
    }
    fn product(&mut self) -> Part {
        let (mut total, mut percent) = self.signed()?;
        loop {
            let op = self.peek();
            match op {
                Some(Token::Mul | Token::Div | Token::Mod) => self.at += 1,
                // "10% de 200". Un número no se multiplica con "de".
                Some(Token::Of) if percent => self.at += 1,
                // "2(3+4)", "2π"
                Some(Token::Open | Token::Root | Token::Pi) => {}
                Some(Token::Number(_)) if self.t.get(self.at.wrapping_sub(1)) == Some(&Token::Close) => {}
                _ => return Some((total, percent)),
            }
            let (v, _) = self.signed()?;
            total = match op {
                Some(Token::Div) => total / v,
                Some(Token::Mod) => total.rem_euclid(v),
                _ => total * v,
            };
            percent = false;
        }
    }
    fn signed(&mut self) -> Part {
        self.depth += 1;
        // Miles de paréntesis o signos pegados por error no deben agotar la pila.
        if self.depth > 100 { return None; }
        let value = if self.eat(Token::Sub) { self.signed().map(|(v, p)| (-v, p)) } else if self.eat(Token::Add) { self.signed() } else { self.power() };
        self.depth -= 1;
        value
    }
    fn power(&mut self) -> Part {
        let mut base = match self.peek()? {
            Token::Number(n) => { self.at += 1; n }
            Token::Pi => { self.at += 1; std::f64::consts::PI }
            Token::Open => {
                self.at += 1;
                let (v, _) = self.sum()?;
                // Mientras se escribe falta el último paréntesis: se da por puesto.
                if !self.eat(Token::Close) && self.peek().is_some() { return None; }
                v
            }
            Token::Root => { self.at += 1; self.signed()?.0.sqrt() }
            _ => return None,
        };
        let mut percent = false;
        while self.peek() == Some(Token::Percent) {
            self.at += 1;
            // "10 % 3" es el resto; "10% (…)" no se adivina.
            match self.peek() {
                Some(Token::Number(n)) if !percent => { self.at += 1; return Some((base.rem_euclid(n), false)); }
                Some(Token::Open | Token::Root | Token::Pi | Token::Number(_)) => return None,
                _ => {}
            }
            base /= 100.0;
            percent = true;
        }
        // La potencia va antes que el signo (-2² = -4) y de derecha a izquierda.
        if self.eat(Token::Pow) { return Some((base.powf(self.signed()?.0), false)); }
        Some((base, percent))
    }
}

/// Resultado de una cuenta, o `None` si el texto no es una (un número solo, una fecha, palabras) o no tiene resultado.
pub fn calculate(text: &str, decimal: Decimal) -> Option<f64> {
    let text = text.trim().trim_end_matches('=').trim_start_matches('=').trim();
    if text.is_empty() || text.len() > 300 || is_date(text) { return None; }
    let list = tokens(text, decimal)?;
    let work = list.iter().skip(1).any(|t| !matches!(t, Token::Number(_) | Token::Open | Token::Close)) || list.first() == Some(&Token::Root);
    if !work { return None; }
    let mut reader = Reader { t: &list, at: 0, depth: 0 };
    let (value, _) = reader.sum()?;
    (reader.at == list.len() && value.is_finite()).then_some(value)
}
/// "2026-12-29", "29/12/2026"
fn is_date(text: &str) -> bool {
    ['-', '/'].iter().any(|sep| {
        let p: Vec<&str> = text.split(*sep).collect();
        p.len() == 3 && p.iter().all(|p| (1..=4).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit())) && (p[0].len() == 4 || p[2].len() == 4)
    })
}

/// Con separador de miles, para enseñar: "1,234.5".
pub fn show(value: f64, decimal: Decimal) -> String {
    let plain = copy(value, decimal);
    if plain.contains('e') { return plain; }
    let (sign, rest) = plain.strip_prefix('-').map_or(("", &*plain), |r| ("-", r));
    let (int, frac) = rest.split_once(decimal.sign()).map_or((rest, None), |(i, f)| (i, Some(f)));
    let mut out = String::from(sign);
    for (i, d) in int.char_indices() {
        if i > 0 && (int.len() - i) % 3 == 0 { out.push(decimal.group()); }
        out.push(d);
    }
    if let Some(f) = frac { out.push(decimal.sign()); out.push_str(f); }
    out
}
/// Sin separador de miles, para pegar en otra parte: "1234.5".
pub fn copy(value: f64, decimal: Decimal) -> String {
    // 12 cifras: esconde el ruido binario de 0.1 + 0.2.
    let v: f64 = format!("{value:.11e}").parse().unwrap_or(value);
    let v = if v == 0.0 { 0.0 } else { v };
    let text = if v != 0.0 && !(1e-9..1e15).contains(&v.abs()) { format!("{v:e}") } else { format!("{v}") };
    text.replace('.', &decimal.sign().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn c(s: &str) -> Option<String> { calculate(s, Decimal::Dot).map(|v| copy(v, Decimal::Dot)) }
    fn ok(list: &[(&str, &str)]) { for (s, v) in list { assert_eq!(c(s).as_deref(), Some(*v), "{s}"); } }

    #[test]
    fn precedencia() {
        ok(&[("2+3*4", "14"), ("(2+3)*4", "20"), ("10-4-3", "3"), ("100/10/2", "5"), ("2^3^2", "512"), ("-2^2", "-4"), ("(-2)^2", "4"), ("2^-1", "0.5"), ("2**10", "1024"), ("5--3", "8"), ("5*-3", "-15"),
             ("3²+4²", "25"), ("2*(3+(4-1))^2", "72"), ("7 mod 3", "1"), ("7 % 3", "1"), ("√16", "4"), ("raíz 16 + 1", "5"), ("sqrt(2)^2", "2"), ("√(9)*2", "6")]);
    }
    #[test]
    fn como_lo_escribe_la_gente() {
        ok(&[("3 x 4", "12"), ("3×4", "12"), ("12÷4", "3"), ("2(3+4)", "14"), ("(1+1)(2+2)", "8"), ("2π", "6.28318530718"), ("(2+3", "5"), ("0.1+0.2", "0.3"), ("1/3", "0.333333333333"), ("= 2+2", "4"), ("2+2 =", "4"),
             ("10 más 5 menos 3", "12"), ("10 por 5 entre 2", "25"), ("5−3", "2"), ("(1+2)3", "9"), (".5*4", "2")]);
    }
    #[test]
    fn porcentajes() {
        ok(&[("200+10%", "220"), ("200-10%", "180"), ("10% de 200", "20"), ("200*10%", "20"), ("50%", "0.5"), ("5%+5%", "0.1"), ("100+10%+10%", "121"), ("15% of 80", "12"), ("(100+16%)*2", "232"), ("10%^2", "0.01")]);
    }
    #[test]
    fn coma_o_punto() {
        for (s, dot, comma) in [
            ("1,5", 1.5, 1.5), ("1.5", 1.5, 1.5), ("1,234.5", 1234.5, 1234.5), ("1.234,5", 1234.5, 1234.5), ("1,500", 1500.0, 1.5), ("1.500", 1.5, 1500.0), ("1,234,567", 1_234_567.0, 1_234_567.0),
            ("1.234.567", 1_234_567.0, 1_234_567.0), ("0,500", 0.5, 0.5), ("12 345", 12345.0, 12345.0), ("1'000", 1000.0, 1000.0), ("5.", 5.0, 5.0), (",5", 0.5, 0.5), ("1234,567", 1234.567, 1234.567),
        ] {
            assert_eq!((number(s, Decimal::Dot), number(s, Decimal::Comma)), (Some(dot), Some(comma)), "{s}");
        }
        for s in ["", ".", ",", "1,2,3", "1.23.456", "1.2,3,4", "1,23.4", "a", "1e5", "٣"] { assert_eq!(number(s, Decimal::Dot), None, "{s}"); }
        assert_eq!(calculate("1,500*2", Decimal::Dot), Some(3000.0));
        assert_eq!(calculate("1,5 + 1.234,5", Decimal::Comma), Some(1236.0));
        assert_eq!(calculate("12 000 + 1", Decimal::Dot), Some(12001.0));
    }
    #[test]
    fn no_son_cuentas() {
        for s in ["", "   ", "5", "-5", "(5)", "hola", "c++", "7-zip", "2026-12-29", "29/12/2026", "1/0", "0/0", "√-1", "2+", "*3", "()", "2 3", "3 de 4", "5)", "2+(", "=", "%", "10% (3)", "9^9^9", "a+b", "1..2+1", "format c:", "x", "de", "5 5 5"] {
            assert_eq!(c(s), None, "{s}");
        }
    }
    #[test]
    fn abusos_sin_colgarse() {
        for s in ["(".repeat(290), "-".repeat(290) + "1", "2^".repeat(140) + "1", "1+".repeat(140) + "1", "√".repeat(100) + "4", "((((1".repeat(50)] { calculate(&s, Decimal::Dot); }
        assert_eq!(c(&format!("{}1", "1+".repeat(140))).as_deref(), Some("141"));
    }
    #[test]
    fn formato() {
        for (v, shown, copied) in [(1_234_567.891, "1,234,567.891", "1234567.891"), (-1234.0, "-1,234", "-1234"), (999.0, "999", "999"), (-0.0, "0", "0"), (1e20, "1e20", "1e20"), (1.5e-12, "1.5e-12", "1.5e-12"), (0.0001, "0.0001", "0.0001")] {
            assert_eq!((show(v, Decimal::Dot).as_str(), copy(v, Decimal::Dot).as_str()), (shown, copied));
        }
        assert_eq!((show(1234.5, Decimal::Comma).as_str(), copy(1234.5, Decimal::Comma).as_str()), ("1.234,5", "1234,5"));
    }
    #[test]
    fn cualquier_texto_sin_panico() {
        let parts = ["1", ",", ".", "(", ")", "+", "-", "%", "^", "√", "π", "de", " ", "x", "ñ", "²", "😀", "9999999999"];
        let mut seed = 7u64;
        for _ in 0..20_000 {
            let mut s = String::new();
            for _ in 0..(seed % 12) { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); s.push_str(parts[(seed >> 33) as usize % parts.len()]); }
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            if let Some(v) = calculate(&s, Decimal::Dot) { show(v, Decimal::Dot); }
        }
    }
}
