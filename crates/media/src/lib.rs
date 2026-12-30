//! Canción actual (GSMTC) y audio (WASAPI). Dos hilos propios que solo despiertan cuando Windows avisa.
//!
//! `Media::start(sink)` empieza a informar `Event::Media` y `Event::Audio`; `handle` encola las acciones
//! sin bloquear; al soltar `Media` se quitan los avisos registrados y terminan los hilos.
mod artwork;
mod clock;
mod color;
mod playing;
mod policy;
mod sound;
mod worker;

use islet_core::{Action, Sink};
use worker::Worker;

pub struct Media {
    playing: Worker<playing::Msg>,
    sound: Worker<sound::Msg>,
}

impl Media {
    pub fn start(sink: Sink) -> Self {
        let for_sound = sink.clone();
        Self {
            playing: Worker::spawn("islet-musica", move |link| playing::run(link, sink)),
            sound: Worker::spawn("islet-audio", move |link| sound::run(link, for_sound)),
        }
    }

    /// Devuelve true si la acción es de este crate. No espera a que se cumpla.
    pub fn handle(&self, action: &Action) -> bool {
        match action {
            Action::PlayPause => self.playing.send(playing::Msg::PlayPause),
            Action::Next => self.playing.send(playing::Msg::Next),
            Action::Previous => self.playing.send(playing::Msg::Previous),
            Action::Seek(to) => self.playing.send(playing::Msg::Seek(*to)),
            Action::SetVolume(v) => self.sound.send(sound::Msg::SetVolume(*v)),
            Action::ToggleMute => self.sound.send(sound::Msg::ToggleMute),
            Action::ToggleMic => self.sound.send(sound::Msg::ToggleMic),
            Action::SetOutput(id) => self.sound.send(sound::Msg::SetOutput(id.clone())),
            _ => return false,
        }
        true
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        // Avisar a los dos antes de esperar a cualquiera: así el cierre no suma las dos esperas.
        self.playing.stop();
        self.sound.stop();
    }
}
