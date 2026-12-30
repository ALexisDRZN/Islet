//! Atajos globales: qué combinación abre qué. Datos puros; registrarlos en Windows toca a `app`.
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use std::fmt;

/// Combinación de teclas. Se guarda como "Ctrl+Alt+Space".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Código virtual de Windows. Solo los que `name` conoce.
    pub key: u8,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadChord {
    /// Tecla que no sirve de atajo, o que no se entendió.
    Key,
    /// Sin Ctrl ni Alt se comería una tecla de escribir.
    Bare,
    /// Ctrl y una letra: copiar, guardar, deshacer…
    Common,
    /// La usa Windows.
    Windows,
}
impl BadChord {
    pub fn message(self) -> &'static str {
        match self {
            BadChord::Key => "Esa tecla no sirve de atajo",
            BadChord::Bare => "Añade Ctrl o Alt",
            BadChord::Common => "La usan los programas: añade Alt o Mayús",
            BadChord::Windows => "Esa combinación es de Windows",
        }
    }
}

const SPACE: u8 = 0x20;
const TAB: u8 = 0x09;
const ESC: u8 = 0x1B;
const DELETE: u8 = 0x2E;
const F1: u8 = 0x70;
const F4: u8 = 0x73;
/// (código, nombre guardado, nombre a la vista)
const NAMED: [(u8, &str, &str); 15] = [
    (SPACE, "Space", "Espacio"),
    (0x0D, "Enter", "Entrar"),
    (0x21, "PageUp", "Re Pág"),
    (0x22, "PageDown", "Av Pág"),
    (0x23, "End", "Fin"),
    (0x24, "Home", "Inicio"),
    (0x25, "Left", "Izquierda"),
    (0x26, "Up", "Arriba"),
    (0x27, "Right", "Derecha"),
    (0x28, "Down", "Abajo"),
    (0x2C, "PrintScreen", "Impr Pant"),
    (0x2D, "Insert", "Insert"),
    (DELETE, "Delete", "Supr"),
    (TAB, "Tab", "Tab"),
    (ESC, "Esc", "Esc"),
];
fn name(key: u8, shown: bool) -> Option<String> {
    match key {
        b'A'..=b'Z' | b'0'..=b'9' => Some((key as char).to_string()),
        F1..=0x87 => Some(format!("F{}", key - F1 + 1)),
        _ => NAMED.iter().find(|n| n.0 == key).map(|n| if shown { n.2 } else { n.1 }.to_owned()),
    }
}

impl Chord {
    pub const fn new(ctrl: bool, alt: bool, shift: bool, key: u8) -> Self {
        Self { ctrl, alt, shift, key }
    }
    /// ¿Se puede registrar sin estorbar? No sabe si otro programa ya la tiene.
    pub fn check(self) -> Result<Self, BadChord> {
        let Self { ctrl, alt, shift, key } = self;
        let _ = name(key, false).ok_or(BadChord::Key)?;
        let function = (F1..=0x87).contains(&key);
        match (ctrl, alt) {
            _ if key == ESC || key == TAB => Err(BadChord::Windows),
            (true, true) if key == DELETE => Err(BadChord::Windows),
            (_, true) if key == F4 => Err(BadChord::Windows),
            // Impr Pant sola ya es la captura de Windows.
            (false, false) if !(function && shift) => Err(BadChord::Bare),
            (true, false) if !shift && !function => Err(BadChord::Common),
            _ => Ok(self),
        }
    }
    pub fn parse(s: &str) -> Result<Self, BadChord> {
        let mut c = Self::new(false, false, false, 0);
        for part in s.split('+').map(str::trim) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" => c.ctrl = true,
                "alt" => c.alt = true,
                "shift" => c.shift = true,
                k if c.key == 0 => c.key = (1..=u8::MAX).find(|v| name(*v, false).is_some_and(|n| n.eq_ignore_ascii_case(k))).ok_or(BadChord::Key)?,
                _ => return Err(BadChord::Key),
            }
        }
        c.check()
    }
    fn join(self, shown: bool) -> String {
        let mods = [(self.ctrl, "Ctrl"), (self.alt, "Alt"), (self.shift, if shown { "Mayús" } else { "Shift" })];
        let parts: Vec<String> = mods.into_iter().filter(|m| m.0).map(|m| m.1.to_owned()).chain(name(self.key, shown)).collect();
        parts.join(if shown { " + " } else { "+" })
    }
    /// "Ctrl + Alt + Espacio"
    pub fn label(self) -> String {
        self.join(true)
    }
}
impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.join(false))
    }
}

/// Lo que puede tener atajo global.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shortcut {
    Open,
    Command,
    Region,
    Record,
    Picker,
    Tuck,
    ReadText,
    Screen,
    /// Hablar mientras se mantiene.
    Voice,
}
impl Shortcut {
    pub const ALL: [Shortcut; 9] = [Shortcut::Open, Shortcut::Command, Shortcut::Region, Shortcut::Record, Shortcut::Picker, Shortcut::Tuck, Shortcut::ReadText, Shortcut::Screen, Shortcut::Voice];
    fn key(self) -> &'static str {
        match self {
            Shortcut::Open => "open",
            Shortcut::Command => "command",
            Shortcut::Region => "region",
            Shortcut::Record => "record",
            Shortcut::Picker => "picker",
            Shortcut::Tuck => "tuck",
            Shortcut::ReadText => "readtext",
            Shortcut::Screen => "screen",
            Shortcut::Voice => "voice",
        }
    }
    /// Abrir la isla y la barra de comandos traen uno: los demás los elige el usuario, para no quitarle teclas a otros
    /// programas.
    pub fn default_chord(self) -> Option<Chord> {
        match self {
            Shortcut::Open => Some(Chord::new(true, true, false, SPACE)),
            Shortcut::Command => Some(Chord::new(true, true, false, b'J')),
            _ => None,
        }
    }
    /// Cómo se guarda quedarse sin atajo. El de la barra de comandos no venía puesto y se guardaba vacío sin que nadie lo
    /// hubiera quitado: para él, vacío es que nunca se eligió.
    fn unset(self) -> &'static str {
        if self == Shortcut::Command { NONE } else { "" }
    }
}
const NONE: &str = "none";
/// El atajo de cada cosa. Lo que falte en el archivo toma su valor de fábrica; "" y "none" son sin atajo.
#[derive(Clone, Debug, PartialEq)]
pub struct Shortcuts([Option<Chord>; Shortcut::ALL.len()]);
impl Default for Shortcuts {
    fn default() -> Self {
        Self(Shortcut::ALL.map(Shortcut::default_chord))
    }
}
impl Shortcuts {
    pub fn get(&self, s: Shortcut) -> Option<Chord> {
        self.0[s as usize]
    }
    pub fn set(&mut self, s: Shortcut, c: Option<Chord>) {
        self.0[s as usize] = c;
    }
    /// Quién más usa ya esa combinación.
    pub fn owner(&self, c: Chord, except: Shortcut) -> Option<Shortcut> {
        Shortcut::ALL.into_iter().find(|s| *s != except && self.get(*s) == Some(c))
    }
    /// (lo que se entendió, si se entendió todo)
    pub(crate) fn read(v: &Map<String, Value>) -> (Self, bool) {
        let (mut out, mut whole) = (Self::default(), true);
        let never = |s: Shortcut| s == Shortcut::Command && v.get(s.key()).is_none_or(|t| t.as_str() == Some(""));
        for s in Shortcut::ALL {
            match v.get(s.key()) {
                None => {}
                _ if never(s) => {}
                Some(Value::String(t)) if t.is_empty() || t == NONE => out.set(s, None),
                Some(Value::String(t)) => match Chord::parse(t) {
                    Ok(c) => out.set(s, Some(c)),
                    Err(_) => whole = false,
                },
                Some(_) => whole = false,
            }
        }
        // El que se estrena no le quita su combinación a otro.
        let new = Shortcut::Command;
        if never(new) && out.get(new).is_some_and(|c| out.owner(c, new).is_some()) {
            out.set(new, None);
        }
        // Dos cosas con la misma combinación: se la queda la primera.
        for s in Shortcut::ALL {
            if out.get(s).is_some_and(|c| Shortcut::ALL.into_iter().take_while(|o| *o != s).any(|o| out.get(o) == Some(c))) {
                out.set(s, None);
            }
        }
        (out, whole)
    }
}
impl Serialize for Shortcuts {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_map(Shortcut::ALL.map(|k| (k.key(), self.get(k).map_or(k.unset().into(), |c| c.to_string()))))
    }
}
impl<'de> Deserialize<'de> for Shortcuts {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Self::read(&Map::deserialize(d)?).0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ida_y_vuelta() {
        for s in ["Ctrl+Alt+Space", "Alt+Q", "Ctrl+Shift+F9", "Ctrl+Alt+Shift+PageDown", "Shift+F13", "Ctrl+F5"] {
            assert_eq!(Chord::parse(s).map(|c| c.to_string()).as_deref(), Ok(s));
        }
        assert_eq!(Chord::parse(" alt + ctrl + space ").unwrap().label(), "Ctrl + Alt + Espacio");
    }
    #[test]
    fn combinaciones_que_estorbarian() {
        for (s, e) in [
            ("Ctrl+C", BadChord::Common), ("A", BadChord::Bare), ("Shift+A", BadChord::Bare), ("F5", BadChord::Bare), ("PrintScreen", BadChord::Bare), ("Alt+F4", BadChord::Windows), ("Ctrl+Alt+Delete", BadChord::Windows),
            ("Alt+Tab", BadChord::Windows), ("Ctrl+Shift+Esc", BadChord::Windows), ("Ctrl+Alt", BadChord::Key), ("", BadChord::Key), ("Ctrl+Alt+Ñ", BadChord::Key), ("Alt+Q+W", BadChord::Key),
        ] {
            assert_eq!(Chord::parse(s), Err(e), "{s}");
        }
    }
    #[test]
    fn sin_duplicados() {
        let v = |s: &str| serde_json::from_str::<Map<String, Value>>(s).unwrap();
        let (k, whole) = Shortcuts::read(&v(r#"{"command":"Ctrl+Alt+Space","region":"Alt+Q","record":"nada","picker":"","otro":1}"#));
        assert!(!whole);
        assert_eq!(k.get(Shortcut::Open), Shortcut::Open.default_chord());
        assert_eq!((k.get(Shortcut::Command), k.get(Shortcut::Record)), (None, None));
        assert_eq!(k.owner(Chord::parse("Alt+Q").unwrap(), Shortcut::Open), Some(Shortcut::Region));
        assert_eq!(k.owner(Chord::parse("Alt+Q").unwrap(), Shortcut::Region), None);
        assert_eq!(Shortcuts::read(&v(r#"{"open":""}"#)).0.get(Shortcut::Open), None, "se puede quitar");
    }
    #[test]
    fn la_barra_estrena_atajo_sin_pisar_a_nadie() {
        let read = |s: &str| Shortcuts::read(&serde_json::from_str(s).unwrap());
        let command = |s: &str| read(s).0.get(Shortcut::Command).map(|c| c.to_string());
        // Los de antes: sin él, o vacío porque no traía ninguno.
        for old in ["{}", r#"{"open":"Alt+Q"}"#, r#"{"command":""}"#] {
            assert_eq!(command(old).as_deref(), Some("Ctrl+Alt+J"), "{old}");
        }
        assert_eq!(command(r#"{"command":"Alt+W"}"#).as_deref(), Some("Alt+W"));
        let (k, whole) = read(r#"{"command":"","tuck":"Ctrl+Alt+J"}"#);
        assert!(whole && k.get(Shortcut::Command).is_none() && k.get(Shortcut::Tuck).is_some());
        // Quitarlo a propósito dura.
        let mut k = Shortcuts::default();
        k.set(Shortcut::Command, None);
        let (again, whole) = read(&serde_json::to_string(&k).unwrap());
        assert!(whole && again == k);
    }
}
