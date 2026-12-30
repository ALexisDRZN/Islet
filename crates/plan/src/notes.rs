//! Notas rápidas. El texto se comparte con `Arc`: publicar la lista a cada tecla no copia las notas.
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    hash::{BuildHasher, Hasher, RandomState},
    sync::Arc,
};
use windows::Win32::Globalization::{NormalizationD, NormalizeString};

/// Borradas que aún se pueden recuperar.
const TRASH: usize = 20;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub id: u64,
    /// Completo, sin recortar.
    pub text: Arc<str>,
    /// Segundos desde 1970.
    pub created: u64,
    pub edited: u64,
    #[serde(default)]
    pub pinned: bool,
}
impl Note {
    /// Primera línea con texto, para las listas.
    pub fn title(&self) -> &str {
        self.text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("")
    }
}

/// Número al azar: se puede dar sin esperar a leer el archivo.
pub fn new_id() -> u64 {
    RandomState::new().build_hasher().finish().max(1)
}

/// Notas que contienen todas las palabras, sin distinguir acentos ni mayúsculas. Conserva el orden.
pub fn search(notes: &[Note], query: &str) -> Vec<Note> {
    let query = fold(query);
    let words: Vec<&str> = query.split_whitespace().collect();
    let hit = |n: &&Note| {
        let t = fold(&n.text);
        words.iter().all(|w| t.contains(w))
    };
    notes.iter().filter(hit).cloned().collect()
}
fn fold(s: &str) -> String {
    let plain = |s: &str| s.chars().filter(|c| !matches!(*c, '\u{300}'..='\u{36F}')).flat_map(char::to_lowercase).collect();
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    let w: Vec<u16> = s.encode_utf16().collect();
    // Ninguna letra se descompone en más de cuatro unidades de forma habitual; si no cupiera, se busca sin descomponer.
    let mut o = vec![0u16; w.len() * 4 + 16];
    // SAFETY: ambos búferes viven durante la llamada y se pasan con su tamaño.
    let n = unsafe { NormalizeString(NormalizationD, &w, Some(&mut o)) };
    if n > 0 {
        plain(&String::from_utf16_lossy(&o[..n as usize]))
    } else {
        plain(s)
    }
}

#[derive(Default)]
pub struct Notes {
    list: Vec<Note>,
    trash: Vec<Note>,
}
impl Notes {
    /// Suma lo que había en el disco a lo que ya se escribió en esta sesión, que manda.
    pub fn merge(&mut self, saved: Vec<Note>) {
        let known: HashSet<u64> = self.list.iter().chain(&self.trash).map(|n| n.id).collect();
        let mut seen = HashSet::new();
        for mut n in saved.into_iter().filter(|n| !known.contains(&n.id)) {
            // Archivo editado a mano: dos notas con el mismo número siguen siendo dos notas.
            if !seen.insert(n.id) {
                n.id = new_id();
            }
            self.list.push(n);
        }
        self.sort();
    }
    fn sort(&mut self) {
        self.list.sort_by_key(|n| std::cmp::Reverse((n.pinned, n.edited, n.created, n.id)));
    }
    fn find(&mut self, id: u64) -> Option<&mut Note> {
        self.list.iter_mut().find(|n| n.id == id)
    }
    pub fn list(&self) -> &[Note] {
        &self.list
    }
    /// Una nota en blanco recién abierta no merece guardarse.
    pub fn to_save(&self) -> Vec<Note> {
        self.list.iter().filter(|n| !n.text.trim().is_empty()).cloned().collect()
    }
    pub fn create(&mut self, id: u64, text: String, now: u64) -> bool {
        self.list.push(Note { id, text: text.into(), created: now, edited: now, pinned: false });
        self.sort();
        true
    }
    pub fn edit(&mut self, id: u64, text: &str, now: u64) -> bool {
        let Some(n) = self.find(id).filter(|n| *n.text != *text) else { return false };
        n.text = text.into();
        n.edited = now;
        self.sort();
        true
    }
    pub fn pin(&mut self, id: u64, pinned: bool) -> bool {
        let Some(n) = self.find(id).filter(|n| n.pinned != pinned) else { return false };
        n.pinned = pinned;
        self.sort();
        true
    }
    pub fn delete(&mut self, id: u64) -> bool {
        let Some(i) = self.list.iter().position(|n| n.id == id) else { return false };
        if self.trash.len() == TRASH {
            self.trash.remove(0);
        }
        self.trash.push(self.list.remove(i));
        true
    }
    pub fn undo(&mut self, id: u64) -> bool {
        let Some(i) = self.trash.iter().position(|n| n.id == id) else { return false };
        self.list.push(self.trash.remove(i));
        self.sort();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn order(n: &Notes) -> Vec<u64> {
        n.list.iter().map(|n| n.id).collect()
    }
    #[test]
    fn orden_y_deshacer() {
        let mut n = Notes::default();
        for i in 1..=4 {
            n.create(i, format!("nota {i}"), 100 + i);
        }
        assert_eq!(order(&n), [4, 3, 2, 1]);
        assert!(n.pin(1, true) && !n.pin(1, true));
        assert!(n.edit(2, "nota dos", 200) && !n.edit(2, "nota dos", 300) && !n.edit(9, "x", 1));
        assert_eq!(order(&n), [1, 2, 4, 3]);
        let before = n.list[1].clone();
        assert!(n.delete(2) && !n.delete(2));
        assert_eq!(order(&n), [1, 4, 3]);
        assert!(n.undo(2) && !n.undo(2));
        assert_eq!(n.list[1], before);
    }
    #[test]
    fn la_papelera_tiene_tope() {
        let mut n = Notes::default();
        (0..30).for_each(|i| assert!(n.create(i, "x".into(), i)));
        (0..30).for_each(|i| assert!(n.delete(i)));
        assert!(!n.undo(9) && n.undo(10) && n.undo(29));
    }
    #[test]
    fn el_disco_no_pisa_lo_escrito() {
        let mut n = Notes::default();
        n.create(1, "nuevo".into(), 50);
        n.create(3, "borrada".into(), 50);
        n.delete(3);
        let old = |id, text: &str| Note { id, text: text.into(), created: 1, edited: 1, pinned: false };
        n.merge(vec![old(1, "viejo"), old(2, "otra"), old(3, "borrada")]);
        assert_eq!(n.list.iter().map(|n| &*n.text).collect::<Vec<_>>(), ["nuevo", "otra"]);
        n.merge(vec![old(7, "a"), old(7, "b")]);
        assert_eq!(n.list.len(), 4);
        assert_ne!(n.list[2].id, n.list[3].id);
    }
    #[test]
    fn buscar_sin_acentos() {
        let mut n = Notes::default();
        n.create(1, "Comprar PIÑATA y café".into(), 1);
        n.create(2, "cafe\u{301} con Ángel".into(), 2);
        n.create(3, "straße, ÇA VA, Ελληνικά".into(), 3);
        let f = |q: &str| search(&n.list, q).iter().map(|n| n.id).collect::<Vec<_>>();
        assert_eq!(f("CAFÉ"), [2, 1]);
        assert_eq!(f("  angel   cafe "), [2]);
        assert_eq!(f("piñata"), [1]);
        assert_eq!(f("ca va ελληνικα"), [3]);
        assert_eq!(f("").len(), 3);
        assert!(f("té").is_empty());
    }
    #[test]
    fn titulo_y_notas_en_blanco() {
        let mut n = Notes::default();
        n.create(1, " \n\n  Lista \nleche".into(), 1);
        n.create(2, "  \n".into(), 2);
        assert_eq!((n.list[1].title(), n.list[0].title()), ("Lista", ""));
        assert_eq!(n.to_save().len(), 1);
    }
}
