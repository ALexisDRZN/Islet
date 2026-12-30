//! Control del equipo, vigilancia, agenda y barra de comandos: lo que saben, lo que piden y cómo se ve en la isla.
//! `App` lo mueve desde `hub/logic.rs` y `Main` desde `hub/main.rs`.
pub mod activity;
pub mod commands;
pub mod demo;
pub mod editor;
pub mod probe;
pub mod review;
pub mod scenes;
pub mod services;
pub mod state;
pub mod view;

use crate::{activity::Notice, ui::Cmd};
use activity::HubNotice;
use editor::Editor;
use islet_control::{BatteryEvent, BrightnessEvent, DesktopEvent, MixerEvent, PowerOrder, QuietEvent, RadiosEvent, VpnEvent};
use islet_core::{Action, Pixels, Theme, Wear};
use islet_plan::{AlarmSpec, PlanEvent, PomodoroSettings};
use islet_watch::{query::ShellCommand, Answer, LauncherEvent, TextTool, WatchEvent};
use state::{Switch, TimeTab};
use std::{collections::HashSet, path::PathBuf, sync::Arc, time::Duration};

/// Lo que llega de los servicios.
#[derive(Clone, Debug)]
pub enum HubNews {
    Mixer(MixerEvent),
    Screens(BrightnessEvent),
    Radios(RadiosEvent),
    Vpn(VpnEvent),
    Quiet(QuietEvent),
    Desktop(DesktopEvent),
    /// El usuario ya oculta los iconos con el ajuste de Windows.
    IconsOff(bool),
    Devices(BatteryEvent),
    Watch(WatchEvent),
    Plan(PlanEvent),
    Launcher(LauncherEvent),
    /// Favoritos que están abiertos.
    Running(HashSet<PathBuf>),
    /// Bloquear, suspender, reiniciar o apagar no se pudo.
    Power(String),
}

/// Lo que se pide a los servicios o a la ventana.
#[derive(Clone, Debug, PartialEq)]
pub enum HubOut {
    ProgramVolume(String, f32),
    ProgramMute(String, bool),
    Level(String, u8),
    /// Preguntar a los monitores externos si dejan cambiar su brillo.
    ScanScreens,
    Wifi(bool),
    Bluetooth(bool),
    Airplane(bool),
    Vpn(String, bool),
    RadioSettings,
    VpnSettings,
    Power(PowerOrder),
    Quiet(Option<Duration>),
    QuietOff,
    Clean(bool),

    NewNote(String),
    /// La escribió un widget: no es la que esté abierta en la isla.
    WidgetNote { draft: u64, text: String },
    EditNote(u64, String),
    PinNote(u64, bool),
    DeleteNote(u64),
    UndoNote(u64),
    Pomodoro(Press),
    PomodoroSettings(PomodoroSettings),
    Stopwatch(Press),
    AddAlarm(AlarmSpec),
    ChangeAlarm(u64, AlarmSpec),
    EnableAlarm(u64, bool),
    DeleteAlarm(u64),
    SnoozeAlarm(u64),
    DismissAlarm(u64),
    /// Enciende o apaga el sonido de la alarma.
    Ring(bool),
    /// El enlace secreto se toma del portapapeles y va directo al servicio: nunca pasa por aquí ni se dibuja.
    PasteLink,
    AddCalendar(PathBuf),
    RemoveCalendar(u64),
    RefreshCalendar,

    /// Buscar respuestas para lo escrito en la barra de comandos.
    Ask(String),
    OpenApp(String),
    Shell(ShellCommand),
    ForgetUsage,
    /// Abrir un enlace de reunión en el navegador del usuario.
    Join(String),
    /// Traer al frente la ventana de un trabajo.
    Bring(isize),
    Discord,
}
impl HubOut {
    pub fn writes_note(&self) -> bool {
        matches!(self, HubOut::NewNote(_) | HubOut::WidgetNote { .. } | HubOut::EditNote(..) | HubOut::DeleteNote(_))
    }
}
/// Botones de un reloj.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Start,
    Pause,
    /// Siguiente fase, o una vuelta.
    Next,
    Reset,
}

#[derive(Clone, Debug, PartialEq)]
pub enum HubCmd {
    Do(HubOut),
    /// Un interruptor que tarda: se marca como pendiente hasta que Windows responde.
    Switch(Switch, bool),
    /// None: sin plazo.
    Quiet(Option<Duration>),
    QuietOff,
    Time(TimeTab),
    /// Suena el lunes (0) … domingo (6).
    AlarmDay(u64, u8),
    AlarmDone(u64),
    AlarmLater(u64),
    /// Abrir una nota; None, una nueva.
    Write(Option<u64>),
    CloseNote,
    PinNote,
    DeleteNote(u64),
    DeleteAlarm(u64),
    /// Devolver lo último que se quitó.
    Undo,
    /// Mostrar u ocultar cómo añadir un calendario.
    AddCalendar(bool),
    /// Herramientas de texto sobre un elemento del portapapeles.
    Tools(Option<u64>),
    Tool(TextTool),
    CopyResult,
    /// Hacer lo de una fila de la barra de comandos.
    Pick(usize),
    Copy(String),
    Browse(String),
    /// Poner un temporizador o recordatorio, y decir para cuándo quedó.
    Remind(Action, String),
    /// Quitar el aviso que flota sobre la isla abierta.
    Hush,
    /// Ponerse un tema, desde la barra de comandos.
    Wear(Theme, Wear),
    Buddy(bool),
    /// Widgets a la vista, o en pausa.
    Widgets(bool),
}
impl From<HubOut> for Cmd {
    fn from(o: HubOut) -> Self {
        Cmd::Hub(HubCmd::Do(o))
    }
}
impl From<HubCmd> for Cmd {
    fn from(c: HubCmd) -> Self {
        Cmd::Hub(c)
    }
}

/// Deslizadores: el programa o la pantalla se identifican por el resumen de su id.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HubSlide {
    Program(u64),
    Screen(u64),
}

/// Lo que dura entre cuadros y no es estado de nadie más.
#[derive(Default)]
pub struct HubUi {
    /// Aviso sobre la isla abierta, y hasta cuándo.
    pub toast: Option<(Notice, f64)>,
    pub editor: Editor,
    /// Lo que todavía se puede recuperar, en el orden en que se quitó, y hasta cuándo.
    pub gone: (Vec<HubNotice>, f64),
    /// Hasta cuándo suena la alarma.
    pub ring_until: Option<f64>,
    /// Cuándo se movió un brillo desde aquí: el cambio que confirma Windows no es noticia.
    pub level_at: f64,
    /// Ya se sabía quién usaba la cámara y el micrófono: lo siguiente sí es noticia.
    pub used_before: bool,
}

/// Respuesta del buscador con su icono, si ya se tiene.
pub type Found = (Answer, Option<Arc<Pixels>>);
