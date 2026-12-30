//! Interruptores de lo que la isla vigila y avisa. Todo es local: nada de esto sale de la PC.
use serde::Serialize;
use serde_json::{Map, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Modules {
    /// Aviso breve al cambiar el volumen o el brillo.
    pub levels: bool,
    pub downloads: bool,
    /// Programas que anuncian un porcentaje en el título de su ventana.
    pub jobs: bool,
    pub caps_lock: bool,
    /// Idioma del teclado.
    pub layout: bool,
    /// Quién usa la cámara y el micrófono.
    pub privacy: bool,
    /// Llamada de Discord.
    pub calls: bool,
    /// Batería baja de los dispositivos Bluetooth.
    pub devices: bool,
    /// Abrirse en lo que importa ahora en vez de donde se estaba.
    pub ready: bool,
}
impl Default for Modules {
    fn default() -> Self {
        Self { levels: true, downloads: true, jobs: true, caps_lock: true, layout: true, privacy: true, calls: true, devices: true, ready: false }
    }
}
impl Modules {
    fn flags(&mut self) -> [(&'static str, &mut bool); 9] {
        [
            ("levels", &mut self.levels), ("downloads", &mut self.downloads), ("jobs", &mut self.jobs), ("caps_lock", &mut self.caps_lock), ("layout", &mut self.layout),
            ("privacy", &mut self.privacy), ("calls", &mut self.calls), ("devices", &mut self.devices), ("ready", &mut self.ready),
        ]
    }
    /// (lo que se pudo leer, si se entendió completo). Uno dañado queda apagado: ante la duda, no se vigila.
    pub fn read(v: &Map<String, Value>) -> (Self, bool) {
        let (mut m, mut whole) = (Self::default(), true);
        for (name, flag) in m.flags() {
            match v.get(name) {
                None => {}
                Some(Value::Bool(b)) => *flag = *b,
                Some(_) => (*flag, whole) = (false, false),
            }
        }
        (m, whole)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn read(s: &str) -> (Modules, bool) {
        Modules::read(&serde_json::from_str(s).unwrap())
    }
    #[test]
    fn cada_interruptor_se_guarda_y_se_lee() {
        for i in 0..Modules::default().flags().len() {
            let mut m = Modules::default();
            *m.flags()[i].1 ^= true;
            assert_eq!(read(&serde_json::to_string(&m).unwrap()), (m, true));
        }
        assert_eq!(serde_json::to_value(Modules::default()).unwrap().as_object().unwrap().len(), Modules::default().flags().len());
    }
    #[test]
    fn uno_danado_no_se_lleva_a_los_demas() {
        assert_eq!(read("{}"), (Modules::default(), true));
        assert_eq!(read(r#"{"jobs":false,"privacy":"sí","ready":true}"#), (Modules { jobs: false, privacy: false, ready: true, ..Modules::default() }, false));
        assert_eq!(read(r#"{"del futuro":3}"#), (Modules::default(), true));
    }
}
