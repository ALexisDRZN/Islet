//! Lo que hay al frente y el puntero que pasa volando: cuándo la isla se quita de en medio. Lógica pura.
use std::path::Path;

/// ¿Está este programa en la lista? Cada entrada es un nombre ("juego.exe" o "juego"), una ruta completa o una carpeta.
pub fn matches(list: &[String], path: &Path) -> bool {
    let clean = |s: &str| s.trim().trim_matches('"').replace('/', "\\").to_lowercase();
    let path = clean(&path.to_string_lossy());
    let name = path.rsplit('\\').next().unwrap_or_default();
    list.iter().map(|t| clean(t)).any(|t| {
        let t = t.trim_end_matches('\\');
        if t.is_empty() {
            false
        } else if t.contains('\\') || t.ends_with(':') {
            path.strip_prefix(t).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
        } else {
            name == t || name.strip_suffix(".exe") == Some(t)
        }
    })
}

/// ¿Se quita la isla? `blocked`: hay un programa de la lista; `covered`: algo ocupa toda la pantalla y así se eligió.
/// Una alarma que suena se ve siempre: si no, no habría cómo pararla.
pub fn hides(blocked: bool, covered: bool, alarm: bool) -> bool {
    (blocked || covered) && !alarm
}

/// Píxeles físicos por segundo a partir de los cuales el puntero va de paso.
pub const RUSH: f32 = 1200.0;
/// Velocidad con los últimos movimientos, el más nuevo primero: (x, y, milisegundos).
pub fn speed(points: &[(i32, i32, u32)]) -> f32 {
    const WINDOW: u32 = 60;
    let Some(new) = points.first() else { return 0.0 };
    let recent: Vec<_> = points.iter().take_while(|p| new.2.wrapping_sub(p.2) <= WINDOW).collect();
    let took = recent.last().map_or(0, |p| new.2.wrapping_sub(p.2));
    // El reloj de Windows avanza a saltos: con menos, la cuenta no dice nada.
    if took < 8 {
        return 0.0;
    }
    let far: f32 = recent.windows(2).map(|w| ((w[0].0 - w[1].0) as f32).hypot((w[0].1 - w[1].1) as f32)).sum();
    far * 1000.0 / took as f32
}

/// La isla mientras cede el paso: casi transparente y sin recibir clics.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ghost {
    /// Desde cuándo está quieto el puntero, y dónde.
    still: (f64, f32, f32),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pass {
    Going,
    /// Ya salió de la isla.
    Gone,
    /// Se detuvo encima, desde este momento: la quería a ella.
    Stayed(f64),
}
impl Ghost {
    /// Lo que tarda en creer que se detuvo.
    const STOP: f64 = 0.35;
    const STILL: f32 = 5.0;
    pub fn new(t: f64, x: f32, y: f32) -> Self {
        Self { still: (t, x, y) }
    }
    /// `at`: el puntero, si sigue sobre la isla.
    pub fn step(&mut self, t: f64, at: Option<(f32, f32)>) -> Pass {
        let Some((x, y)) = at else { return Pass::Gone };
        if (x - self.still.1).hypot(y - self.still.2) > Self::STILL {
            self.still = (t, x, y);
        }
        if t - self.still.0 >= Self::STOP { Pass::Stayed(self.still.0) } else { Pass::Going }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn programas_elegidos() {
        let yes = |t: &str| matches(&[t.to_owned()], Path::new(r"D:\Juegos\Carreras\Bin\Carreras.exe"));
        for t in ["carreras.exe", "Carreras", r"d:\juegos\carreras\bin\carreras.exe", r"D:\Juegos", r"D:\Juegos\", "D:/Juegos/Carreras", "\"D:\\Juegos\"", "D:\\"] {
            assert!(yes(t), "{t}");
        }
        for t in ["", "  ", "carrera", "bin", r"D:\Jueg", r"C:\Juegos", "\\"] {
            assert!(!yes(t), "{t}");
        }
        assert!(!matches(&[], Path::new("a.exe")));
    }
    #[test]
    fn velocidad_del_puntero() {
        assert_eq!(speed(&[]), 0.0);
        assert_eq!(speed(&[(0, 0, 100), (50, 0, 100)]), 0.0, "sin tiempo no hay velocidad");
        assert!((speed(&[(100, 0, 1050), (50, 0, 1025), (0, 0, 1000)]) - 2000.0).abs() < 1.0);
        // Lo de antes de la pausa no cuenta.
        assert!(speed(&[(100, 0, 5000), (98, 0, 4980), (0, 0, 1000)]) < 200.0);
        // El contador de Windows da la vuelta cada 49 días.
        assert!(speed(&[(100, 0, 10), (0, 0, u32::MAX - 29)]) > RUSH);
    }
    #[test]
    fn cede_mientras_no_se_detenga() {
        let mut g = Ghost::new(0.0, 0.0, 10.0);
        for i in 1..20 {
            assert_eq!(g.step(i as f64 * 0.03, Some((i as f32 * 8.0, 10.0))), Pass::Going);
        }
        assert_eq!(g.step(0.60, Some((152.0, 11.0))), Pass::Going);
        assert_eq!(g.step(0.95, Some((153.0, 12.0))), Pass::Stayed(19.0 * 0.03));
        assert_eq!(g.step(1.0, None), Pass::Gone);
    }
    #[test]
    fn una_alarma_se_ve_aunque_haya_que_ocultarse() {
        assert!(hides(true, false, false) && hides(false, true, false) && !hides(false, false, false));
        assert!(!hides(true, false, true) && !hides(false, true, true) && !hides(true, true, true));
    }
}
