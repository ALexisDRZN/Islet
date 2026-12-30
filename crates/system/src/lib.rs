//! Servicios del sistema de Islet: estadísticas, batería, portapapeles, estante, recordatorios y agentes.
//! Cada uno corre en su hilo y publica por el `Sink`; `handle` solo encola, nunca bloquea.
mod agents;
mod battery;
mod clipboard;
mod formats;
mod history;
mod monitor;
mod reminders;
mod shelf;
mod stats;
mod util;

pub use agents::{read_agent, valid_agent_id, write_agent};
pub use monitor::set_stats_active;
pub use shelf::{open_file, reveal_file, shell_icon};

use islet_core::{config::data_dir, Action, Config, Sink};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

/// Al soltarlo se detienen todos los hilos (como mucho ~2 s si Windows retiene alguno).
pub struct System {
    stop: Arc<AtomicBool>,
    monitor: util::Worker,
    clipboard: clipboard::Clipboard,
    shelf: shelf::Shelf,
    reminders: reminders::Reminders,
    agents: agents::Agents,
}

impl System {
    pub fn start(sink: Sink, config: &Config) -> Self {
        let dir = data_dir();
        let stop = Arc::new(AtomicBool::new(false));
        let (s, k) = (sink.clone(), stop.clone());
        Self {
            stop,
            monitor: util::Worker::spawn("monitor", move || monitor::run(s, &k)),
            clipboard: clipboard::Clipboard::start(sink.clone(), config.clipboard_history),
            shelf: shelf::Shelf::start(sink.clone(), dir.join("shelf.json")),
            reminders: reminders::Reminders::start(sink.clone(), dir.join("reminders.json")),
            agents: agents::Agents::start(sink, agents::folder()),
        }
    }

    /// true si la acción era de este crate.
    pub fn handle(&self, action: &Action) -> bool {
        match action {
            Action::CopyClip(id) => self.clipboard.send(clipboard::Cmd::Copy(*id)),
            Action::PinClip(id) => self.clipboard.send(clipboard::Cmd::Pin(*id)),
            Action::RemoveClip(id) => self.clipboard.send(clipboard::Cmd::Remove(*id)),
            Action::ClearClips => self.clipboard.send(clipboard::Cmd::Clear),
            Action::SetClipboardHistory(on) => self.clipboard.send(clipboard::Cmd::Enable(*on)),
            Action::AddFiles(paths) => self.shelf.send(shelf::Cmd::Add(paths.clone())),
            Action::OpenShelf(id) => self.shelf.send(shelf::Cmd::Open(*id)),
            Action::RevealShelf(id) => self.shelf.send(shelf::Cmd::Reveal(*id)),
            Action::RemoveShelf(id) => self.shelf.send(shelf::Cmd::Remove(*id)),
            Action::ClearShelf => self.shelf.send(shelf::Cmd::Clear),
            Action::AddTimer { secs, text } => self.reminders.send(reminders::Cmd::Timer { secs: *secs, text: text.clone() }),
            Action::AddReminder { due, text } => self.reminders.send(reminders::Cmd::Reminder { due: *due, text: text.clone() }),
            Action::Snooze { id, secs } => self.reminders.send(reminders::Cmd::Snooze { id: *id, secs: *secs }),
            Action::RemoveReminder(id) => self.reminders.send(reminders::Cmd::Remove(*id)),
            Action::DismissAgent(id) => self.agents.send(agents::Cmd::Dismiss(id.clone())),
            Action::ClearAgents => self.agents.send(agents::Cmd::Clear),
            _ => return false,
        }
        true
    }
}

impl Drop for System {
    fn drop(&mut self) {
        // Primero se avisa a todos y luego se espera, así los cierres corren a la vez.
        self.stop.store(true, Ordering::SeqCst);
        monitor::wake();
        self.clipboard.stop();
        self.shelf.stop();
        self.reminders.stop();
        self.agents.stop();
        let deadline = Instant::now() + Duration::from_secs(2);
        self.monitor.finish(deadline);
        self.clipboard.finish(deadline);
        self.shelf.finish(deadline);
        self.reminders.finish(deadline);
        self.agents.finish(deadline);
    }
}
