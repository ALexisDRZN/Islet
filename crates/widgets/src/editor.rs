//! Texto que se escribe en un widget: contenido, cursor, selección y corte en renglones. Lógica pura, en caracteres.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Editor {
    chars: Vec<char>,
    pub caret: usize,
    /// Otro extremo de la selección.
    anchor: usize,
    /// Un renglón (pendientes, opciones) o varios (notas).
    pub multi: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move { Left, Right, WordLeft, WordRight, Home, End }
const MAX_LINE: usize = 200;
/// El mismo tope que en la isla: ahí se sigue escribiendo la misma nota.
const MAX_NOTE: usize = 100_000;
/// Más larga, escribirla en una tarjeta va a tirones: se abre en la isla.
const MAX_HERE: usize = 4000;

impl Editor {
    /// Una nota entra entera, mida lo que mida: al guardarla no puede faltarle nada de lo que tenía.
    pub fn new(text: &str, multi: bool) -> Self {
        let mut e = Self { multi, ..Self::default() };
        if multi {
            e.chars = text.replace("\r\n", "\n").replace('\r', "\n").chars().collect();
            e.place(e.chars.len(), false);
        } else {
            e.insert(text);
        }
        e
    }
    /// ¿Se puede escribir cómodamente aquí?
    pub fn fits(text: &str) -> bool {
        text.chars().nth(MAX_HERE).is_none()
    }
    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }
    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }
    pub fn selection(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }
    pub fn selected(&self) -> String {
        let (a, b) = self.selection();
        self.chars[a..b].iter().collect()
    }
    pub fn insert(&mut self, s: &str) {
        self.erase();
        let room = if self.multi { MAX_NOTE } else { MAX_LINE }.saturating_sub(self.chars.len());
        let keep = |c: char| if c == '\n' && self.multi { Some(c) } else if c == '\n' || c == '\t' { Some(' ') } else { (!c.is_control()).then_some(c) };
        let new: Vec<char> = s.chars().filter_map(keep).take(room).collect();
        let n = new.len();
        self.chars.splice(self.caret..self.caret, new);
        self.place(self.caret + n, false);
    }
    /// Borra la selección. true si había algo.
    pub fn erase(&mut self) -> bool {
        let (a, b) = self.selection();
        self.chars.drain(a..b);
        self.place(a, false);
        a != b
    }
    /// Borra hasta donde llevaría `m`, o la selección si la hay.
    pub fn delete(&mut self, m: Move) {
        if self.caret == self.anchor {
            self.anchor = self.target(m);
        }
        self.erase();
    }
    fn target(&self, m: Move) -> usize {
        let c = &self.chars;
        let mut i = self.caret;
        match m {
            Move::Left => i.saturating_sub(1),
            Move::Right => (i + 1).min(c.len()),
            Move::Home => c[..i].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1),
            Move::End => c[i..].iter().position(|c| *c == '\n').map_or(c.len(), |p| i + p),
            Move::WordLeft => {
                while i > 0 && c[i - 1].is_whitespace() {
                    i -= 1;
                }
                while i > 0 && !c[i - 1].is_whitespace() {
                    i -= 1;
                }
                i
            }
            Move::WordRight => {
                while i < c.len() && !c[i].is_whitespace() {
                    i += 1;
                }
                while i < c.len() && c[i].is_whitespace() {
                    i += 1;
                }
                i
            }
        }
    }
    pub fn step(&mut self, m: Move, select: bool) {
        let (a, b) = self.selection();
        // Sin mayúsculas, la flecha primero suelta la selección hacia su lado.
        let to = match (select, a != b, m) {
            (false, true, Move::Left) => a,
            (false, true, Move::Right) => b,
            _ => self.target(m),
        };
        self.place(to, select);
    }
    pub fn place(&mut self, at: usize, select: bool) {
        self.caret = at.min(self.chars.len());
        if !select {
            self.anchor = self.caret;
        }
    }
    pub fn select_all(&mut self) {
        (self.anchor, self.caret) = (0, self.chars.len());
    }
}

/// Corta en renglones de `width`. Cada uno es un tramo de caracteres [inicio, fin) sin su salto de línea.
/// `measure` da el ancho de un trozo de texto.
pub fn wrap(text: &str, width: f32, mut measure: impl FnMut(&str) -> f32) -> Vec<(usize, usize)> {
    let c: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let (mut start, mut i, mut w) = (0, 0, 0.0);
    while i < c.len() {
        if c[i] == '\n' {
            out.push((start, i));
            (i, w) = (i + 1, 0.0);
            start = i;
            continue;
        }
        // Una palabra con los espacios que la siguen; estos pueden colgar del margen.
        let word = c[i..].iter().position(|c| c.is_whitespace()).map_or(c.len(), |p| i + p);
        let end = c[word..].iter().position(|c| *c == '\n' || !c.is_whitespace()).map_or(c.len(), |p| word + p);
        let mut ww = measure(&c[i..word].iter().collect::<String>());
        if w > 0.0 && w + ww > width {
            out.push((start, i));
            (start, w) = (i, 0.0);
        }
        // Una palabra más larga que el renglón se parte.
        let mut from = i;
        while ww > width && word - from > 1 {
            let mut n = from + 1;
            while n < word && measure(&c[from..n + 1].iter().collect::<String>()) <= width {
                n += 1;
            }
            out.push((start, n));
            (start, from) = (n, n);
            ww = measure(&c[from..word].iter().collect::<String>());
        }
        w += ww + if end > word { measure(&c[word..end].iter().map(|_| '\u{a0}').collect::<String>()) } else { 0.0 };
        i = end;
    }
    out.push((start, c.len()));
    out
}
/// Renglón en el que cae el cursor.
pub fn line_of(lines: &[(usize, usize)], caret: usize) -> usize {
    lines.iter().rposition(|l| l.0 <= caret).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escribir() {
        let mut e = Editor::new("uno dos\ntres", true);
        e.step(Move::Home, false);
        assert_eq!(e.caret, 8);
        e.step(Move::Left, false);
        e.delete(Move::WordLeft);
        assert_eq!(e.text(), "uno \ntres");
        e.select_all();
        assert_eq!(e.selected(), "uno \ntres");
        e.insert("a\tb\u{7}");
        assert_eq!((e.text(), e.caret), ("a b".into(), 3));
        assert_eq!(Editor::new("a\nb", false).text(), "a b");
        assert_eq!(Editor::new(&"x".repeat(900), false).text().len(), MAX_LINE);
        let mut e = Editor::new("hola", false);
        e.delete(Move::Right);
        e.step(Move::Left, true);
        e.step(Move::Left, false);
        assert_eq!((e.caret, e.text()), (3, "hola".into()));
    }
    #[test]
    fn una_nota_larga_no_se_recorta() {
        let long: String = "Á línea con\ttabulador\n".chars().cycle().take(100_000).collect();
        assert!(!Editor::fits(&long) && Editor::fits(&long.chars().take(MAX_HERE).collect::<String>()));
        for text in [long.clone(), long + "y lo que pase del tope"] {
            let mut e = Editor::new(&text, true);
            assert!(e.text() == text);
            e.insert("x");
            assert!(e.text().starts_with(&text), "lleno: no cabe más, pero no falta nada");
        }
        assert_eq!(Editor::new("a\r\nb\rc", true).text(), "a\nb\nc");
    }
    #[test]
    fn renglones() {
        let w = |t: &str, n: f32| -> Vec<String> { wrap(t, n, |s| s.chars().count() as f32).iter().map(|l| t.chars().skip(l.0).take(l.1 - l.0).collect()).collect() };
        assert_eq!(w("hola mundo cruel", 10.0), ["hola mundo ", "cruel"]);
        assert_eq!(w("a\n\nb\n", 10.0), ["a", "", "b", ""]);
        assert_eq!(w("abcdefghij kl", 4.0), ["abcd", "efgh", "ij ", "kl"]);
        assert_eq!(w("", 4.0), [""]);
        // Nada se pierde ni se repite.
        let t = "Lorem ipsum dolor sit amet, consectetur  adipiscing\nelit supercalifragilisticoespialidoso fin";
        for n in 1..30 {
            assert_eq!(w(t, n as f32).concat(), t.replace('\n', ""), "ancho {n}");
        }
        let l = wrap("hola mundo\ncruel", 5.0, |s| s.chars().count() as f32);
        assert_eq!((line_of(&l, 0), line_of(&l, 5), line_of(&l, 10), line_of(&l, 11), line_of(&l, 16)), (0, 1, 1, 2, 2));
    }
}
