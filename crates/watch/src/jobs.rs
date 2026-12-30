//! Trabajos largos de otros programas, por el porcentaje que ellos mismos ponen en su título ("45% completado").
//!
//! Un título sin porcentaje se olvida sin salir de `percent`; de los demás solo queda el número. Un número suelto no
//! es un trabajo ("100% algodón.txt"): tiene que subir dos veces seguidas.
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub program: String,
    pub percent: u8,
    pub since: Instant,
    /// HWND, para traerla al frente con `front::bring`.
    pub window: isize,
}

/// Aquí un porcentaje en el título es el nombre de una página, un chat, un documento o el aumento de la vista.
const NEVER: [&str; 47] = [
    "chrome", "msedge", "msedgewebview2", "firefox", "opera", "brave", "vivaldi", "iexplore", "browser", "arc", "zen", "librewolf", "waterfox", "floorp", "thorium", "chromium",
    "telegram", "discord", "whatsapp", "slack", "teams", "ms-teams", "signal", "outlook", "olk", "thunderbird",
    "winword", "excel", "powerpnt", "onenote", "notepad", "notepad++", "code", "acrobat", "acrord32", "sumatrapdf", "foxitpdfreader",
    "photoshop", "illustrator", "mspaint", "photos", "i_view64", "xnview", "gimp", "krita", "spotify", "vlc",
];
pub fn is_excluded(exe: &str) -> bool {
    let exe = exe.to_lowercase();
    // "gimp-2.10", "Telegram Desktop", "WhatsApp.Root".
    NEVER.iter().any(|n| exe.strip_prefix(n).is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphabetic())))
}

/// Porcentaje de avance que anuncia un título, si lo hay.
pub fn percent(title: &str) -> Option<u8> {
    // Lo normal, casi siempre: ni un "%".
    if !title.contains('%') || title.len() > 400 { return None; }
    let title = title.trim_matches(|c: char| c.is_whitespace() || is_mark(c));
    let mut found: Vec<(bool, bool, u8)> = Vec::new();
    for (at, _) in title.match_indices('%') {
        let before = title[..at].trim_end();
        let start = before.rfind(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ','))).map_or(0, |i| i + before[i..].chars().next().map_or(1, char::len_utf8));
        let Some(value) = whole(&before[start..]) else { continue };
        let (head, tail) = (&title[..start], &title[at + 1..]);
        // "+5%", "-3%", "20-30%", "@ 66%", "v2%", "$5%": cotizaciones, rangos, aumentos y nombres.
        if head.ends_with(|c: char| matches!(c, '+' | '-' | '−' | '±' | '@' | '$' | '€' | '#' | '_' | '/' | '×') || c.is_alphanumeric()) || head.trim_end().ends_with('@') { continue; }
        if tail.starts_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '%' | '-')) || is_offer(tail) || is_zoom(head) { continue; }
        let first = head.chars().count() <= 24 && !head.contains(|c: char| c.is_ascii_digit());
        let last = tail.chars().all(|c| c.is_whitespace() || matches!(c, ')' | ']' | '}' | '.' | '…' | '-' | '|'));
        let boxed = head.ends_with(['(', '[']) && tail.starts_with([')', ']']);
        found.push((first, last || boxed, value));
    }
    // "45% Extrayendo 100% algodón.zip": manda el del principio.
    found.iter().find(|f| f.0).or_else(|| found.iter().rfind(|f| f.1)).map(|f| f.2)
}
/// Marcas de dirección que Windows mete en títulos mezclados con árabe o hebreo.
fn is_mark(c: char) -> bool { matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') }
fn whole(number: &str) -> Option<u8> {
    let (int, frac) = number.split_once(['.', ',']).unwrap_or((number, "0"));
    let digits = |s: &str, max| (1..=max).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(int, 3) || !digits(frac, 6) { return None; }
    int.parse().ok().filter(|v| *v <= 100)
}
fn is_offer(tail: &str) -> bool {
    let next = tail.trim_start().split(|c: char| !c.is_alphabetic()).find(|w| !w.is_empty() && !w.eq_ignore_ascii_case("de")).unwrap_or("").to_lowercase();
    ["off", "descuento", "dto", "gratis", "gratuito", "free", "discount", "sale", "menos", "zoom", "algodón", "cotton", "real", "natural"].contains(&next.as_str())
}
fn is_zoom(head: &str) -> bool { head.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '(' | '[' | '=')).to_lowercase().ends_with("zoom") }

/// Un trabajo más corto que esto no merece aviso de "terminó".
const WORTH: Duration = Duration::from_secs(4);
/// Tanto rato en 100 % ya es haber terminado, aunque la ventana siga abierta.
const SETTLED: Duration = Duration::from_secs(5);
/// Un número quieto tanto tiempo es una pausa o un error que alguien dejó abierto.
const STUCK: Duration = Duration::from_secs(15 * 60);

struct Track { job: Job, rises: u32, changed: Instant, over: bool }
#[derive(Default)]
pub(crate) struct Tracker(HashMap<isize, Track>);

impl Tracker {
    pub fn knows(&self, window: isize) -> bool { self.0.contains_key(&window) }
    /// Trabajos de verdad, el más reciente primero.
    pub fn list(&self) -> Vec<Job> {
        let mut jobs: Vec<Job> = self.0.values().filter(|t| t.rises >= 2 && !t.over).map(|t| t.job.clone()).collect();
        jobs.sort_by_key(|j| std::cmp::Reverse((j.since, j.window)));
        jobs
    }
    /// `program` solo se averigua la primera vez; `None` = no interesa.
    pub fn see(&mut self, window: isize, percent: u8, now: Instant, program: impl FnOnce() -> Option<String>) {
        let Some(t) = self.0.get_mut(&window) else {
            if let Some(program) = program() {
                self.0.insert(window, Track { job: Job { program, percent, since: now, window }, rises: 0, changed: now, over: false });
            }
            return;
        };
        if percent == t.job.percent { return; }
        if percent > t.job.percent { t.rises += 1; }
        // Bajar casi a cero es pasar al siguiente archivo; bajar a otro número no es avanzar.
        else if percent > 5 || t.over { t.rises = 0; t.job.since = now; }
        (t.job.percent, t.changed, t.over) = (percent, now, false);
    }
    /// La ventana se cerró o su título ya no lleva porcentaje. Devuelve el programa si terminó.
    pub fn gone(&mut self, window: isize, now: Instant) -> Option<String> {
        let t = self.0.remove(&window)?;
        (t.rises >= 2 && !t.over && t.job.percent >= 90 && now - t.job.since >= WORTH).then_some(t.job.program)
    }
    /// Una vez por segundo mientras haya trabajos a la vista. Devuelve los programas que terminaron.
    pub fn tick(&mut self, now: Instant, alive: impl Fn(isize) -> bool) -> Vec<String> {
        let dead: Vec<isize> = self.0.keys().copied().filter(|w| !alive(*w)).collect();
        let mut done: Vec<String> = dead.into_iter().filter_map(|w| self.gone(w, now)).collect();
        for t in self.0.values_mut().filter(|t| t.rises >= 2 && !t.over) {
            if t.job.percent == 100 && now - t.changed >= SETTLED {
                t.over = true;
                if now - t.job.since >= WORTH { done.push(t.job.program.clone()); }
            } else if now - t.changed >= STUCK { t.over = true; }
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const S: Duration = Duration::from_secs(1);

    #[test]
    fn titulos_con_avance() {
        for (title, value) in [
            ("45% completado", 45), ("45 % completado", 45), ("0% complete", 0), ("100% completado", 100), ("7,5% Comprimiendo", 7), ("99.98% listo", 99),
            ("45% Extrayendo 100% algodón.zip", 45), ("Extrayendo de película 2024.rar (45%)", 45), ("Codificando: 12.5%", 12), ("Descargando - 33%", 33),
            ("[78%] HandBrake", 78), ("Copiando [12%] de 3 archivos", 12), ("video.mp4 (60%) - Programa 2.0", 60), ("\u{200e}45% completado", 45), ("Paso 2 de 3 - 45%", 45), ("Progreso 5%…", 5),
        ] { assert_eq!(percent(title), Some(value), "{title}"); }
    }
    #[test]
    fn titulos_que_no_son_avance() {
        for title in [
            "", "%", "Documento", "%TEMP%", "100%25", "50% off en zapatos", "100% gratis", "50% de descuento", "Todo 20-30% más barato aquí", "AAPL +5%", "Bolsa -3%", "foto.psd @ 66.7% (RGB/8)",
            "foto.png - Zoom: 50%", "Zoom (50%)", "150%", "1234%", "1.2.3%", "v2%", "informe 2024 al 45% del plan anual", "a%b%c", "45%_final.txt", ".%", "5.%", "٤٥%", "100% real",
            "Reporte: las 10 empresas con 45% de avance",
        ] { assert_eq!(percent(title), None, "{title}"); }
        assert_eq!(percent(&format!("45% {}", "a".repeat(500))), None);
    }
    #[test]
    fn navegadores_y_documentos_fuera() {
        for exe in ["chrome", "MSEDGE", "firefox", "Telegram", "gimp-2.10", "Photoshop", "WhatsApp.Root", "Code"] { assert!(is_excluded(exe), "{exe}"); }
        for exe in ["explorer", "7zG", "WinRAR", "HandBrake", "codecguide", "zenmap", "arcade", "operator"] { assert!(!is_excluded(exe), "{exe}"); }
    }

    fn feed(t: &mut Tracker, values: &[u8], now: &mut Instant) {
        for v in values {
            t.see(1, *v, *now, || Some("7-Zip".into()));
            *now += S;
        }
    }
    #[test]
    fn hace_falta_que_suba_dos_veces() {
        let (mut t, mut now) = (Tracker::default(), Instant::now());
        feed(&mut t, &[100, 100, 100], &mut now);
        assert!(t.list().is_empty() && t.gone(1, now).is_none(), "un número quieto no es un trabajo");
        feed(&mut t, &[3, 4], &mut now);
        assert!(t.list().is_empty());
        feed(&mut t, &[5], &mut now);
        assert_eq!((t.list().len(), t.list()[0].percent), (1, 5));
        // Un aumento de vista sube y baja.
        let mut t = Tracker::default();
        feed(&mut t, &[50, 67, 50, 67, 50], &mut now);
        assert!(t.list().is_empty());
    }
    #[test]
    fn terminar_no_es_cancelar() {
        let mut now = Instant::now();
        let mut t = Tracker::default();
        feed(&mut t, &[10, 50, 80, 95, 99], &mut now);
        assert_eq!(t.gone(1, now).as_deref(), Some("7-Zip"));
        feed(&mut t, &[10, 20, 30, 40, 50], &mut now);
        assert_eq!(t.gone(1, now), None, "se cerró a la mitad");
        // Tan rápido que nadie lo esperaba.
        let mut t = Tracker::default();
        for v in [10, 60, 99] { t.see(1, v, now, || Some("x".into())); }
        assert_eq!(t.gone(1, now), None);
    }
    #[test]
    fn varios_archivos_seguidos_son_un_trabajo() {
        let (mut t, mut now) = (Tracker::default(), Instant::now());
        feed(&mut t, &[10, 60, 100, 0, 30], &mut now);
        assert_eq!(t.list().len(), 1);
    }
    #[test]
    fn quedarse_en_cien_avisa_una_vez_y_se_quita() {
        let (mut t, mut now) = (Tracker::default(), Instant::now());
        feed(&mut t, &[10, 60, 100], &mut now);
        assert!(t.tick(now, |_| true).is_empty() && t.list().len() == 1);
        now += SETTLED;
        assert_eq!(t.tick(now, |_| true), ["7-Zip"]);
        assert!(t.list().is_empty() && t.tick(now + S, |_| true).is_empty() && t.gone(1, now).is_none());
    }
    #[test]
    fn ventana_muerta_o_atorada() {
        let (mut t, mut now) = (Tracker::default(), Instant::now());
        feed(&mut t, &[10, 60, 70], &mut now);
        assert!(t.tick(now + STUCK, |_| true).is_empty() && t.list().is_empty());
        feed(&mut t, &[80], &mut now);
        assert_eq!(t.list().len(), 1, "si se mueve otra vez, vuelve");
        assert!(t.tick(now, |_| false).is_empty() && !t.knows(1));
        let mut t = Tracker::default();
        t.see(9, 5, now, || None);
        assert!(!t.knows(9));
    }
}
