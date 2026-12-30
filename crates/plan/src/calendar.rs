//! Calendarios del usuario: de dónde salen, cuándo se consultan y qué eventos hay que avisar.
use crate::{
    disk,
    ics::{self, CalEvent, Calendar, Warning},
    link::{may_follow, Secret},
    time::{Now, Zone, DAY},
};
use islet_net::{Fail, Limits, NetError};
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    collections::HashSet,
    fmt,
    io::Read as _,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

const REFRESH: Duration = Duration::from_secs(15 * 60);
/// Enlace muerto o servicio que pide calma.
const SLOW: Duration = Duration::from_secs(60 * 60);
/// Al volver de la suspensión la red tarda un poco.
const AFTER_RESUME: Duration = Duration::from_secs(5);
const HORIZON: i64 = 60 * DAY;
/// Aviso antes de un evento.
pub const NOTICE: i64 = 600;
/// Con la PC recién despierta, entrar unos minutos tarde a una reunión todavía sirve.
const NOTICE_LATE: i64 = 300;
const MAX_SOURCES: usize = 10;
/// iCloud reparte cada calendario a otro servidor suyo; más saltos que estos ya no son normales.
const HOPS: u32 = 5;

/// Servidor, ruta y si hay que cancelar. Se sustituye en las pruebas.
pub type Net = Arc<dyn Fn(&str, &str, &dyn Fn() -> bool) -> Result<Vec<u8>, Fail> + Send + Sync>;
pub fn net() -> Net {
    let limits = Limits { total: Duration::from_secs(60), step_ms: 15_000, max_body: ics::MAX_BYTES };
    Arc::new(move |h, p, c| {
        let strange = Cell::new(false);
        let allow = |to: &str| {
            strange.set(!may_follow(h, to));
            !strange.get()
        };
        islet_net::get_following(h, p, HOPS, &limits, &allow, c).map_err(|e| if strange.get() { NetError::Server(302).into() } else { e })
    })
}

/// Nunca lleva el enlace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarError {
    Offline,
    NoConnection,
    Timeout,
    NotSecure,
    RateLimited,
    /// El servidor manda a una dirección ajena a los servicios de calendario conocidos.
    Redirected,
    NotFound,
    Denied,
    Server(u16),
    BadResponse,
    NotCalendar,
    FileMissing,
    FileUnreadable,
    /// Lo cifró otro usuario u otra instalación de Windows.
    Locked,
}
impl fmt::Display for CalendarError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::Offline => "Sin internet está activado.",
            Self::NoConnection => "No se pudo conectar con el servidor del calendario.",
            Self::Timeout => "El servidor del calendario tardó demasiado.",
            Self::NotSecure => "La conexión con el servidor no es segura.",
            Self::RateLimited => "El servidor pidió esperar. Se intentará más tarde.",
            Self::Redirected => "El enlace lleva a un sitio que Islet no reconoce y no se siguió. Cópialo de nuevo desde el calendario o usa un archivo .ics.",
            Self::NotFound => "El enlace ya no existe. Cópialo de nuevo desde el calendario.",
            Self::Denied => "El servidor no permite leer ese enlace. Usa la dirección secreta o pública en formato iCal.",
            Self::Server(n) => return write!(f, "El servidor del calendario respondió con un error ({n})."),
            Self::BadResponse => "La respuesta no se entiende o pasa de 10 MB.",
            Self::NotCalendar => "Eso no es un calendario iCal.",
            Self::FileMissing => "El archivo ya no está donde estaba.",
            Self::FileUnreadable => "No se pudo leer el archivo.",
            Self::Locked => "No se pudo descifrar el enlace guardado. Quita el calendario y pégalo otra vez.",
        })
    }
}
impl std::error::Error for CalendarError {}
impl From<NetError> for CalendarError {
    fn from(e: NetError) -> Self {
        match e {
            NetError::Offline => Self::Offline,
            NetError::NoConnection => Self::NoConnection,
            NetError::Timeout => Self::Timeout,
            NetError::NotSecure => Self::NotSecure,
            NetError::RateLimited => Self::RateLimited,
            NetError::BadResponse => Self::BadResponse,
            NetError::Server(300..=399) => Self::Redirected,
            NetError::Server(404 | 410) => Self::NotFound,
            NetError::Server(401 | 403) => Self::Denied,
            NetError::Server(n) => Self::Server(n),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceStatus {
    Loading,
    Ready,
    /// Los eventos que ya se tenían siguen en la lista.
    Failed(CalendarError),
}
#[derive(Clone, Debug, PartialEq)]
pub struct CalendarSource {
    pub id: u64,
    pub name: String,
    /// Archivo local; si no, enlace.
    pub is_file: bool,
    pub status: SourceStatus,
    /// Última lectura correcta (segundos desde 1970).
    pub updated: Option<u64>,
    pub warnings: Vec<Warning>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CalendarView {
    pub sources: Vec<CalendarSource>,
    /// Desde la medianoche de hoy hasta dentro de 60 días, por orden de inicio.
    pub events: Arc<Vec<CalEvent>>,
}
impl CalendarView {
    /// Lo que no ha terminado en `now` (segundos desde 1970).
    pub fn upcoming(&self, now: u64) -> impl Iterator<Item = &CalEvent> {
        self.events.iter().filter(move |e| e.end > now || e.start >= now)
    }
}

#[derive(Clone)]
enum Place {
    Link { secret: Secret, sealed: String },
    /// Se conserva tal cual: quizá otro día se pueda abrir.
    Locked { sealed: String },
    File(String),
}
#[derive(Clone, Serialize, Deserialize)]
pub struct SavedSource {
    id: u64,
    /// Cifrado con DPAPI.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file: Option<String>,
}
#[derive(Clone, Default, Serialize)]
pub struct Saved {
    sources: Vec<SavedSource>,
    /// (evento, inicio) ya avisados.
    noticed: Vec<(u64, i64)>,
}
impl Saved {
    pub fn read(mut v: serde_json::Value, bad: &mut bool) -> Self {
        *bad |= !v.is_object() && !v.is_null();
        let mut part = |k: &str| v.get_mut(k).map(serde_json::Value::take).unwrap_or_default();
        Self { sources: disk::take_list(part("sources"), bad), noticed: disk::take_list(part("noticed"), bad) }
    }
}

struct Source {
    id: u64,
    place: Place,
    status: SourceStatus,
    name: String,
    updated: Option<i64>,
    warnings: Vec<Warning>,
    events: Vec<CalEvent>,
    parsed: Option<Arc<Calendar>>,
    due: Instant,
    failures: u32,
}
/// Lectura pendiente; se hace en otro hilo.
pub struct Job {
    id: u64,
    place: Place,
    parsed: Option<Arc<Calendar>>,
}
pub struct Done {
    id: u64,
    error: Option<CalendarError>,
    parsed: Option<Arc<Calendar>>,
    events: Vec<CalEvent>,
    warnings: Vec<Warning>,
}
impl Job {
    fn fetch(&self, net: &Net, cancelled: &dyn Fn() -> bool) -> Result<Option<Vec<u8>>, CalendarError> {
        match &self.place {
            Place::Link { secret, .. } => match net(secret.host(), secret.path(), cancelled) {
                Ok(b) => Ok(Some(b)),
                Err(Fail::Cancelled) => Ok(None),
                Err(Fail::Error(e)) => Err(e.into()),
            },
            Place::Locked { .. } => Err(CalendarError::Locked),
            Place::File(p) => {
                let mut b = Vec::new();
                // Uno más que el tope, para que el lector sepa que sobraba.
                let r = std::fs::File::open(p).and_then(|f| f.take(ics::MAX_BYTES as u64 + 1).read_to_end(&mut b));
                match r {
                    Ok(_) => Ok(Some(b)),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(CalendarError::FileMissing),
                    Err(_) => Err(CalendarError::FileUnreadable),
                }
            }
        }
    }
    /// `None`: se canceló.
    pub fn run(self, net: &Net, zone: &Zone, now: i64, cancelled: &dyn Fn() -> bool) -> Option<Done> {
        let (from, to) = (zone.to_utc(zone.day(now) * DAY), now + HORIZON);
        let (parsed, error) = match self.fetch(net, cancelled) {
            Ok(None) => return None,
            Ok(Some(b)) => match Calendar::parse(&b, from) {
                Some(c) => (Some(Arc::new(c)), None),
                None => (self.parsed, Some(CalendarError::NotCalendar)),
            },
            Err(e) => (self.parsed, Some(e)),
        };
        // También si falló: la ventana avanza y la zona pudo cambiar.
        let (events, warnings) = parsed.as_ref().map(|c| c.expand(self.id, zone, from, to)).unwrap_or_default();
        Some(Done { id: self.id, error, parsed, events, warnings })
    }
    /// Lo que se entrega si el lector tropezó con el archivo.
    pub fn broken(&self) -> Done {
        Done { id: self.id, error: Some(CalendarError::BadResponse), parsed: None, events: Vec::new(), warnings: Vec::new() }
    }
}

#[derive(Default)]
pub struct Calendars {
    sources: Vec<Source>,
    noticed: Vec<(u64, i64)>,
    events: Arc<Vec<CalEvent>>,
    busy: bool,
}
#[derive(Debug, PartialEq)]
pub enum Add {
    Done,
    Full,
    Repeated,
    NotSealed,
}
impl Calendars {
    pub fn merge(&mut self, saved: Saved, now: Now) {
        for s in saved.sources {
            let place = match (s.link, s.file) {
                (Some(sealed), _) => match disk::unprotect(&sealed).and_then(|l| Secret::parse(&l).ok()) {
                    Some(secret) => Place::Link { secret, sealed },
                    None => Place::Locked { sealed },
                },
                (_, Some(f)) => Place::File(f),
                _ => continue,
            };
            self.push(s.id, place, now);
        }
        self.noticed.extend(saved.noticed.into_iter().take(ics::MAX_EVENTS));
    }
    fn push(&mut self, id: u64, place: Place, now: Now) -> Add {
        let same = |s: &Source| {
            s.id == id
                || match (&s.place, &place) {
                    (Place::Link { secret: a, .. }, Place::Link { secret: b, .. }) => a == b,
                    (Place::File(a), Place::File(b)) => a == b,
                    _ => false,
                }
        };
        if self.sources.iter().any(same) {
            return Add::Repeated;
        }
        if self.sources.len() >= MAX_SOURCES {
            return Add::Full;
        }
        let name = match &place {
            Place::Link { secret, .. } => secret.provider().to_owned(),
            Place::Locked { .. } => "Calendario".to_owned(),
            Place::File(p) => Path::new(p).file_stem().map_or_else(|| "Calendario".into(), |s| s.to_string_lossy().into_owned()),
        };
        self.sources.push(Source { id, place, status: SourceStatus::Loading, name, updated: None, warnings: Vec::new(), events: Vec::new(), parsed: None, due: now.mono, failures: 0 });
        Add::Done
    }
    pub fn add_link(&mut self, id: u64, secret: Secret, now: Now) -> Add {
        // Nunca se guarda sin cifrar.
        match disk::protect(&secret.expose()) {
            Some(sealed) => self.push(id, Place::Link { secret, sealed }, now),
            None => Add::NotSealed,
        }
    }
    pub fn add_file(&mut self, id: u64, path: String, now: Now) -> Add {
        self.push(id, Place::File(path), now)
    }
    pub fn remove(&mut self, id: u64) -> bool {
        let n = self.sources.len();
        self.sources.retain(|s| s.id != id);
        self.join();
        n != self.sources.len()
    }
    /// Consultar ya, salvo a quien pidió esperar.
    pub fn refresh(&mut self, now: Now) {
        for s in &mut self.sources {
            if s.status != SourceStatus::Failed(CalendarError::RateLimited) {
                (s.due, s.failures) = (now.mono, 0);
            }
        }
    }
    pub fn resumed(&mut self, now: Now) {
        let soon = now.mono + AFTER_RESUME;
        self.sources.iter_mut().filter(|s| s.due < soon).for_each(|s| (s.due, s.failures) = (soon, 0));
    }
    pub fn due(&self) -> Option<Instant> {
        if self.busy {
            return None;
        }
        self.sources.iter().map(|s| s.due).min()
    }
    /// Lo que hay que leer ahora. Quien lo recibe debe llamar a `finished` al acabar.
    pub fn jobs(&mut self, now: Now) -> Vec<Job> {
        if self.busy {
            return Vec::new();
        }
        let jobs: Vec<Job> = self.sources.iter().filter(|s| s.due <= now.mono).map(|s| Job { id: s.id, place: s.place.clone(), parsed: s.parsed.clone() }).collect();
        self.busy = !jobs.is_empty();
        // Si se pide actualizar durante la lectura, `due` vuelve a ahora y se repite.
        self.sources.iter_mut().filter(|s| s.due <= now.mono).for_each(|s| s.due = now.mono + REFRESH);
        jobs
    }
    pub fn finished(&mut self) {
        self.busy = false;
    }
    pub fn done(&mut self, d: Done, now: Now) {
        let Some(s) = self.sources.iter_mut().find(|s| s.id == d.id) else { return };
        (s.parsed, s.events, s.warnings) = (d.parsed, d.events, d.warnings);
        if let Some(n) = s.parsed.as_ref().and_then(|p| p.name.as_ref()) {
            s.name = n.clone();
        }
        let wait = match d.error {
            None => {
                (s.failures, s.updated, s.status) = (0, Some(now.secs()), SourceStatus::Ready);
                REFRESH
            }
            Some(e) => {
                s.status = SourceStatus::Failed(e);
                s.failures = s.failures.saturating_add(1);
                use CalendarError::*;
                match e {
                    NoConnection | Timeout | Server(500..) => REFRESH.min(Duration::from_secs(60 << (s.failures - 1).min(4))),
                    RateLimited | NotFound | Denied | NotCalendar | Redirected | Locked => SLOW,
                    _ => REFRESH,
                }
            }
        };
        // Un `due` ya vencido es una petición del usuario hecha mientras se leía.
        if s.due > now.mono {
            s.due = now.mono + wait;
        }
        self.join();
    }
    fn join(&mut self) {
        let mut all: Vec<CalEvent> = self.sources.iter().flat_map(|s| s.events.iter().cloned()).collect();
        all.sort_by_key(|e| (e.start, !e.all_day, e.end));
        // La misma reunión en dos calendarios se muestra y se avisa una vez.
        let mut seen = HashSet::new();
        all.retain(|e| seen.insert(e.id));
        self.events = Arc::new(all);
    }
    pub fn view(&self) -> CalendarView {
        let source = |s: &Source| CalendarSource {
            id: s.id,
            name: s.name.clone(),
            is_file: matches!(s.place, Place::File(_)),
            status: s.status,
            updated: s.updated.map(|t| t.max(0) as u64),
            warnings: s.warnings.clone(),
        };
        CalendarView { sources: self.sources.iter().map(source).collect(), events: self.events.clone() }
    }
    pub fn save(&self) -> Saved {
        let source = |s: &Source| {
            let (link, file) = match &s.place {
                Place::Link { sealed, .. } | Place::Locked { sealed } => (Some(sealed.clone()), None),
                Place::File(p) => (None, Some(p.clone())),
            };
            SavedSource { id: s.id, link, file }
        };
        Saved { sources: self.sources.iter().map(source).collect(), noticed: self.noticed.clone() }
    }
    fn waiting(&self) -> impl Iterator<Item = &CalEvent> {
        let noticed: HashSet<u64> = self.noticed.iter().map(|n| n.0).collect();
        self.events.iter().filter(move |e| !e.all_day && !noticed.contains(&e.id))
    }
    /// Próximo aviso por dar.
    pub fn next_notice(&self, now: i64) -> Option<i64> {
        self.waiting().map(|e| e.start as i64 - NOTICE).find(|t| *t > now)
    }
    pub fn tick(&mut self, now: i64) -> Vec<CalEvent> {
        let ready: Vec<CalEvent> = self.waiting().filter(|e| (e.start as i64 - NOTICE..e.start as i64 + NOTICE_LATE).contains(&now)).cloned().collect();
        if !ready.is_empty() {
            self.noticed.retain(|n| n.1.saturating_add(NOTICE_LATE) > now);
            self.noticed.extend(ready.iter().map(|e| (e.id, e.start as i64)));
        }
        ready
    }
}
