//! Lo que el usuario eligió de aspecto y compañía: qué tema lleva puesto, el personaje y los widgets del escritorio.
//! Los temas propios viven en `temas.json`, que es de `app`; aquí solo consta cuál se lleva.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Tema puesto. `Config::theme` sigue siendo el de siempre: a él se vuelve si el elegido ya no existe.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Wear {
    /// El de `Config::theme`.
    #[default]
    Classic,
    /// Uno de estación, por su nombre ("night").
    Season(String),
    /// Uno del usuario, por su número en `temas.json`.
    Own(u64),
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pal { #[default] Dune, Cone, Berg }
impl Pal { pub const ALL: [Pal; 3] = [Pal::Dune, Pal::Cone, Pal::Berg]; }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Style {
    pub wear: Wear,
    /// El personaje, en la compacta en reposo y en Inicio.
    pub buddy: bool,
    pub pal: Pal,
    /// Widgets del escritorio a la vista. En pausa no se pierden: se cierran sus ventanas.
    pub widgets: bool,
}
impl Default for Style {
    fn default() -> Self {
        Self { wear: Wear::Classic, buddy: true, pal: Pal::Dune, widgets: true }
    }
}
impl Style {
    /// Campo por campo, como `Config`. (lo que se entendió, si fue todo)
    pub(crate) fn read(mut v: Map<String, Value>) -> (Self, bool) {
        fn take<T: serde::de::DeserializeOwned>(v: &mut Map<String, Value>, key: &str, to: &mut T) -> bool {
            v.remove(key).is_none_or(|v| serde_json::from_value(v).map(|v| *to = v).is_ok())
        }
        let mut s = Self::default();
        let whole = [take(&mut v, "wear", &mut s.wear), take(&mut v, "buddy", &mut s.buddy), take(&mut v, "pal", &mut s.pal), take(&mut v, "widgets", &mut s.widgets)];
        (s, whole == [true; 4])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn read(s: &str) -> (Style, bool) {
        Style::read(serde_json::from_str(s).unwrap())
    }
    #[test]
    fn un_dano_no_se_lleva_lo_demas() {
        assert_eq!(read("{}"), (Style::default(), true));
        for wear in [Wear::Classic, Wear::Season("night".into()), Wear::Own(7)] {
            let s = Style { wear, buddy: false, pal: Pal::Berg, widgets: false };
            assert_eq!(read(&serde_json::to_string(&s).unwrap()), (s, true));
        }
        assert_eq!(read(r#"{"wear":{"own":"x"},"buddy":false,"pal":"dragon","widgets":3}"#), (Style { buddy: false, ..Style::default() }, false));
    }
}
