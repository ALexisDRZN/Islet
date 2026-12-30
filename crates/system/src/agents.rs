//! Avisos de agentes: un archivo `<id>.json` por agente en la carpeta `agents`.
use crate::util::{clean, lock, now_secs, wide, write_atomic, Signal, Worker};
use islet_core::{Agent, AgentStatus, Event, Sink};
use std::{
    collections::HashMap,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, UNIX_EPOCH},
};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{HANDLE, WAIT_FAILED, WAIT_OBJECT_0},
        Storage::FileSystem::{
            FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
        },
        System::Threading::{WaitForMultipleObjects, INFINITE},
    },
};

const MAX_FILE: u64 = 64 << 10;
const MAX_AGENTS: usize = 50;
const DONE_SECS: u64 = 10 * 60;
const STALE_SECS: u64 = 24 * 3600;
/// Un aviso caducado se borra del disco al día siguiente.
const FORGET_SECS: u64 = 24 * 3600;

pub fn valid_agent_id(id: &str) -> bool {
    let ok = (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    // Nombres de dispositivo: "nul.json" no sería un archivo.
    let up = id.to_ascii_uppercase();
    let device = matches!(up.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (up.len() == 4 && (up.starts_with("COM") || up.starts_with("LPT")) && up.as_bytes()[3].is_ascii_digit());
    ok && !device
}

fn tidy(mut a: Agent) -> Agent {
    a.title = clean(&a.title, 120);
    a.detail = clean(&a.detail, 400);
    a.project = clean(&a.project, 80);
    a
}

/// Para `islet agent ...`. `updated` en 0 significa ahora.
pub fn write_agent(agent: &Agent) -> io::Result<()> {
    write_in(&folder(), agent)
}
/// Lo último que avisó ese agente, leído igual que lo hace el servicio.
pub fn read_agent(id: &str) -> Option<Agent> {
    // El id viene de fuera: con un separador se leería otra carpeta.
    if !valid_agent_id(id) {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(folder().join(format!("{id}.json"))).ok()?.take(MAX_FILE).read_to_end(&mut bytes).ok()?;
    let now = now_secs();
    parse(&bytes, id, now, now)
}
pub fn folder() -> PathBuf {
    islet_core::config::data_dir().join("agents")
}
fn write_in(dir: &Path, agent: &Agent) -> io::Result<()> {
    if !valid_agent_id(&agent.id) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "id no válido: usa letras, números, - o _ (máx. 64)"));
    }
    let mut a = tidy(agent.clone());
    if a.updated == 0 {
        a.updated = now_secs();
    }
    write_atomic(&dir.join(format!("{}.json", a.id)), &serde_json::to_vec_pretty(&a)?)
}

/// El nombre del archivo manda sobre el `id` de adentro. `mtime` suple una fecha ausente o futura.
fn parse(bytes: &[u8], id: &str, mtime: u64, now: u64) -> Option<Agent> {
    // PowerShell suele anteponer la marca BOM.
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let mut v: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    v.as_object_mut()?.insert("id".into(), id.into());
    let mut a: Agent = serde_json::from_value(v).ok()?;
    if a.updated == 0 || a.updated > now + 60 {
        a.updated = mtime.min(now);
    }
    Some(tidy(a))
}

fn expires(a: &Agent) -> u64 {
    a.updated + if a.status == AgentStatus::Done { DONE_SECS } else { STALE_SECS }
}

/// Primero quien te necesita, luego quien trabaja y al final los terminados.
fn arrange(mut v: Vec<Agent>, now: u64) -> Vec<Agent> {
    v.retain(|a| expires(a) > now);
    let rank = |s| match s {
        AgentStatus::Needs => 0,
        AgentStatus::Working => 1,
        AgentStatus::Done => 2,
    };
    v.sort_by(|a, b| rank(a.status).cmp(&rank(b.status)).then(b.updated.cmp(&a.updated)).then(a.id.cmp(&b.id)));
    v.truncate(MAX_AGENTS);
    v
}

struct Scanner {
    dir: PathBuf,
    /// Última versión legible de cada uno: un archivo a medio escribir no lo hace parpadear.
    known: HashMap<String, Agent>,
    /// Descartados cuyo archivo no se pudo borrar.
    hidden: HashMap<String, u64>,
}
impl Scanner {
    /// (visibles, hubo archivos ilegibles)
    fn scan(&mut self, now: u64) -> (Vec<Agent>, bool) {
        let mut next = HashMap::new();
        let mut broken = false;
        for e in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let path = e.path();
            let Some(id) = path.file_stem().and_then(|s| s.to_str()).filter(|id| valid_agent_id(id)) else { continue };
            if !path.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")) {
                continue;
            }
            let Ok(meta) = e.metadata() else { continue };
            if !meta.is_file() || meta.len() > MAX_FILE {
                continue;
            }
            let mtime = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
            let mut bytes = Vec::new();
            // Se limita también al leer: el archivo puede crecer mientras tanto.
            let read = std::fs::File::open(&path).and_then(|f| f.take(MAX_FILE + 1).read_to_end(&mut bytes));
            let agent = read.ok().filter(|n| *n as u64 <= MAX_FILE).and_then(|_| parse(&bytes, id, mtime, now));
            broken |= agent.is_none();
            if let Some(a) = &agent {
                // También por la fecha del archivo: uno recién escrito con una hora absurda no se toca.
                if expires(a).max(mtime) + FORGET_SECS < now && std::fs::remove_file(&path).is_ok() {
                    continue;
                }
            }
            if let Some(a) = agent.or_else(|| self.known.get(id).cloned()) {
                next.insert(id.to_owned(), a);
            }
        }
        self.known = next;
        self.hidden.retain(|id, _| self.known.contains_key(id));
        let list = self.known.values().filter(|a| self.hidden.get(&a.id).is_none_or(|at| a.updated > *at)).cloned().collect();
        (arrange(list, now), broken)
    }
    /// Todos los reconocidos, también los caducados que ya no se ven.
    fn clear(&mut self) {
        let ids: Vec<String> = self.known.keys().cloned().collect();
        ids.iter().for_each(|id| self.dismiss(id));
    }
    fn dismiss(&mut self, id: &str) {
        // Solo se borran archivos que ya se reconocieron como avisos.
        let Some(a) = self.known.get(id) else { return };
        if std::fs::remove_file(self.dir.join(format!("{id}.json"))).is_err() {
            self.hidden.insert(id.to_owned(), a.updated);
        }
    }
}

/// Aviso de Windows cuando cambia la carpeta.
struct FolderWatch(HANDLE);
impl FolderWatch {
    fn new(dir: &Path) -> Option<Self> {
        std::fs::create_dir_all(dir).ok()?;
        let path = wide(dir);
        let h = unsafe { FindFirstChangeNotificationW(PCWSTR(path.as_ptr()), false, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE) };
        h.ok().filter(|h| !h.is_invalid()).map(Self)
    }
    fn next(&self) -> bool {
        unsafe { FindNextChangeNotification(self.0) }.is_ok()
    }
}
impl Drop for FolderWatch {
    fn drop(&mut self) {
        let _ = unsafe { FindCloseChangeNotification(self.0) };
    }
}

pub enum Cmd {
    Dismiss(String),
    Clear,
    Stop,
}
pub struct Agents {
    shared: Option<Arc<(Mutex<Vec<Cmd>>, Signal)>>,
    worker: Worker,
}
impl Agents {
    pub fn start(sink: Sink, dir: PathBuf) -> Self {
        let shared = Signal::new().ok().map(|s| Arc::new((Mutex::new(Vec::new()), s)));
        let worker = match shared.clone() {
            Some(s) => Worker::spawn("agents", move || run(sink, dir, &s.0, &s.1)),
            None => Worker::spawn("agents", || {}),
        };
        Self { shared, worker }
    }
    pub fn send(&self, c: Cmd) {
        if let Some(s) = &self.shared {
            lock(&s.0).push(c);
            s.1.set();
        }
    }
    pub fn stop(&self) {
        self.send(Cmd::Stop);
    }
    pub fn finish(&mut self, deadline: Instant) {
        self.worker.finish(deadline);
    }
}

fn run(sink: Sink, dir: PathBuf, commands: &Mutex<Vec<Cmd>>, signal: &Signal) {
    // El aviso se arma antes de leer, para no perder cambios entre medio.
    let mut watch = FolderWatch::new(&dir);
    let mut scanner = Scanner { dir, known: HashMap::new(), hidden: HashMap::new() };
    let mut shown: Option<Vec<Agent>> = None;
    let mut retries = 0u32;
    loop {
        for c in std::mem::take(&mut *lock(commands)) {
            match c {
                Cmd::Dismiss(id) => scanner.dismiss(&id),
                Cmd::Clear => scanner.clear(),
                Cmd::Stop => return,
            }
        }
        let (list, broken) = scanner.scan(now_secs());
        retries = if broken { retries + 1 } else { 0 };
        let next = list.iter().map(expires).min();
        if shown.as_ref() != Some(&list) {
            sink(Event::Agents(list.clone()));
            shown = Some(list);
        }

        let mut timeout = next.map_or(INFINITE, |t| (t.saturating_sub(now_secs()).min(3600) as u32 + 1) * 1000);
        if broken && retries <= 5 {
            timeout = timeout.min(300);
        }
        if watch.is_none() {
            timeout = timeout.min(5000);
        }
        let handles: Vec<HANDLE> = [Some(signal.handle()), watch.as_ref().map(|w| w.0)].into_iter().flatten().collect();
        let r = unsafe { WaitForMultipleObjects(&handles, false, timeout) };
        if r.0 == WAIT_OBJECT_0.0 + 1 {
            retries = 0;
            // Agrupa las ráfagas de escritura.
            std::thread::sleep(Duration::from_millis(40));
            if !watch.as_ref().is_some_and(FolderWatch::next) {
                watch = None;
            }
        } else if r == WAIT_FAILED {
            watch = None;
            std::thread::sleep(Duration::from_millis(500));
        }
        // Si borraron la carpeta, el aviso queda muerto: se vuelve a crear.
        if watch.is_none() || !scanner.dir.is_dir() {
            watch = FolderWatch::new(&scanner.dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::tests::Temp;

    fn agent(id: &str, status: AgentStatus, updated: u64) -> Agent {
        Agent { id: id.into(), title: "T".into(), detail: String::new(), project: String::new(), status, updated }
    }
    #[test]
    fn ids() {
        for ok in ["a", "claude-1", "A_b", "com", "com10", &"x".repeat(64)] {
            assert!(valid_agent_id(ok), "{ok}");
        }
        for bad in ["", "..", "a/b", "a\\b", "a.b", "a b", "ñ", "C:", "nul", "Com1", "LPT9", &"x".repeat(65)] {
            assert!(!valid_agent_id(bad), "{bad}");
        }
        let t = Temp::new("ids");
        assert_eq!(write_in(&t.0, &agent("../x", AgentStatus::Done, 0)).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert_eq!(std::fs::read_dir(&t.0).unwrap().count(), 0);
    }
    #[test]
    fn interpreta_con_tolerancia() {
        let a = parse(b"\xEF\xBB\xBF{\"title\":\"  Hola\",\"status\":\"needs\",\"extra\":1}", "x", 90, 100).unwrap();
        assert_eq!((a.id.as_str(), a.title.as_str(), a.status, a.updated), ("x", "Hola", AgentStatus::Needs, 90));
        assert_eq!(parse(br#"{"id":"otro","title":"a","status":"done","updated":50}"#, "x", 90, 100).unwrap().id, "x");
        assert_eq!(parse(br#"{"title":"a","status":"done","updated":99999}"#, "x", 90, 100).unwrap().updated, 90);
        for bad in ["", "{\"title\":", "[]", "null", "{\"title\":\"a\",\"status\":\"otro\"}", "{\"status\":\"done\"}"] {
            assert!(parse(bad.as_bytes(), "x", 90, 100).is_none(), "{bad}");
        }
        let long = format!("{{\"title\":\"{}\",\"status\":\"done\"}}", "ñ".repeat(1000));
        assert_eq!(parse(long.as_bytes(), "x", 1, 2).unwrap().title.chars().count(), 120);
    }
    #[test]
    fn caducan_y_se_ordenan() {
        use AgentStatus::*;
        let now = 1_000_000;
        let v = vec![
            agent("viejo", Needs, now - STALE_SECS),
            agent("hecho", Done, now - DONE_SECS + 1),
            agent("hecho-viejo", Done, now - DONE_SECS),
            agent("trabaja", Working, now - 5000),
            agent("trabaja2", Working, now - 10),
            agent("pide", Needs, now - 9000),
        ];
        let ids: Vec<_> = arrange(v, now).into_iter().map(|a| a.id).collect();
        assert_eq!(ids, ["pide", "trabaja2", "trabaja", "hecho"]);
    }
    #[test]
    fn lo_caducado_se_borra() {
        let t = Temp::new("caducado");
        let mut s = Scanner { dir: t.0.clone(), known: HashMap::new(), hidden: HashMap::new() };
        let now = now_secs();
        for (id, age) in [("viejo", 3 * 86_400), ("caducado", 3600), ("vivo", 5)] {
            write_in(&t.0, &agent(id, AgentStatus::Done, now - age)).unwrap();
        }
        std::fs::write(t.0.join("ajeno.json"), "{}").unwrap();
        let old = |id: &str| std::fs::File::options().write(true).open(t.0.join(format!("{id}.json"))).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(3 * 86_400)).unwrap();
        old("ajeno");
        // La hora de adentro es vieja, pero el archivo es de ahora: se queda.
        s.scan(now);
        assert!(t.0.join("viejo.json").exists());
        old("viejo");
        assert_eq!(s.scan(now).0.len(), 1);
        assert!(!t.0.join("viejo.json").exists() && t.0.join("caducado.json").exists());
        s.clear();
        s.scan(now);
        let left: Vec<_> = std::fs::read_dir(&t.0).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, ["ajeno.json"], "solo se borra lo que es un aviso");
    }
    #[test]
    fn escaneo() {
        let t = Temp::new("escaneo");
        let mut s = Scanner { dir: t.0.clone(), known: HashMap::new(), hidden: HashMap::new() };
        let now = now_secs();
        write_in(&t.0, &agent("uno", AgentStatus::Working, 0)).unwrap();
        std::fs::write(t.0.join("grande.json"), vec![b' '; MAX_FILE as usize + 1]).unwrap();
        std::fs::write(t.0.join("notas.txt"), "x").unwrap();
        std::fs::write(t.0.join("con espacio.json"), "{}").unwrap();
        let (v, broken) = s.scan(now);
        assert_eq!((v.len(), broken), (1, false));
        std::fs::write(t.0.join("uno.json"), "{\"tit").unwrap();
        let (v, broken) = s.scan(now);
        assert_eq!((v.len(), broken), (1, true), "a medio escribir conserva lo anterior");
        s.dismiss("uno");
        s.dismiss("grande");
        assert!(s.scan(now).0.is_empty());
        assert!(!t.0.join("uno.json").exists() && t.0.join("grande.json").exists());
    }
}
