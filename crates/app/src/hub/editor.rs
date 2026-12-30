//! Texto de varios renglones con cursor, selección y deshacer. Lógica pura: lo dibuja `views::notes`, que le deja la
//! última maqueta para saber dónde cae cada letra.
use crate::app::Key;
use islet_gfx::Page;

const MAX: usize = 100_000;
const UNDO: usize = 100;

#[derive(Default)]
pub struct Editor {
    /// Nota que se edita. None: todavía no se guarda por primera vez.
    pub note: Option<u64>,
    chars: Vec<char>,
    caret: usize,
    anchor: usize,
    /// Columna que se intenta conservar al subir y bajar.
    goal: Option<f32>,
    undo: Vec<(Vec<char>, usize)>,
    /// Se está escribiendo seguido: todo junto es un solo paso de deshacer.
    typing: bool,
    page: Option<Page>,
    /// Dónde quedó dibujado el texto, para los clics.
    pub origin: (f32, f32),
    /// El cursor se movió: hay que traerlo a la vista.
    pub reveal: bool,
    /// Desde cuándo hay cambios sin mandar.
    pub changed: Option<f64>,
}
/// Lo que la tecla pide hacer fuera.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Nothing,
    Copy(String),
    Cut(String),
    Paste,
    Leave,
}

impl Editor {
    pub fn open(&mut self, note: Option<u64>, text: &str) {
        *self = Self { note, chars: text.chars().filter(|c| *c != '\r').collect(), reveal: true, ..Self::default() };
        (self.caret, self.anchor) = (self.chars.len(), self.chars.len());
    }
    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }
    pub fn is_blank(&self) -> bool {
        self.chars.iter().all(|c| c.is_whitespace())
    }
    pub fn caret(&self) -> usize {
        self.caret
    }
    pub fn selection(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }
    pub fn selected(&self) -> String {
        let (a, b) = self.selection();
        self.chars[a..b].iter().collect()
    }
    /// La maqueta del texto tal como está ahora.
    pub fn laid_out(&mut self, p: Page) {
        self.page = Some(p);
    }
    fn edit(&mut self, t: f64, typing: bool) {
        if !(typing && self.typing) {
            if self.undo.len() == UNDO {
                self.undo.remove(0);
            }
            self.undo.push((self.chars.clone(), self.caret));
        }
        // La maqueta ya no es la de este texto.
        (self.typing, self.page, self.goal, self.reveal) = (typing, None, None, true);
        self.changed.get_or_insert(t);
    }
    pub fn insert(&mut self, s: &str, t: f64) {
        let (a, b) = self.selection();
        let room = MAX - (self.chars.len() - (b - a)).min(MAX);
        let new: Vec<char> = s.replace("\r\n", "\n").replace('\r', "\n").chars().filter(|c| matches!(c, '\n' | '\t') || !c.is_control()).take(room).collect();
        // Un renglón o un pegado son su propio paso.
        self.edit(t, new.len() == 1 && new[0] != '\n' && a == b);
        let n = new.len();
        self.chars.splice(a..b, new);
        (self.caret, self.anchor) = (a + n, a + n);
    }
    pub fn erase(&mut self, t: f64) {
        let (a, b) = self.selection();
        if a != b {
            self.edit(t, false);
            self.chars.drain(a..b);
            (self.caret, self.anchor) = (a, a);
        }
    }
    fn go(&mut self, to: usize, select: bool) {
        self.caret = to.min(self.chars.len());
        if !select {
            self.anchor = self.caret;
        }
        (self.typing, self.reveal) = (false, true);
    }
    fn word(&self, from: usize, back: bool) -> usize {
        let (c, mut i) = (&self.chars, from);
        if back {
            while i > 0 && c[i - 1].is_whitespace() {
                i -= 1;
            }
            while i > 0 && !c[i - 1].is_whitespace() {
                i -= 1;
            }
        } else {
            while i < c.len() && !c[i].is_whitespace() {
                i += 1;
            }
            while i < c.len() && c[i].is_whitespace() {
                i += 1;
            }
        }
        i
    }
    fn vertical(&mut self, lines: f32, select: bool) {
        let to = match &self.page {
            Some(p) => {
                let (x, y) = p.caret(self.caret);
                let x = *self.goal.get_or_insert(x);
                let to = y + lines * p.line();
                // Más allá del primer o del último renglón, al principio o al final.
                if to < -0.5 { 0 } else if to > p.height() - 0.5 { self.chars.len() } else { p.at(x, to + p.line() / 2.0) }
            }
            // Recién escrito y sin dibujar todavía: por renglones enteros.
            None => {
                let start = |i: usize| self.chars[..i].iter().rposition(|c| *c == '\n').map_or(0, |n| n + 1);
                let end = |i: usize| self.chars[i..].iter().position(|c| *c == '\n').map_or(self.chars.len(), |n| i + n);
                let (a, b) = (start(self.caret), end(self.caret));
                let col = self.caret - a;
                if lines < 0.0 { if a == 0 { 0 } else { (start(a - 1) + col).min(a - 1) } } else if b == self.chars.len() { b } else { (b + 1 + col).min(end(b + 1)) }
            }
        };
        self.go(to, select);
    }
    fn edge(&mut self, end: bool, select: bool) {
        let to = match &self.page {
            Some(p) => {
                let y = p.caret(self.caret).1 + p.line() / 2.0;
                p.at(if end { f32::MAX } else { 0.0 }, y)
            }
            None if end => self.chars[self.caret..].iter().position(|c| *c == '\n').map_or(self.chars.len(), |n| self.caret + n),
            None => self.chars[..self.caret].iter().rposition(|c| *c == '\n').map_or(0, |n| n + 1),
        };
        self.go(to, select);
    }
    pub fn click(&mut self, x: f32, y: f32, select: bool, double: bool) {
        let Some(p) = &self.page else { return };
        let at = p.at(x - self.origin.0, y - self.origin.1);
        self.goal = None;
        self.go(at, select);
        if double {
            self.anchor = self.word(at.min(self.chars.len()), true);
            self.caret = self.anchor;
            while self.chars.get(self.caret).is_some_and(|c| !c.is_whitespace()) {
                self.caret += 1;
            }
        }
        self.reveal = false;
    }
    pub fn key(&mut self, k: Key, ctrl: bool, shift: bool, t: f64) -> Ask {
        if !matches!(k, Key::Up | Key::Down | Key::PageUp | Key::PageDown) {
            self.goal = None;
        }
        let (a, b) = self.selection();
        match k {
            Key::Left if a != b && !shift && !ctrl => self.go(a, false),
            Key::Right if a != b && !shift && !ctrl => self.go(b, false),
            Key::Left => self.go(if ctrl { self.word(self.caret, true) } else { self.caret.saturating_sub(1) }, shift),
            Key::Right => self.go(if ctrl { self.word(self.caret, false) } else { self.caret + 1 }, shift),
            Key::Up => self.vertical(-1.0, shift),
            Key::Down => self.vertical(1.0, shift),
            Key::PageUp => self.vertical(-10.0, shift),
            Key::PageDown => self.vertical(10.0, shift),
            Key::Home if ctrl => self.go(0, shift),
            Key::End if ctrl => self.go(self.chars.len(), shift),
            Key::Home | Key::End => self.edge(k == Key::End, shift),
            Key::Back | Key::Delete => {
                if a == b {
                    self.anchor = match (k, ctrl) {
                        (Key::Back, true) => self.word(self.caret, true),
                        (Key::Back, _) => self.caret.saturating_sub(1),
                        (_, true) => self.word(self.caret, false),
                        _ => (self.caret + 1).min(self.chars.len()),
                    };
                }
                self.erase(t);
            }
            Key::Enter => self.insert("\n", t),
            Key::All => {
                (self.anchor, self.caret) = (0, self.chars.len());
                self.typing = false;
            }
            Key::Undo => {
                if let Some((chars, caret)) = self.undo.pop() {
                    (self.chars, self.caret, self.anchor) = (chars, caret, caret);
                    (self.typing, self.page, self.reveal) = (false, None, true);
                    self.changed.get_or_insert(t);
                }
            }
            Key::Copy if a != b => return Ask::Copy(self.selected()),
            Key::Cut if a != b => return Ask::Cut(self.selected()),
            Key::Paste => return Ask::Paste,
            Key::Esc => return Ask::Leave,
            Key::Copy | Key::Cut | Key::Space | Key::Tab => {}
        }
        Ask::Nothing
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use islet_gfx::{Color, Gfx, Text};
    fn with(s: &str) -> Editor {
        let mut e = Editor::default();
        e.open(Some(1), s);
        e
    }
    #[test]
    fn escribir_borrar_y_deshacer() {
        let mut e = with("");
        for c in ["h", "o", "l", "a"] {
            e.insert(c, 1.0);
        }
        e.key(Key::Enter, false, false, 2.0);
        e.insert("dos\r\ntres", 3.0);
        assert_eq!((e.text().as_str(), e.changed), ("hola\ndos\ntres", Some(1.0)));
        e.key(Key::Undo, true, false, 4.0);
        assert_eq!(e.text(), "hola\n");
        e.key(Key::Undo, true, false, 4.0);
        e.key(Key::Undo, true, false, 4.0);
        assert_eq!(e.text(), "", "lo tecleado seguido se deshace junto");
        e.key(Key::Undo, true, false, 4.0);
        let mut e = with("uno dos");
        e.key(Key::Back, true, false, 0.0);
        assert_eq!(e.text(), "uno ");
        e.key(Key::All, true, false, 0.0);
        assert_eq!(e.key(Key::Cut, true, false, 0.0), Ask::Cut("uno ".into()));
        e.erase(0.0);
        assert!(e.is_blank() && e.key(Key::Copy, true, false, 0.0) == Ask::Nothing);
    }
    #[test]
    fn subir_y_bajar_conserva_la_columna() {
        let text = "primer renglón\ncorto\ntercer renglón";
        let gfx = Gfx::new_warp().unwrap();
        for laid in [false, true] {
            let mut e = with(text);
            if laid {
                gfx.render_to_pixels(8, 8, 1.0, |c| e.laid_out(c.page(text, 400.0, &Text::new(13.0, Color::WHITE)).unwrap())).unwrap();
            }
            e.key(Key::Up, false, false, 0.0);
            assert_eq!(e.caret(), 20, "al final del corto");
            if laid {
                e.key(Key::Up, false, false, 0.0);
                assert!((10..=14).contains(&e.caret()), "y de vuelta a su columna: {}", e.caret());
            }
            e.key(Key::Home, false, false, 0.0);
            assert!(e.caret() == if laid { 0 } else { 15 });
            e.key(Key::Up, false, false, 0.0);
            e.key(Key::Up, false, false, 0.0);
            assert_eq!(e.caret(), 0);
            e.key(Key::End, true, true, 0.0);
            assert_eq!(e.selected(), text);
        }
    }
    #[test]
    fn clic_y_doble_clic() {
        let mut e = with("abre la puerta");
        let gfx = Gfx::new_warp().unwrap();
        gfx.render_to_pixels(8, 8, 1.0, |c| e.laid_out(c.page("abre la puerta", 400.0, &Text::new(13.0, Color::WHITE)).unwrap())).unwrap();
        e.origin = (10.0, 10.0);
        e.click(10.0, 15.0, false, false);
        assert_eq!(e.caret(), 0);
        e.click(12.0, 15.0, false, true);
        assert_eq!(e.selected(), "abre");
        e.click(900.0, 15.0, true, false);
        assert_eq!(e.selected(), "abre la puerta");
    }
}
