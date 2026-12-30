//! Lo que `Main` hace por esta parte. Hijo de `window`.
use super::{Main, Mode};
use crate::{app::Out, hub::{commands::orders, services::NO_START, HubOut}, os, views::command::ROWS};
use std::{sync::Arc, time::Duration};

impl Main {
    pub(super) fn hub_attend(&mut self) {
        let wants = if self.visible() && self.mode == Mode::Island { self.app.wants() } else { self.app.widget_wants() };
        if self.services.hub.attend(wants, &self.app.s.base.config.favorites) {
            self.app.s.hub.scanned = false;
        }
        // Con las órdenes de voz encendidas, los programas del buscador se pueden abrir por su nombre.
        let (c, known) = (&self.app.s.base.config, &mut self.app.s.extra.programs);
        if let Some(list) = self.services.hub.programs().filter(|l| c.tools.voice && !Arc::ptr_eq(l, known) && !(l.is_empty() && known.is_empty())) {
            *known = list.clone();
            self.services.extra.know(c, list);
        }
    }
    pub(super) fn hub_obey(&mut self, o: HubOut) {
        let hub = &mut self.services.hub;
        match o {
            HubOut::NewNote(text) => match hub.new_note(text) {
                Some(id) => self.app.note_made(id),
                None => self.app.sorry(NO_START.into()),
            },
            HubOut::WidgetNote { draft, text } => {
                // Dos guardados seguidos pueden llegar antes de saber su número.
                let done = match self.app.s.desk.made(draft) {
                    Some(id) => hub.obey(HubOut::EditNote(id, text)),
                    None => hub.new_note(text).map(|id| self.app.s.desk.note_made(draft, id)).ok_or_else(|| NO_START.into()),
                };
                if let Err(m) = done {
                    self.app.sorry(m);
                }
            }
            HubOut::PasteLink => {
                let link = os::clipboard_text(self.input).unwrap_or_default();
                let r = hub.paste_link(&link);
                if r.is_ok() {
                    self.app.forget_link(&link);
                }
                self.app.link_pasted(r);
            }
            HubOut::Ask(text) => {
                // La primera vez el buscador todavía no arranca: es esta misma vuelta la que lo pide.
                self.hub_attend();
                let found = self.services.hub.answers(&text, &orders(&self.app.s), ROWS);
                self.app.answered(&text, found);
            }
            o => {
                if let Err(m) = hub.obey(o) {
                    self.app.sorry(m);
                }
            }
        }
    }
    /// Islet se va: lo que se esté escribiendo, aquí o en un widget, se guarda antes de soltar la agenda.
    pub(super) fn hub_finish(&mut self) {
        self.quit = true;
        self.app.finish_note();
        self.services.desk.finish(Duration::from_secs(1));
        for n in self.mail.take() {
            self.app.news(n);
        }
        let (notes, rest) = std::mem::take(&mut self.app.out).into_iter().partition::<Vec<_>, _>(|o| matches!(o, Out::Hub(h) if h.writes_note()));
        self.app.out = rest;
        for o in notes {
            if let Out::Hub(h) = o {
                self.hub_obey(h);
            }
        }
    }
    /// Se cierra la sesión: No molestar, los iconos del escritorio y las notas quedan como deben.
    pub(super) fn hub_let_go(&mut self) {
        self.services.hub.let_go();
    }
}
