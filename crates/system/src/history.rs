//! Historial del portapapeles, solo en memoria. Lógica pura.
use islet_core::{ClipContent, ClipItem};
use std::time::SystemTime;

pub const MAX_ITEMS: usize = 40;
pub const MAX_BYTES: usize = 64 << 20;
/// Lo fijado no se desaloja, así que tiene su propio tope.
const MAX_PINNED_ITEMS: usize = MAX_ITEMS - 1;
const MAX_PINNED_BYTES: usize = 48 << 20;

pub fn weight(c: &ClipContent) -> usize {
    match c {
        ClipContent::Text(s) | ClipContent::Link(s) => s.len(),
        ClipContent::Files(v) => v.iter().map(|p| p.as_os_str().len()).sum(),
        ClipContent::Image(p) => p.data.len(),
    }
}

/// El más nuevo primero.
#[derive(Default)]
pub struct History {
    items: Vec<ClipItem>,
    last_id: u64,
}
impl History {
    pub fn items(&self) -> &[ClipItem] {
        &self.items
    }
    pub fn get(&self, id: u64) -> Option<&ClipItem> {
        self.items.iter().find(|i| i.id == id)
    }
    /// false si repite lo último copiado.
    pub fn push(&mut self, content: ClipContent, at: SystemTime) -> bool {
        if self.items.first().is_some_and(|i| i.content == content) {
            return false;
        }
        self.last_id += 1;
        self.items.insert(0, ClipItem { id: self.last_id, content, at, pinned: false });
        // Se desaloja lo más viejo sin fijar, nunca lo recién copiado.
        while self.items.len() > MAX_ITEMS || self.bytes(|_| true) > MAX_BYTES {
            match self.items.iter().rposition(|i| !i.pinned) {
                Some(n) if n > 0 => drop(self.items.remove(n)),
                _ => break,
            }
        }
        true
    }
    /// Alterna el fijado. No fija si lo fijado ya ocupa demasiado.
    pub fn toggle_pin(&mut self, id: u64) -> bool {
        let bytes = self.bytes(|i| i.pinned);
        let count = self.items.iter().filter(|i| i.pinned).count();
        let Some(i) = self.items.iter_mut().find(|i| i.id == id) else { return false };
        if !i.pinned && (count >= MAX_PINNED_ITEMS || bytes + weight(&i.content) > MAX_PINNED_BYTES) {
            return false;
        }
        i.pinned = !i.pinned;
        true
    }
    pub fn remove(&mut self, id: u64) -> bool {
        let n = self.items.len();
        self.items.retain(|i| i.id != id);
        self.items.len() != n
    }
    /// Conserva lo fijado.
    pub fn clear(&mut self) {
        self.items.retain(|i| i.pinned);
    }
    /// Al apagar el historial no queda nada, ni lo fijado.
    pub fn wipe(&mut self) {
        self.items.clear();
    }
    fn bytes(&self, f: impl Fn(&ClipItem) -> bool) -> usize {
        self.items.iter().filter(|i| f(i)).map(|i| weight(&i.content)).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use islet_core::Pixels;
    use std::sync::Arc;
    fn text(s: &str) -> ClipContent {
        ClipContent::Text(s.into())
    }
    fn image(mb: usize, seed: u8) -> ClipContent {
        ClipContent::Image(Arc::new(Pixels { width: 1, height: 1, data: vec![seed; mb << 20] }))
    }
    fn push(h: &mut History, c: ClipContent) -> bool {
        h.push(c, SystemTime::UNIX_EPOCH)
    }

    #[test]
    fn solo_quita_repetidos_seguidos() {
        let mut h = History::default();
        assert!(push(&mut h, text("a")));
        assert!(!push(&mut h, text("a")));
        assert!(push(&mut h, text("b")));
        assert!(push(&mut h, text("a")));
        assert_eq!(h.items().len(), 3);
        assert_eq!(h.items()[0].id, 3);
    }
    #[test]
    fn tope_de_cantidad_respeta_fijados() {
        let mut h = History::default();
        push(&mut h, text("fijo"));
        let id = h.items()[0].id;
        assert!(h.toggle_pin(id));
        for n in 0..100 {
            push(&mut h, text(&n.to_string()));
        }
        assert_eq!(h.items().len(), MAX_ITEMS);
        assert_eq!(h.items()[0].content, text("99"));
        assert!(h.get(id).is_some());
        h.clear();
        assert_eq!(h.items().len(), 1);
        assert!(h.toggle_pin(id));
        h.clear();
        assert!(h.items().is_empty());
    }
    #[test]
    fn con_todo_fijado_sigue_entrando_lo_nuevo() {
        let mut h = History::default();
        for n in 0..MAX_ITEMS {
            push(&mut h, text(&n.to_string()));
        }
        let ids: Vec<_> = h.items().iter().map(|i| i.id).collect();
        assert_eq!(ids.iter().filter(|id| h.toggle_pin(**id)).count(), MAX_ITEMS - 1);
        push(&mut h, text("x"));
        push(&mut h, text("y"));
        assert_eq!(h.items().len(), MAX_ITEMS);
        assert_eq!(h.items()[0].content, text("y"));
    }
    #[test]
    fn tope_de_memoria() {
        let mut h = History::default();
        for n in 0..5 {
            push(&mut h, image(30, n));
        }
        assert_eq!(h.items().len(), 2);
        let ids: Vec<_> = h.items().iter().map(|i| i.id).collect();
        assert!(h.toggle_pin(ids[0]));
        assert!(!h.toggle_pin(ids[1]), "dos de 30 MB pasan del tope de fijados");
    }
    #[test]
    fn quitar_y_borrar_todo() {
        let mut h = History::default();
        push(&mut h, text("a"));
        push(&mut h, text("b"));
        assert!(h.remove(1));
        assert!(!h.remove(1));
        assert!(h.toggle_pin(2));
        h.wipe();
        assert!(h.items().is_empty());
        assert!(!h.toggle_pin(2));
    }
}
