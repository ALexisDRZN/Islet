//! Qué widgets hay, dónde y con qué opciones: `widgets.json`.
use crate::{grid::Home, model::{Kind, Size}, time::Date};
use islet_core::files;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::{Path, PathBuf}};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Metric { #[default] Cpu, Gpu, Memory, Net }

/// Opciones de todos los tipos; cada uno usa las suyas.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Opts {
    pub digital: bool,
    pub seconds: bool,
    pub visualizer: bool,
    /// Lo que mide Sistema en tamaño S.
    pub metric: Metric,
    pub title: String,
    /// "2027-08-15"
    pub date: String,
    /// Día en que se puso la fecha: de ahí arranca el anillo de avance.
    pub since: String,
    pub note: Option<u64>,
    /// Foto o carpeta.
    pub path: Option<PathBuf>,
    pub shuffle: bool,
    pub every: u32,
    pub south: bool,
    pub rhythm: u8,
}
impl Default for Opts {
    fn default() -> Self {
        Self { digital: false, seconds: false, visualizer: true, metric: Metric::Cpu, title: String::new(), date: String::new(), since: String::new(), note: None, path: None, shuffle: true, every: 60, south: false, rhythm: 0 }
    }
}
impl Opts {
    pub fn target(&self) -> Option<Date> {
        date(&self.date)
    }
}
pub fn date(s: &str) -> Option<Date> {
    crate::time::parse_date(s, Date::default())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Widget {
    pub id: u64,
    pub kind: Kind,
    pub size: Size,
    pub home: Home,
    #[serde(default)]
    pub opts: Opts,
}

/// Vasos por día; compartido por todos los widgets de agua.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Water {
    pub goal: u8,
    pub days: BTreeMap<String, u8>,
}
impl Default for Water {
    fn default() -> Self {
        Self { goal: 8, days: BTreeMap::new() }
    }
}
impl Water {
    pub fn on(&self, d: Date) -> u8 {
        self.days.get(&d.iso()).copied().unwrap_or(0)
    }
    pub fn add(&mut self, d: Date, n: i32) {
        let v = (self.on(d) as i32 + n).clamp(0, 30) as u8;
        self.days.insert(d.iso(), v);
        // Dos semanas bastan para la gráfica.
        while self.days.len() > 14 {
            self.days.pop_first();
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Store {
    pub widgets: Vec<Widget>,
    pub water: Water,
}

/// Lo leído y si se puede guardar encima: un archivo que no se deja leer ni copiar no se toca.
pub fn load(path: &Path) -> (Store, bool) {
    match files::read(path) {
        Ok(None) => (Store::default(), true),
        Ok(Some(b)) => {
            let (s, whole) = parse(&b);
            (s, whole || files::back_up(path).is_ok())
        }
        Err(_) => (Store::default(), false),
    }
}
/// Uno a uno: un widget que no se entienda no se lleva a los demás.
fn parse(b: &[u8]) -> (Store, bool) {
    let Ok(Value::Object(mut v)) = serde_json::from_slice(b) else { return (Store::default(), false) };
    let (mut s, mut whole) = (Store::default(), true);
    match v.remove("widgets") {
        Some(Value::Array(list)) => {
            for w in list {
                match serde_json::from_value::<Widget>(w) {
                    Ok(w) if !s.widgets.iter().any(|k| k.id == w.id) => s.widgets.push(w),
                    _ => whole = false,
                }
            }
        }
        None => {}
        Some(_) => whole = false,
    }
    if let Some(w) = v.remove("water") {
        match serde_json::from_value::<Water>(w) {
            Ok(w) => s.water = Water { goal: w.goal.clamp(1, 20), ..w },
            Err(_) => whole = false,
        }
    }
    (s, whole)
}
pub fn save(path: &Path, s: &Store) -> std::io::Result<()> {
    files::write_atomic(path, &serde_json::to_vec_pretty(&json!({ "version": 1, "widgets": s.widgets, "water": s.water }))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn widget(id: u64, kind: Kind) -> Widget {
        Widget { id, kind, size: Size::M, home: Home { screen: "m".into(), col: 1, row: 2, cols: 22, rows: 11 }, opts: Opts { title: "Viaje".into(), note: Some(4), ..Opts::default() } }
    }
    #[test]
    fn ida_y_vuelta_y_danos() {
        let dir = std::env::temp_dir().join(format!("islet-widgets-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("widgets.json");
        assert_eq!(load(&f), (Store::default(), true));
        let mut s = Store { widgets: vec![widget(1, Kind::Clock), widget(2, Kind::Note)], ..Store::default() };
        s.water.add(Date { year: 2026, month: 12, day: 29 }, 3);
        save(&f, &s).unwrap();
        assert_eq!(load(&f), (s.clone(), true));
        assert!(!dir.join("widgets.json.bak").exists());
        // Un tipo del futuro: los demás siguen y el original queda aparte.
        let odd = String::from_utf8(std::fs::read(&f).unwrap()).unwrap().replacen("\"clock\"", "\"hologram\"", 1);
        std::fs::write(&f, &odd).unwrap();
        let (got, ok) = load(&f);
        assert!(ok && got.widgets == s.widgets[1..] && got.water == s.water);
        assert_eq!(std::fs::read_to_string(dir.join("widgets.json.bak")).unwrap(), odd);
        for bad in [&b"{"[..], b"[]", b"", b"{\"widgets\":7}"] {
            std::fs::write(&f, bad).unwrap();
            assert_eq!(load(&f), (Store::default(), true));
        }
        // Opciones viejas sin los campos nuevos.
        assert!(parse(br#"{"widgets":[{"id":1,"kind":"moon","size":"S","home":{"screen":"","col":0,"row":0,"cols":9,"rows":9},"opts":{"south":true}}]}"#).0.widgets[0].opts.south);
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn agua() {
        let mut w = Water::default();
        let d = Date { year: 2026, month: 12, day: 1 };
        w.add(d, -1);
        assert_eq!(w.on(d), 0);
        for i in 0..20 {
            w.add(Date::from_days(d.days() + i), 2);
        }
        assert_eq!((w.days.len(), w.on(d), w.on(Date::from_days(d.days() + 19))), (14, 0, 2));
    }
}
