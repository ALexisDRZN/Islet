//! Lo que `App` hace con los temas propios, el personaje y los widgets del escritorio.
use super::{App, Out};
use crate::{activity::Notice, buddy::{self, Life}, clock::Now, desk, hub::{state::key, HubCmd, HubOut, HubSlide, Press}, style::{from_classic, Order}, theme::{self, Palette}, ui::{id, FieldId}, views::{settings::Section, View}, widget_data};
use islet_core::{config::Todo, Action, Config, Wear};
use islet_look::{Rgb, Theme};
use islet_widgets::{Action as Asked, Kind};

/// Cuánto sigue escribiendo el personaje tras la última tecla.
const TYPING: f64 = 1.2;

impl App {
    /// Los colores de ahora: los del tema propio o los del de siempre.
    pub fn palette(&self) -> Palette {
        self.shell.look.as_ref().map_or_else(|| theme::palette(self.s.config.theme), |l| l.palette().into())
    }

    // --- Temas ---

    pub(super) fn style(&mut self, o: Order) {
        self.dirty = true;
        match o {
            Order::New => {
                let mut t = self.s.looks.worn(&self.s.base.config.style).map_or_else(|| from_classic(&theme::palette(self.s.base.config.theme)), |o| o.theme.clone());
                if t.name != "Mi tema" {
                    t.name = Theme::clean_name(&format!("{} mío", t.name)).unwrap_or(t.name);
                }
                self.keep(t);
            }
            Order::Edit(id) => {
                self.wear(Wear::Own(id));
                self.s.looks.edit(id);
                self.ui.section = Section::Look;
                self.fill_fields();
            }
            Order::Done => {
                self.unfocus();
                self.s.looks.draft = None;
            }
            Order::Part(p) => {
                self.s.looks.part(p);
                self.fill_hex();
            }
            Order::Scene(s) => self.s.looks.scene(s),
            Order::Material(m) => self.s.looks.material(m),
            Order::Undo => {
                self.s.looks.undo();
                self.fill_fields();
            }
            Order::Copy(id) => {
                if let Some(o) = self.s.looks.own(id) {
                    self.out.push(Out::Copy(o.theme.export()));
                    self.ui.copied = Some((copied_id(id), self.t));
                }
            }
            Order::Paste => {
                self.unfocus();
                self.out.push(Out::PasteTheme);
            }
            Order::Remove(id) => {
                self.unfocus();
                self.s.looks.remove(id);
                if self.s.config.style.wear == Wear::Own(id) {
                    self.wear(Wear::Classic);
                }
            }
            Order::Poke => return self.ui.buddy.poke(self.t),
        }
        self.out.push(Out::Themes);
    }
    /// Lo que había en el portapapeles al pedir pegar un tema.
    pub fn pasted_theme(&mut self, line: Option<&str>) {
        self.dirty = true;
        match line.map_or(Err("No hay texto copiado"), Theme::import) {
            Ok(t) => self.keep(t),
            Err(e) => self.s.looks.refused = Some(e),
        }
    }
    /// Lo agrega, se lo pone y lo abre en el editor.
    fn keep(&mut self, t: Theme) {
        match self.s.looks.add(t) {
            Some(id) => self.style(Order::Edit(id)),
            None => self.s.looks.refused = Some("Ya no caben más: borra uno para agregar otro"),
        }
    }
    fn wear(&mut self, w: Wear) {
        if self.s.config.style.wear != w {
            let mut c = self.s.config.clone();
            c.style.wear = w;
            self.configure(c);
        }
    }
    fn fill_fields(&mut self) {
        let Some(name) = self.s.looks.edited().map(|(_, o)| o.theme.name.clone()) else { return };
        self.unfocus();
        self.ui.field(FieldId::ThemeName).set(&name);
        self.fill_hex();
    }
    fn fill_hex(&mut self) {
        let Some(c) = self.s.looks.draft.as_ref().map(|d| d.picker.color()) else { return };
        self.ui.field(FieldId::ThemeColor).set(&c.to_string());
    }
    /// El selector se movió. El campo sigue al color, salvo que se esté escribiendo en él.
    pub(super) fn picked(&mut self, f: impl FnOnce(&mut islet_look::Picker)) {
        self.s.looks.pick(f);
        if self.ui.focus != Some(FieldId::ThemeColor) {
            self.fill_hex();
        }
        self.out.push(Out::Themes);
        self.dirty = true;
    }
    /// Cambió lo escrito en un campo: los del editor se aplican al momento.
    pub(super) fn typed(&mut self) {
        match self.ui.focus {
            Some(FieldId::ThemeName) => {
                let s = self.ui.text(FieldId::ThemeName);
                self.s.looks.rename(&s);
                self.out.push(Out::Themes);
            }
            Some(FieldId::ThemeColor) => {
                let Some(c) = Rgb::parse(self.ui.text(FieldId::ThemeColor).trim()) else { return };
                if self.s.looks.draft.as_ref().is_some_and(|d| d.picker.color() != c) {
                    self.picked(|p| p.set(c));
                }
            }
            _ => {}
        }
    }
    /// Al irse a otra parte se deja de editar; al cerrar y volver enseguida, no.
    pub(super) fn leave_editor(&mut self, v: View, s: Section) {
        if (v, s) != (View::Settings, Section::Look) {
            self.s.looks.draft = None;
            self.s.looks.refused = None;
        }
    }

    // --- Personaje ---

    /// Un aviso también le llega a él.
    pub(super) fn react(&mut self, n: &Notice) {
        self.ui.buddy.stir(self.t);
        if let Some((mood, secs)) = buddy::reaction(n, &self.s) {
            self.ui.buddy.flash(mood, secs, self.t);
        }
    }
    pub(super) fn live_buddy(&mut self, now: &Now) {
        if self.shell.open || self.pointer.is_some() || self.ui.focus.is_some() {
            self.ui.buddy.stir(self.t);
        }
        let style = &self.s.config.style;
        if !style.buddy {
            self.ui.buddy.seen = None;
            return;
        }
        let typing = self.ui.focus.is_some() && self.t - self.ui.typed_at < TYPING && self.ui.typed_at > 0.0;
        let life = Life {
            pal: style.pal,
            mood: buddy::mood(&self.s, typing, self.ui.buddy.idle(self.t)),
            pointer: self.pointer,
            hour: now.local.hour as f32 + now.local.minute as f32 / 60.0,
            still: self.ui.instant || self.s.saving(),
            open: self.shell.open,
        };
        self.dirty |= self.ui.buddy.live(self.t, life);
    }
    /// Segundos hasta su próximo cuadro.
    pub(super) fn buddy_wait(&self) -> f32 {
        let typed = self.ui.focus.map(|_| (self.ui.typed_at + TYPING - self.t) as f32).filter(|w| *w > 0.0);
        self.ui.buddy.wait(self.t, self.shell.open).into_iter().chain(typed).fold(f32::INFINITY, f32::min)
    }

    // --- Widgets ---

    pub(super) fn desk(&mut self, o: desk::Order) {
        self.dirty = true;
        if o != desk::Order::Clear && o != desk::Order::Edit(false) {
            // Acomodarlos en pausa no tendría sentido: se acaban de pedir.
            self.s.desk.editing = true;
            if !self.s.config.style.widgets {
                let c = Config { style: islet_core::Style { widgets: true, ..self.s.config.style.clone() }, ..self.s.config.clone() };
                self.configure(c);
            }
            // La isla abierta taparía el escritorio.
            self.close();
        }
        self.s.desk.clearing |= o == desk::Order::Clear;
        self.s.desk.failed = None;
        self.out.push(Out::Desk(o));
    }
    /// Lo que piden los widgets.
    pub fn widget(&mut self, a: Asked) {
        let at = |s: &crate::state::State, id: u64| widget_data::todo_ids(s).iter().position(|i| *i == id);
        match a {
            Asked::PlayPause => self.act(Action::PlayPause),
            Asked::Next => self.act(Action::Next),
            Asked::Previous => self.act(Action::Previous),
            Asked::Open(k) => {
                self.open(view_of(k), true);
                self.out.push(Out::Focus(true));
            }
            Asked::AddTodo(text) => self.todos(|t| t.insert(0, Todo { text, done: false })),
            Asked::ToggleTodo(id) => {
                if let Some(i) = at(&self.s, id) {
                    self.todos(|t| t[i].done ^= true);
                }
            }
            Asked::RemoveTodo(id) => {
                if let Some(i) = at(&self.s, id) {
                    self.todos(|t| {
                        t.remove(i);
                    });
                }
            }
            Asked::SetVolume { channel, volume } if channel == widget_data::GENERAL => self.set_volume(volume),
            Asked::SetVolume { channel, volume } => self.hub_slide(HubSlide::Program(key(&channel)), volume),
            Asked::ToggleMute(channel) if channel == widget_data::GENERAL => self.act(Action::ToggleMute),
            Asked::ToggleMute(channel) => {
                if let Some(p) = self.s.hub.program(key(&channel)) {
                    let o = HubOut::ProgramMute(p.id.clone(), !p.muted);
                    self.out.push(o.into());
                }
            }
            Asked::SaveNote { id, draft, text } => self.note_from_widget(id, draft, text),
            Asked::OpenNote(id) => {
                // Si ya se está escribiendo aquí, volver a abrirla perdería lo último.
                if self.s.hub.writing && self.ui.hub.editor.note == Some(id) {
                    self.open(View::Notes, true);
                } else if self.s.hub.notes.iter().any(|n| n.id == id) {
                    self.hub_run(HubCmd::Write(Some(id)));
                }
                self.out.push(Out::Focus(true));
            }
            Asked::StartStop => self.out.push(HubOut::Stopwatch(if self.s.hub.stopwatch.since.is_some() { Press::Pause } else { Press::Start }).into()),
            Asked::Lap => self.out.push(HubOut::Stopwatch(Press::Next).into()),
            Asked::ResetStopwatch => self.out.push(HubOut::Stopwatch(Press::Reset).into()),
            // Solo lo que el usuario eligió como favorito: de ahí salió la lista.
            Asked::Launch(id) => {
                if let Some(p) = self.s.config.favorites.iter().find(|p| p.to_string_lossy() == id.as_str()).cloned() {
                    self.out.push(Out::OpenFile(p));
                }
            }
            Asked::Editing(on) => self.s.desk.editing = on,
            Asked::Visible(v) => {
                (self.s.desk.visible, self.s.desk.stale) = (v, true);
                self.watch_stats();
            }
            Asked::Placed(v) => {
                self.s.desk.clearing &= !v.is_empty();
                self.s.desk.placed = v;
            }
            Asked::Failed(text) => {
                self.s.desk.failed = Some(text.clone());
                self.say(Notice::Widgets(text));
            }
        }
        self.s.desk.stale = true;
        self.dirty = true;
    }
}
/// Para confirmar en su botón que un tema se copió.
pub fn copied_id(theme: u64) -> u64 {
    id("tema-copiado", theme)
}
fn view_of(k: Kind) -> View {
    match k {
        Kind::Weather => View::Weather,
        Kind::Music => View::Media,
        Kind::System => View::Stats,
        Kind::Mixer => View::Sound,
        Kind::Battery => View::Control,
        Kind::Note => View::Notes,
        Kind::Month => View::Calendar,
        Kind::Stopwatch | Kind::Countdown => View::Timers,
        _ => View::Home,
    }
}
