//! Campo de texto de un renglón: contenido, cursor y selección. Lógica pura, en caracteres (no bytes).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Field {
    chars: Vec<char>,
    caret: usize,
    /// Otro extremo de la selección.
    anchor: usize,
    /// Desplazamiento horizontal cuando el texto no cabe.
    pub scroll: f32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    WordLeft,
    WordRight,
    Home,
    End,
}
pub const MAX: usize = 200;

impl Field {
    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }
    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }
    pub fn len(&self) -> usize {
        self.chars.len()
    }
    pub fn caret(&self) -> usize {
        self.caret
    }
    pub fn prefix(&self, n: usize) -> String {
        self.chars[..n.min(self.chars.len())].iter().collect()
    }
    pub fn selection(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }
    pub fn selected(&self) -> String {
        let (a, b) = self.selection();
        self.chars[a..b].iter().collect()
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    pub fn set(&mut self, s: &str) {
        self.clear();
        self.insert(s);
    }
    pub fn insert(&mut self, s: &str) {
        self.erase();
        let room = MAX - self.chars.len().min(MAX);
        let new: Vec<char> = s.chars().map(|c| if c == '\n' || c == '\t' { ' ' } else { c }).filter(|c| !c.is_control()).take(room).collect();
        let n = new.len();
        self.chars.splice(self.caret..self.caret, new);
        self.caret += n;
        self.anchor = self.caret;
    }
    /// Borra la selección. true si había algo.
    pub fn erase(&mut self) -> bool {
        let (a, b) = self.selection();
        self.chars.drain(a..b);
        (self.caret, self.anchor) = (a, a);
        a != b
    }
    pub fn backspace(&mut self, word: bool) {
        self.delete_to(if word { Move::WordLeft } else { Move::Left });
    }
    pub fn delete(&mut self, word: bool) {
        self.delete_to(if word { Move::WordRight } else { Move::Right });
    }
    fn delete_to(&mut self, m: Move) {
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
            Move::Home => 0,
            Move::End => c.len(),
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
        self.caret = match (select, a != b, m) {
            (false, true, Move::Left) => a,
            (false, true, Move::Right) => b,
            _ => self.target(m),
        };
        if !select {
            self.anchor = self.caret;
        }
    }
    pub fn place(&mut self, at: usize, select: bool) {
        self.caret = at.min(self.chars.len());
        if !select {
            self.anchor = self.caret;
        }
    }
    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.chars.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escribir_y_borrar() {
        let mut f = Field::default();
        f.insert("Reunión mañana");
        f.step(Move::WordLeft, false);
        assert_eq!(f.caret(), 8);
        f.insert("de ");
        assert_eq!(f.text(), "Reunión de mañana");
        f.backspace(true);
        assert_eq!(f.text(), "Reunión mañana");
        f.step(Move::End, false);
        f.backspace(false);
        f.backspace(false);
        assert_eq!(f.text(), "Reunión maña");
        f.step(Move::Home, false);
        f.delete(true);
        assert_eq!(f.text(), "maña");
    }
    #[test]
    fn seleccion() {
        let mut f = Field::default();
        f.set("uno dos");
        f.step(Move::WordLeft, true);
        assert_eq!(f.selected(), "dos");
        f.step(Move::Left, false);
        assert_eq!((f.caret(), f.selected()), (4, "".into()));
        f.select_all();
        f.insert("ñ\n\u{7}x");
        assert_eq!(f.text(), "ñ x");
        f.insert(&"a".repeat(500));
        assert_eq!(f.len(), MAX);
    }
}
