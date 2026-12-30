//! Lo que muestra la isla: el estado común de `core` más el del convertidor, el clima, el navegador, las
//! notificaciones y los FPS, que usan tipos de sus propios crates. Aquí no hay Windows ni hilos.
use crate::fmt;
use islet_convert::{JobId, Outcome, Target};
use islet_core::{Pixels, Shortcut};
use islet_live::{fps::FpsSample, gpu::GpuReading, notifications::{Access, Notification}};
use islet_weather::{Forecast, Place, WeatherError};
use std::{collections::HashMap, ops::{Deref, DerefMut}, path::{Path, PathBuf}, sync::Arc};

#[derive(Clone, Debug, Default)]
pub struct State {
    pub base: islet_core::State,
    pub convert: Convert,
    pub sky: Sky,
    pub notes: Notes,
    pub fps: Fps,
    pub gpu: Option<GpuReading>,
    /// Hay una página guardada en el navegador, a la vista u oculta.
    pub page_open: bool,
    /// Monitor en el que está la isla (`Screen::id`).
    pub screen: String,
    /// Atajos que ya tiene otro programa.
    pub busy_keys: Vec<Shortcut>,
    /// Iconos de los favoritos. None: no tiene.
    pub icons: HashMap<PathBuf, Option<Arc<Pixels>>>,
    /// Windows no quiso esconderla de las capturas.
    pub capture_refused: bool,
    /// Captura, música propia, letra, clima ampliado, traducción, chats y voz.
    pub extra: crate::state_b::Extra,
    pub hub: crate::hub::state::Hub,
    /// Temas propios y de estación.
    pub looks: crate::style::Looks,
    /// Widgets del escritorio.
    pub desk: crate::desk::Desk,
    /// El ahorro de energía de Windows.
    pub saver: bool,
}
impl State {
    /// Toca gastar menos: escenas y personaje se quedan quietos.
    pub fn saving(&self) -> bool {
        self.saver || self.battery.is_some_and(|b| b.percent <= 20 && !b.charging)
    }
}
impl Deref for State {
    type Target = islet_core::State;
    fn deref(&self) -> &islet_core::State {
        &self.base
    }
}
impl DerefMut for State {
    fn deref_mut(&mut self) -> &mut islet_core::State {
        &mut self.base
    }
}

// --- Convertidor ---

/// Archivos esperando que se elija un formato.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Offer {
    pub files: Vec<PathBuf>,
    /// None mientras el convertidor termina de prepararse.
    pub targets: Option<Vec<Target>>,
}
impl Offer {
    pub fn new(files: Vec<PathBuf>) -> Self {
        Self { files, targets: None }
    }
    pub fn hopeless(&self) -> bool {
        self.targets.as_ref().is_some_and(Vec::is_empty)
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub id: JobId,
    pub files: Vec<PathBuf>,
    pub target: Target,
    pub fraction: f32,
    /// Archivos terminados.
    pub done: usize,
    pub outcome: Option<Outcome>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Good,
    /// Unos sí y otros no.
    Partial,
    Bad,
}
#[derive(Clone, Debug, Default)]
pub struct Convert {
    /// Lo que está suspendido sobre la isla.
    pub drag: Option<Offer>,
    /// Lo que espera un formato.
    pub choice: Option<Offer>,
    /// El más nuevo primero.
    pub jobs: Vec<Job>,
}
impl Convert {
    pub fn job(&self, id: JobId) -> Option<&Job> {
        self.jobs.iter().find(|j| j.id == id)
    }
    pub fn active(&self) -> impl Iterator<Item = &Job> {
        self.jobs.iter().filter(|j| j.outcome.is_none())
    }
}

pub fn file_name(p: &Path) -> String {
    p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned()
}
/// "foto.jpg" o "3 archivos".
pub fn files_name(f: &[PathBuf]) -> String {
    match f {
        [one] => file_name(one),
        many => fmt::count(many.len(), "archivo", "archivos"),
    }
}

impl Job {
    pub fn end(&self) -> Option<End> {
        self.outcome.as_ref().map(|o| match (o.outputs.is_empty(), o.failures.is_empty() && !o.cancelled) {
            (false, true) => End::Good,
            (false, false) => End::Partial,
            _ => End::Bad,
        })
    }
    pub fn title(&self) -> String {
        match &self.outcome {
            Some(o) if !o.outputs.is_empty() => files_name(&o.outputs),
            _ => files_name(&self.files),
        }
    }
    /// Lo que está pasando, para la isla compacta.
    pub fn doing(&self) -> String {
        match self.target {
            Target::MergePdf => "Uniendo en un PDF".into(),
            Target::SplitPdf => "Separando páginas".into(),
            t => format!("Convirtiendo a {}", t.label()),
        }
    }
    pub fn percent(&self) -> String {
        format!("{} %", fmt::percent(self.fraction))
    }
    /// Renglón bajo el título.
    pub fn detail(&self) -> String {
        let Some(o) = &self.outcome else {
            let many = if self.files.len() > 1 && self.target != Target::MergePdf { format!(" · {} de {}", self.done, self.files.len()) } else { String::new() };
            return format!("{} · {}{many}", self.doing(), self.percent());
        };
        let mut v = Vec::new();
        if let Some(f) = o.failures.first() {
            let rest = o.failures.len() - 1;
            let who = if self.files.len() > 1 { format!("{}: ", file_name(&f.file)) } else { String::new() };
            v.push(format!("{who}{}", f.message));
            if rest > 0 {
                v.push(format!("Y {} más con error.", rest));
            }
        } else if o.cancelled {
            v.push("Se canceló antes de terminar.".into());
        }
        if !o.skipped.is_empty() {
            v.push(format!("{} ya {} en ese formato.", o.skipped.len(), if o.skipped.len() == 1 { "estaba" } else { "estaban" }));
        }
        v.extend(o.notes.iter().cloned());
        if v.is_empty() {
            v.push(format!("Junto al original · {}", seconds(o.elapsed)));
        }
        v.join(" ")
    }
}
fn seconds(d: std::time::Duration) -> String {
    let s = d.as_secs_f32();
    if s < 60.0 { format!("{:.1} s", s.max(0.1)) } else { fmt::duration(s as u64) }
}

/// Lo que más probablemente se quiere va primero: una foto que casi nadie puede abrir, a JPG.
pub fn by_use(files: &[PathBuf], mut t: Vec<Target>) -> Vec<Target> {
    let odd = |p: &PathBuf| matches!(ext(p).as_str(), "heic" | "heif" | "avif" | "webp" | "jxr" | "dds");
    if files.len() == 1 && files.iter().all(odd) {
        t.sort_by_key(|t| *t != Target::Jpg);
    }
    t
}
pub fn ext(p: &Path) -> String {
    p.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

// --- Clima ---

#[derive(Clone, Debug, Default)]
pub struct Sky {
    pub forecast: Option<Arc<Forecast>>,
    pub error: Option<WeatherError>,
    /// Buscando ciudad aunque ya haya una elegida.
    pub editing: bool,
    /// Búsqueda en curso.
    pub waiting: Option<u64>,
    pub found: Option<Result<Vec<Place>, WeatherError>>,
}
impl Sky {
    pub fn searching(&mut self, on: bool) {
        (self.editing, self.waiting, self.found) = (on, None, None);
    }
}

// --- Notificaciones ---

#[derive(Clone, Debug, Default)]
pub struct Notes {
    pub access: Option<Access>,
    pub list: Vec<Arc<Notification>>,
    /// No molestar.
    pub quiet: bool,
    /// Llegó algo y todavía no se ve su lista.
    pub fresh: bool,
}

// --- FPS ---

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Meter {
    #[default]
    Off,
    /// Con el aviso de administrador en pantalla.
    Asking,
    Running,
    Declined,
    Failed(u32),
}
impl Meter {
    pub fn on(self) -> bool {
        matches!(self, Meter::Asking | Meter::Running)
    }
}
#[derive(Clone, Debug, Default)]
pub struct Fps {
    pub meter: Meter,
    pub sample: Option<FpsSample>,
}
impl Fps {
    /// Lo que se mide si al frente hay un juego.
    pub fn game(&self) -> Option<&FpsSample> {
        self.sample.as_ref().filter(|s| s.game && self.meter == Meter::Running)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use islet_convert::Failure;
    use std::time::Duration;

    fn job(files: &[&str], target: Target, outcome: Option<Outcome>) -> Job {
        Job { id: JobId(1), files: files.iter().map(PathBuf::from).collect(), target, fraction: 0.42, done: 1, outcome }
    }
    #[test]
    fn textos_de_una_conversion() {
        assert_eq!(job(&["C:/a/foto.png"], Target::Jpg, None).detail(), "Convirtiendo a JPG · 42 %");
        assert_eq!(job(&["a.png", "b.png", "c.png"], Target::Jpg, None).detail(), "Convirtiendo a JPG · 42 % · 1 de 3");
        assert_eq!(job(&["a.png", "b.png"], Target::MergePdf, None).detail(), "Uniendo en un PDF · 42 %");
        let ok = Outcome { outputs: vec!["C:/a/foto (2).jpg".into()], elapsed: Duration::from_millis(340), ..Default::default() };
        let j = job(&["C:/a/foto.png"], Target::Jpg, Some(ok.clone()));
        assert_eq!((j.title(), j.detail(), j.end()), ("foto (2).jpg".into(), "Junto al original · 0.3 s".into(), Some(End::Good)));
        let bad = Failure { file: "b.png".into(), message: "Está dañado.".into() };
        let j = job(&["a.png", "b.png"], Target::Jpg, Some(Outcome { failures: vec![bad.clone(), bad.clone()], ..ok }));
        assert_eq!((j.detail(), j.end()), ("b.png: Está dañado. Y 1 más con error.".into(), Some(End::Partial)));
        let j = job(&["b.png"], Target::Jpg, Some(Outcome { failures: vec![bad], ..Default::default() }));
        assert_eq!((j.title(), j.detail(), j.end()), ("b.png".into(), "Está dañado.".into(), Some(End::Bad)));
    }
    #[test]
    fn heic_primero_a_jpg() {
        let t = vec![Target::Pdf, Target::Jpg, Target::Png];
        assert_eq!(by_use(&["a.HEIC".into()], t.clone())[0], Target::Jpg);
        assert_eq!(by_use(&["a.png".into()], t.clone())[0], Target::Pdf);
    }
}
