//! Caché con presupuesto que descarta lo menos usado. Lógica pura.
use std::{collections::HashMap, hash::Hash};

pub(crate) struct Cache<K, V> {
    map: HashMap<K, Entry<V>>,
    tick: u64,
    used: usize,
    budget: usize,
}
struct Entry<V> {
    value: V,
    cost: usize,
    last: u64,
}

impl<K: Hash + Eq + Clone, V: Clone> Cache<K, V> {
    pub fn new(budget: usize) -> Self {
        Self { map: HashMap::new(), tick: 0, used: 0, budget }
    }
    pub fn get(&mut self, k: &K) -> Option<V> {
        self.tick += 1;
        let e = self.map.get_mut(k)?;
        e.last = self.tick;
        Some(e.value.clone())
    }
    pub fn put(&mut self, k: K, value: V, cost: usize) {
        self.tick += 1;
        self.remove(&k);
        if self.used + cost > self.budget {
            self.shrink((self.budget / 4 * 3).saturating_sub(cost));
        }
        self.used += cost;
        self.map.insert(k, Entry { value, cost, last: self.tick });
    }
    pub fn remove(&mut self, k: &K) {
        if let Some(e) = self.map.remove(k) {
            self.used -= e.cost;
        }
    }
    /// Quita lo que no cumpla `keep`.
    pub fn retain(&mut self, keep: impl Fn(&K, &V) -> bool) {
        let used = &mut self.used;
        self.map.retain(|k, e| {
            let ok = keep(k, &e.value);
            if !ok {
                *used -= e.cost;
            }
            ok
        });
    }
    pub fn clear(&mut self) {
        self.map.clear();
        self.used = 0;
    }
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.map.len()
    }
    fn shrink(&mut self, to: usize) {
        let mut v: Vec<_> = self.map.iter().map(|(k, e)| (e.last, k.clone())).collect();
        v.sort_unstable_by_key(|e| e.0);
        for (_, k) in v {
            if self.used <= to {
                break;
            }
            self.remove(&k);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn descarta_lo_menos_usado() {
        let mut c = Cache::new(8);
        for i in 0..8 {
            c.put(i, i * 10, 1);
        }
        assert_eq!(c.get(&0), Some(0));
        c.put(100, 1, 1);
        assert_eq!(c.get(&0), Some(0), "se usó hace poco");
        assert_eq!(c.get(&1), None);
        assert!(c.len() <= 6 && c.used == c.len());
        c.put(100, 2, 3);
        assert_eq!((c.get(&100), c.used), (Some(2), c.len() + 2));
        c.retain(|k, _| *k == 100);
        assert_eq!((c.len(), c.used), (1, 3));
        c.put(5, 5, 999);
        assert_eq!(c.get(&5), Some(5), "lo que no cabe igual sirve hasta el siguiente");
        c.clear();
        assert_eq!(c.used, 0);
    }
}
