//! Órdenes de voz dentro de la PC: se graba solo mientras se mantiene pulsado, en memoria, y el reconocedor de Windows
//! busca una frase de una lista cerrada. No hay dictado ni nube.
//!
//! ```no_run
//! use islet_online::voice::{self, Voice};
//! let mut commands = voice::suggestions();
//! commands.push(voice::open_program("abrir:calculadora", "Calculadora"));
//! let v = Voice::start(commands, std::sync::Arc::new(|e| { let _ = e; }))?;
//! v.press();   // al pulsar
//! v.release(); // al soltar: llega Heard { id, number, .. } o NotUnderstood
//! # Ok::<(), std::io::Error>(())
//! ```
mod engine;
mod microphone;
mod phrases;

pub use engine::{installed, Recognizer};
pub use phrases::{open_program, suggestions, Command, MAX_NUMBER};
use crate::problem::guarded;
use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
    time::Duration,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

pub const PRIVACY: &str = "Mientras mantienes pulsado, Islet escucha el micrófono y reconoce la orden dentro de esta PC. Nada de lo que dices sale a internet ni se guarda en el disco; al soltar, el micrófono se apaga y el audio se borra.";

/// Más que esto no es una orden: se deja de grabar aunque siga pulsado.
const MAX_SPEECH: Duration = Duration::from_secs(8);
/// Un toque sin querer.
const MIN_SPEECH: usize = engine::RATE as usize / 4;
/// En las pruebas lo acertado da 0.67 o más (los nombres en inglés, lo más bajo) y lo ajeno, 0.39 o menos.
const SURE: f32 = 0.55;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceError {
    /// Falta el paquete de voz de Windows en español (o inglés).
    NoRecognizer,
    NoMicrophone,
    /// El usuario no deja usar el micrófono a las aplicaciones de escritorio.
    Denied,
    /// Llegó silencio total: está silenciado.
    Muted,
    Recognizer,
}
impl VoiceError {
    pub fn message(self) -> &'static str {
        match self {
            VoiceError::NoRecognizer => "Falta la voz de Windows: Configuración > Hora e idioma > Voz",
            VoiceError::NoMicrophone => "No se encontró un micrófono",
            VoiceError::Denied => "Windows no permite el micrófono: Configuración > Privacidad > Micrófono",
            VoiceError::Muted => "El micrófono está silenciado",
            VoiceError::Recognizer => "El reconocedor de voz de Windows no respondió",
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum VoiceEvent {
    /// El micrófono ya está abierto: enseñar que se escucha.
    Listening,
    /// Se cerró el micrófono y se busca la orden.
    Thinking,
    Heard { id: String, number: Option<u32>, confidence: f32 },
    NotUnderstood,
    Failed(VoiceError),
}
type Callback = Arc<dyn Fn(VoiceEvent) + Send + Sync>;
/// Graba mientras la función diga que sí; avisa cuando ya escucha. Se sustituye en las pruebas.
type Ears = Arc<dyn Fn(&dyn Fn() -> bool, &dyn Fn()) -> Result<Vec<i16>, VoiceError> + Send + Sync>;

#[derive(Default)]
struct State {
    stop: bool,
    pressed: bool,
    /// Cambia con cada pulsación: dos toques seguidos no se confunden con uno largo.
    press: u64,
    commands: Arc<Vec<Command>>,
}
#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}
impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Dormido hasta que se pulsa. Los métodos no esperan.
pub struct Voice {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}
impl Voice {
    /// No abre el micrófono ni carga el reconocedor hasta la primera pulsación.
    pub fn start(commands: Vec<Command>, callback: Arc<dyn Fn(VoiceEvent) + Send + Sync>) -> std::io::Result<Self> {
        Self::start_with(commands, callback, Arc::new(|on, ready| microphone::record(on, ready, MAX_SPEECH)))
    }
    fn start_with(commands: Vec<Command>, callback: Callback, ears: Ears) -> std::io::Result<Self> {
        let shared = Arc::new(Shared::default());
        shared.lock().commands = Arc::new(commands);
        let s = shared.clone();
        let thread = std::thread::Builder::new().name("islet-voz".into()).spawn(move || {
            let _com = Com::enter();
            let mut done = 0;
            loop {
                let (press, commands) = {
                    let mut g = s.lock();
                    while !g.stop && g.press == done {
                        g = s.wake.wait(g).unwrap_or_else(PoisonError::into_inner);
                    }
                    if g.stop {
                        break;
                    }
                    (g.press, g.commands.clone())
                };
                done = press;
                let on = || { let g = s.lock(); g.pressed && g.press == press && !g.stop };
                let event = guarded(|| listen(&commands, &on, &callback, &ears)).unwrap_or(VoiceEvent::Failed(VoiceError::Recognizer));
                if !s.lock().stop {
                    callback(event);
                }
            }
        })?;
        Ok(Self { shared, thread: Some(thread) })
    }
    fn change(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.shared.lock());
        self.shared.wake.notify_all();
    }
    pub fn press(&self) {
        self.change(|s| {
            if !s.pressed {
                s.pressed = true;
                s.press += 1;
            }
        });
    }
    pub fn release(&self) {
        self.change(|s| s.pressed = false);
    }
    /// Vale desde la siguiente pulsación.
    pub fn set_commands(&self, commands: Vec<Command>) {
        self.change(|s| s.commands = Arc::new(commands));
    }
}
impl Drop for Voice {
    fn drop(&mut self) {
        self.change(|s| s.stop = true);
        if let Some(t) = self.thread.take() {
            if t.thread().id() != std::thread::current().id() {
                let _ = t.join();
            }
        }
    }
}

fn listen(commands: &[Command], on: &dyn Fn() -> bool, callback: &Callback, ears: &Ears) -> VoiceEvent {
    let Some(recognizer) = installed().into_iter().find(|r| r.language == "es") else { return VoiceEvent::Failed(VoiceError::NoRecognizer) };
    let phrases = phrases::expand(commands);
    let texts: Vec<String> = phrases.iter().map(|p| p.text.clone()).collect();
    let (give, take) = std::sync::mpsc::channel::<Vec<i16>>();
    std::thread::scope(|scope| {
        // El motor tarda en cargar: se prepara mientras el usuario habla y se suelta al terminar.
        let (recognizer, texts) = (&recognizer, &texts);
        let work = scope.spawn(move || {
            let _com = Com::enter();
            let engine = engine::Engine::load(recognizer, texts)?;
            take.recv().map_or(Ok(None), |audio| engine.recognize(&audio))
        });
        let audio = ears(on, &|| callback(VoiceEvent::Listening));
        let problem = match audio {
            Ok(a) if a.len() < MIN_SPEECH => Some(VoiceEvent::NotUnderstood),
            Ok(a) if a.iter().all(|s| *s == 0) => Some(VoiceEvent::Failed(VoiceError::Muted)),
            Ok(a) => {
                callback(VoiceEvent::Thinking);
                let _ = give.send(a);
                None
            }
            Err(e) => Some(VoiceEvent::Failed(e)),
        };
        drop(give);
        let found = work.join();
        if let Some(p) = problem {
            return p;
        }
        match found {
            Ok(Ok(Some(m))) if m.confidence >= SURE => phrases.get(m.index).map_or(VoiceEvent::NotUnderstood, |p| VoiceEvent::Heard { id: p.id.clone(), number: p.number, confidence: m.confidence }),
            Ok(Ok(_)) => VoiceEvent::NotUnderstood,
            _ => VoiceEvent::Failed(VoiceError::Recognizer),
        }
    })
}
struct Com(bool);
impl Com {
    fn enter() -> Self {
        // SAFETY: se cierra en Drop, en el mismo hilo.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

#[cfg(test)]
mod tests;
