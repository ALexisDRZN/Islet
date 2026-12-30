//! Lo que se sabe del equipo, de lo que pasa en él y de la agenda.
use crate::ui::{id, Cmd};
use islet_control::{Device, Program, QuietState, RadiosState, Screen, Vpn};
use islet_core::Pixels;
use islet_gfx::Icon;
use islet_plan::{Alarm, CalEvent, CalendarView, Note, Pomodoro, Stopwatch};
use islet_watch::{text::{count, Counts}, Download, InUse, Job, TextTool};
use std::{collections::{HashMap, HashSet}, path::PathBuf, sync::Arc, time::{Instant, SystemTime}};

/// Apartado de Tiempo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimeTab {
    #[default]
    Timers,
    Pomodoro,
    Stopwatch,
    Alarms,
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Switch {
    Wifi,
    Bluetooth,
    Airplane,
    Vpn(String),
    Clean,
}
/// De qué fue el último fallo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Area {
    Radios,
    Vpn,
    Screens,
    Quiet,
    Desktop,
    Power,
    Launcher,
    Calendar,
    Plan,
}

/// Texto del portapapeles pasado por una herramienta.
#[derive(Clone, Debug, PartialEq)]
pub struct Tools {
    pub clip: u64,
    pub text: Arc<str>,
    pub tool: Option<TextTool>,
    pub result: Result<String, String>,
    pub counts: Counts,
}
impl Tools {
    pub fn new(clip: u64, text: &str) -> Self {
        Self { clip, text: text.into(), tool: None, result: Ok(text.to_owned()), counts: count(text) }
    }
    pub fn apply(&mut self, t: TextTool) {
        // Otra vez la misma: vuelve al original.
        self.tool = (self.tool != Some(t)).then_some(t);
        self.result = self.tool.map_or_else(|| Ok(self.text.to_string()), |t| t.apply(&self.text));
        self.counts = self.result.as_ref().map(|r| count(r)).unwrap_or_default();
    }
}

/// Fila de la barra de comandos.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub icon: Icon,
    pub image: Option<Arc<Pixels>>,
    pub title: String,
    pub detail: String,
    pub cmd: Cmd,
    /// Orden de consola: se ve distinta y solo la lanza Intro.
    pub shell: bool,
}
#[derive(Clone, Debug, Default)]
pub struct Bar {
    pub rows: Vec<Row>,
    pub at: usize,
    /// Lo último que se buscó. None: hay que volver a buscar.
    pub asked: Option<String>,
    /// De qué texto son las filas que se ven.
    pub of: Option<String>,
    /// Intro pulsado antes de tener las de este texto: se cumple cuando lleguen.
    pub enter: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Hub {
    pub programs: Vec<Program>,
    pub peaks: HashMap<String, f32>,
    /// None: todavía no se sabe.
    pub screens: Option<Vec<Screen>>,
    /// Ya se preguntó a los monitores externos.
    pub scanned: bool,
    pub radios: Option<RadiosState>,
    pub vpns: Option<Vec<Vpn>>,
    pub quiet: Option<QuietState>,
    pub clean: Option<bool>,
    /// Ya están ocultos con el ajuste de Windows: no hay nada que limpiar.
    pub icons_off: bool,
    pub devices: Vec<Device>,
    /// A qué se mandó cada interruptor y cuándo.
    pub pending: HashMap<Switch, (bool, f64)>,
    pub trouble: HashMap<Area, String>,

    pub downloads: Vec<Download>,
    pub jobs: Vec<Job>,
    pub using: InUse,
    pub call: Option<SystemTime>,

    pub notes: Arc<Vec<Note>>,
    pub pomodoro: Option<Pomodoro>,
    pub stopwatch: Stopwatch,
    pub alarms: Vec<Alarm>,
    /// Las que suenan ahora.
    pub ringing: Vec<Alarm>,
    pub calendar: CalendarView,
    /// Empieza en diez minutos o menos.
    pub soon: Option<CalEvent>,
    /// No molestar lo encendió el Pomodoro.
    pub focus_quiet: bool,
    /// Hasta cuándo lo pide, mientras no se sabe cómo está.
    pub focus_end: Option<Instant>,

    pub time: TimeTab,
    /// Se está escribiendo una nota.
    pub writing: bool,
    pub adding: bool,
    pub tools: Option<Tools>,
    pub bar: Bar,
    /// Favoritos abiertos ahora.
    pub open: HashSet<PathBuf>,
}

pub fn key(s: &str) -> u64 {
    id(s, 0x68)
}
impl Hub {
    pub fn program(&self, k: u64) -> Option<&Program> {
        self.programs.iter().find(|p| key(&p.id) == k)
    }
    pub fn screen(&self, k: u64) -> Option<&Screen> {
        self.screens.iter().flatten().find(|p| key(&p.id) == k)
    }
    /// Cómo quedó un interruptor. None: no existe o no se sabe.
    pub fn is_on(&self, s: &Switch) -> Option<bool> {
        let r = self.radios.as_ref();
        match s {
            Switch::Wifi => r?.wifi,
            Switch::Bluetooth => r?.bluetooth,
            Switch::Airplane => r.map(|r| r.airplane),
            Switch::Vpn(id) => self.vpns.iter().flatten().find(|v| v.id == *id).map(|v| v.state != islet_control::VpnState::Off),
            Switch::Clean => self.clean,
        }
    }
    /// Lo que ya se cumplió deja de estar pendiente.
    pub fn settle(&mut self) {
        let done: Vec<Switch> = self.pending.iter().filter(|(s, p)| self.is_on(s) == Some(p.0)).map(|p| p.0.clone()).collect();
        for s in done {
            self.pending.remove(&s);
        }
    }
    /// No molestar puesto desde aquí.
    pub fn our_quiet(&self) -> Option<&QuietState> {
        self.quiet.as_ref().filter(|q| q.active && q.ours)
    }
    /// Programa que usa el micrófono, si solo hay uno con nombre.
    pub fn listener(&self) -> Option<&str> {
        self.using.microphone.first().map(|a| a.program.name.as_str()).filter(|n| !n.is_empty())
    }
}
