//! Comportamiento de esta parte dentro de `App`. Hijo de `app`: ve lo suyo sin tener que abrirlo.
use super::{App, Key, Out};
use crate::{
    activity::{Live, Notice},
    clock::{to_local, Now},
    fmt,
    hub::{activity::{HubLive, HubNotice}, commands::orders, editor::Ask, services::Wants, state::{key, Area, Row, TimeTab, Tools}, Found, HubCmd, HubNews, HubOut, HubSlide},
    parse,
    ui::{Cmd, FieldId, Kind, Slide, Ui},
    views::{settings::Section, View},
};
use islet_control::{BatteryEvent, BrightnessEvent, DesktopEvent, MixerEvent, QuietEvent, RadiosEvent, VpnEvent};
use islet_core::{Action, ClipContent, Config};
use islet_gfx::Icon;
use islet_plan::{AlarmSpec, Cause, PlanEvent};
use islet_watch::{Kind as Found2, LauncherEvent, WatchEvent};
use islet_widgets::Kind as Widget;
use std::time::Instant;

/// Lo que tarda como mucho Windows en cumplir un interruptor; una VPN ya dice ella sola que se está conectando.
const PATIENCE: f64 = 8.0;
/// Las notas se mandan a guardar tras esta pausa.
const SAVE: f64 = 0.6;
/// Una alarma que nadie atiende deja de sonar, pero sigue a la vista.
const RING: f64 = 120.0;
/// Lo copiado hace menos que esto es «recién copiado».
const JUST_COPIED: u64 = 30;
/// Un brillo que llega después de moverlo desde aquí es la confirmación, no una novedad.
const ECHO: f64 = 1.5;

impl From<HubOut> for Out {
    fn from(o: HubOut) -> Self {
        Out::Hub(o)
    }
}

impl App {
    fn ask(&mut self, o: HubOut) {
        self.out.push(o.into());
    }
    fn at(&self, v: View) -> bool {
        self.shell.open && self.shell.view == v
    }
    fn tell(&mut self, n: HubNotice) {
        self.say(Notice::Hub(n));
    }

    // --- Avisos ---

    /// Con la isla abierta, el aviso va encima sin tapar lo que haya. true: ya quedó dado (o no hace falta).
    pub(super) fn toast(&mut self, n: &Notice) -> bool {
        let shown = match n {
            Notice::Volume => View::Sound,
            Notice::Hub(HubNotice::Level(_) | HubNotice::LowDevice(_) | HubNotice::Trouble(_)) => View::Control,
            Notice::Hub(HubNotice::Phase(..)) if self.s.hub.time == TimeTab::Pomodoro => View::Timers,
            Notice::Hub(HubNotice::InUse { .. } | HubNotice::JobDone(_)) => View::Stats,
            // Lo que no se ve en ninguna vista.
            Notice::Hub(_) => View::Drop,
            _ => return false,
        };
        if self.shell.view != shown {
            self.ui.hub.toast = Some((n.clone(), self.t + n.seconds()));
        }
        true
    }

    // --- Servicios ---

    pub(super) fn hub_news(&mut self, n: HubNews) {
        let holding = self.down.as_ref().and_then(|d| if let Kind::Slider(Slide::Hub(h), _) = d.hit.kind { Some(h) } else { None });
        let modules = self.s.config.modules;
        let h = &mut self.s.hub;
        match n {
            HubNews::Mixer(MixerEvent::Programs(mut v)) => {
                // Lo que se está deslizando lo decide la mano, no el eco.
                if let Some(HubSlide::Program(k)) = holding {
                    if let (Some(new), Some(old)) = (v.iter_mut().find(|p| key(&p.id) == k), h.program(k)) {
                        (new.volume, new.muted) = (old.volume, old.muted);
                    }
                }
                h.programs = v;
            }
            HubNews::Mixer(MixerEvent::Peaks(v)) => h.peaks = v.into_iter().collect(),
            HubNews::Screens(e) => match e {
                BrightnessEvent::Screens(mut v) => {
                    if let Some(HubSlide::Screen(k)) = holding {
                        if let (Some(new), Some(old)) = (v.iter_mut().find(|p| key(&p.id) == k), h.screen(k)) {
                            new.level = old.level;
                        }
                    }
                    h.screens = Some(v);
                    h.trouble.remove(&Area::Screens);
                }
                BrightnessEvent::Changed(s) => {
                    let Some(old) = h.screens.iter_mut().flatten().find(|o| o.id == s.id) else { return };
                    if holding == Some(HubSlide::Screen(key(&s.id))) || old.level == s.level {
                        return;
                    }
                    let id = s.id.clone();
                    *old = s;
                    if modules.levels && self.t - self.ui.hub.level_at > ECHO {
                        self.tell(HubNotice::Level(id));
                    }
                }
                BrightnessEvent::Failed(m) => self.failed(Area::Screens, m),
            },
            HubNews::Radios(RadiosEvent::State(r)) => {
                h.radios = Some(r);
                h.trouble.remove(&Area::Radios);
                h.settle();
            }
            HubNews::Radios(RadiosEvent::Failed(m)) => {
                use crate::hub::state::Switch::*;
                h.pending.retain(|s, _| !matches!(s, Wifi | Bluetooth | Airplane));
                self.failed(Area::Radios, m);
            }
            HubNews::Vpn(VpnEvent::List(v)) => {
                h.vpns = Some(v);
                h.settle();
            }
            HubNews::Vpn(VpnEvent::Failed { message, .. }) => {
                h.pending.retain(|s, _| !matches!(s, crate::hub::state::Switch::Vpn(_)));
                self.failed(Area::Vpn, message);
            }
            HubNews::Quiet(QuietEvent::State(q)) => {
                h.focus_quiet &= q.active && q.ours;
                h.quiet = Some(q);
                h.trouble.remove(&Area::Quiet);
                if let Some(end) = h.focus_end.take() {
                    self.focus_until(Some(end));
                }
            }
            HubNews::Quiet(QuietEvent::Failed(m)) => {
                h.focus_quiet = false;
                self.failed(Area::Quiet, m);
            }
            HubNews::Desktop(DesktopEvent::Clean(on)) => {
                h.clean = Some(on);
                h.trouble.remove(&Area::Desktop);
                h.settle();
            }
            HubNews::Desktop(DesktopEvent::Failed(m)) => {
                h.pending.remove(&crate::hub::state::Switch::Clean);
                self.failed(Area::Desktop, m);
            }
            HubNews::IconsOff(on) => h.icons_off = on,
            HubNews::Devices(BatteryEvent::Devices(v)) => h.devices = v,
            HubNews::Devices(BatteryEvent::Low(d)) => {
                if modules.devices {
                    self.tell(HubNotice::LowDevice(d));
                }
            }
            HubNews::Watch(e) => self.watched(e),
            HubNews::Plan(e) => self.planned(e),
            // Hay programas nuevos: lo que se estaba buscando puede tener otra respuesta.
            HubNews::Launcher(LauncherEvent::Apps | LauncherEvent::Icon(_)) => h.bar.asked = None,
            HubNews::Launcher(LauncherEvent::Failed(m)) => self.failed(Area::Launcher, m),
            HubNews::Running(v) => h.open = v,
            HubNews::Power(m) => self.failed(Area::Power, m),
        }
    }
    pub fn sorry(&mut self, m: String) {
        self.tell(HubNotice::Trouble(m));
    }
    fn failed(&mut self, a: Area, message: String) {
        self.s.hub.trouble.insert(a, message.clone());
        self.tell(HubNotice::Trouble(message));
    }
    fn watched(&mut self, e: WatchEvent) {
        let h = &mut self.s.hub;
        match e {
            WatchEvent::Downloads(v) => h.downloads = v,
            WatchEvent::DownloadDone(f) => self.tell(HubNotice::Downloaded(f)),
            WatchEvent::DownloadCancelled => {}
            WatchEvent::Jobs(v) => h.jobs = v,
            WatchEvent::JobDone(who) => self.tell(HubNotice::JobDone(who)),
            WatchEvent::CapsLock(on) => self.tell(HubNotice::Caps(on)),
            WatchEvent::Layout(l) => self.tell(HubNotice::Layout(l)),
            WatchEvent::InUse(new) => {
                let old = std::mem::replace(&mut h.using, new.clone());
                let first = !std::mem::replace(&mut self.ui.hub.used_before, true);
                for (camera, now, was) in [(false, new.microphone, old.microphone), (true, new.camera, old.camera)] {
                    let fresh = now.into_iter().find(|a| !was.iter().any(|b| b.program == a.program));
                    if let Some(a) = fresh.filter(|_| !first) {
                        self.tell(HubNotice::InUse { camera, who: a.program.name });
                    }
                }
            }
            WatchEvent::DiscordCall(since) => h.call = since,
            WatchEvent::Front(_) => {}
        }
    }
    fn planned(&mut self, e: PlanEvent) {
        let h = &mut self.s.hub;
        match e {
            PlanEvent::Notes(v) => h.notes = v,
            PlanEvent::Pomodoro(p) => h.pomodoro = Some(p),
            PlanEvent::PhaseChanged { to, cause, .. } => {
                if cause != Cause::Skipped {
                    self.out.push(Out::Beep);
                    self.tell(HubNotice::Phase(to, cause));
                }
            }
            PlanEvent::Focus(end) => self.focus_until(end),
            PlanEvent::Stopwatch(w) => h.stopwatch = w,
            PlanEvent::Alarms(v) => {
                h.ringing.retain(|r| v.iter().any(|a| a.id == r.id));
                h.alarms = v;
                self.hush_if_done();
            }
            PlanEvent::AlarmRang(a) => {
                h.ringing.retain(|r| r.id != a.id);
                h.ringing.push(a);
                self.ui.hub.ring_until = Some(self.t + RING);
                self.ui.buddy.stir(self.t);
                self.ask(HubOut::Ring(true));
            }
            PlanEvent::AlarmMissed { alarm, at } => self.tell(HubNotice::Missed { label: alarm.spec.label, at }),
            PlanEvent::Calendar(v) => {
                h.soon.take_if(|s| !v.events.iter().any(|e| e.id == s.id && e.start == s.start));
                h.calendar = v;
            }
            PlanEvent::EventSoon(e) => {
                h.soon = Some(e.clone());
                self.tell(HubNotice::Soon(e));
            }
            PlanEvent::Problem(p) => self.failed(Area::Plan, p.to_string()),
        }
    }
    /// El Pomodoro pide silencio hasta `end`, o ya no. Lo que el usuario haya puesto por su cuenta manda.
    fn focus_until(&mut self, end: Option<Instant>) {
        let h = &mut self.s.hub;
        let Some(end) = end else {
            h.focus_end = None;
            if std::mem::take(&mut h.focus_quiet) {
                self.ask(HubOut::QuietOff);
            }
            return;
        };
        let Some(q) = &h.quiet else {
            h.focus_end = Some(end);
            return;
        };
        if q.active && !h.focus_quiet {
            return;
        }
        let left = end.saturating_duration_since(Instant::now());
        if !left.is_zero() {
            h.focus_quiet = true;
            self.ask(HubOut::Quiet(Some(left)));
        }
    }

    // --- Abrir, cerrar y configurar ---

    /// Antes de mostrar `v`, todavía con lo que se veía.
    pub(super) fn hub_opening(&mut self, v: View) {
        let from = (!self.shell.open).then_some(&self.live.0);
        let tab = match from {
            _ if !self.s.hub.ringing.is_empty() => Some(TimeTab::Alarms),
            Some(Live::Due(_) | Live::Timer(_)) => Some(TimeTab::Timers),
            Some(Live::Hub(HubLive::Pomodoro) | Live::Notice(Notice::Hub(HubNotice::Phase(..)))) => Some(TimeTab::Pomodoro),
            Some(Live::Hub(HubLive::Stopwatch)) => Some(TimeTab::Stopwatch),
            _ => None,
        };
        if let (View::Timers, Some(t)) = (v, tab) {
            self.s.hub.time = t;
        }
        if v != self.shell.view || from.is_some() {
            self.leave_note();
            (self.s.hub.tools, self.s.hub.adding) = (None, false);
        }
        if v == View::Command {
            let b = &mut self.s.hub.bar;
            (b.asked, b.of, b.enter, b.at) = (None, None, None, 0);
        }
        // Lo que ya se va a ver no hace falta avisarlo.
        let seen = |n: &Notice| matches!((n, v), (Notice::Volume, View::Sound) | (Notice::Hub(HubNotice::Level(_)), View::Control));
        self.ui.hub.toast.take_if(|t| seen(&t.0));
    }
    pub(super) fn hub_closing(&mut self) {
        self.leave_note();
        (self.s.hub.tools, self.s.hub.adding) = (None, false);
        for f in [FieldId::Command, FieldId::Notes] {
            self.ui.field(f).clear();
        }
        // Lo que flotaba sobre la abierta sigue en la compacta lo que le quedara.
        if let Some(t) = self.ui.hub.toast.take() {
            self.notice = Some(t);
        }
    }
    pub(super) fn hub_configured(&mut self, old: &Config) {
        let (new, h) = (self.s.config.modules, &mut self.s.hub);
        if old.modules == new {
            return;
        }
        // Lo que dejó de vigilarse no se queda pintado.
        if !new.downloads {
            h.downloads.clear();
        }
        if !new.jobs {
            h.jobs.clear();
        }
        if !new.privacy {
            h.using = Default::default();
            self.ui.hub.used_before = false;
        }
        if !new.calls {
            h.call = None;
        }
    }
    /// «Isla lista»: la vista de lo que importa ahora mismo, si hay algo.
    pub(super) fn ready_view(&self) -> Option<View> {
        if !self.s.config.modules.ready {
            return None;
        }
        let (s, now) = (&self.s, self.unix_now());
        let copied = s.clips.iter().any(|c| c.at.duration_since(std::time::UNIX_EPOCH).is_ok_and(|d| now.saturating_sub(d.as_secs()) < JUST_COPIED));
        if !s.hub.ringing.is_empty() || s.reminders.iter().any(|r| r.fired || r.is_timer) {
            Some(View::Timers)
        } else if s.hub.call.is_some() {
            Some(View::Sound)
        } else if copied {
            Some(View::Clipboard)
        } else {
            s.media.as_ref().is_some_and(|m| m.playing).then_some(View::Media)
        }
    }
    /// Atajo de la barra de comandos: la abre lista para escribir, o la cierra.
    pub(super) fn command_bar(&mut self) {
        if self.at(View::Command) {
            return self.close();
        }
        self.ui.field(FieldId::Command).clear();
        self.open(View::Command, true);
        self.focus(FieldId::Command);
    }
    /// Suena una alarma: la isla se deja ver aunque algo ocupe toda la pantalla.
    pub fn insists(&self) -> bool {
        !self.s.hub.ringing.is_empty()
    }
    /// Lo que piden los widgets que se ven en el escritorio, aunque la isla no esté. Y la voz, que abre programas por su
    /// nombre.
    pub fn widget_wants(&self) -> Wants {
        Wants { mixer: self.s.desk.shows(Widget::Mixer), devices: self.s.desk.shows(Widget::Battery), launcher: self.s.config.tools.voice, ..Wants::default() }
    }
    /// Lo que hay que tener encendido por lo que se está mirando.
    pub fn wants(&self) -> Wants {
        let review = self.at(View::Settings) && self.ui.section == Section::Review;
        let control = self.at(View::Control);
        let desk = self.widget_wants();
        Wants {
            mixer: self.at(View::Sound) || desk.mixer,
            peaks: self.at(View::Sound) && !self.ui.instant && self.s.hub.programs.iter().any(|p| p.active && !p.muted),
            screens: control || review,
            radios: control || review,
            vpns: control || review,
            devices: control || desk.devices,
            launcher: self.at(View::Command) || desk.launcher,
            running: self.at(View::Home) && !self.s.config.favorites.is_empty(),
        }
    }

    // --- Tiempo ---

    pub(super) fn hub_update(&mut self, now: &Now) {
        let t = self.t;
        let h = &mut self.s.hub;
        let n = h.pending.len();
        h.pending.retain(|_, p| t - p.1 < PATIENCE);
        self.dirty |= n != h.pending.len();
        if h.soon.take_if(|e| now.unix > e.start as f64 + 60.0).is_some() || self.ui.hub.toast.take_if(|q| t >= q.1).is_some() {
            self.dirty = true;
        }
        if self.ui.hub.ring_until.take_if(|q| t >= *q).is_some() {
            self.ask(HubOut::Ring(false));
        }
        if self.ui.hub.editor.changed.is_some_and(|c| t - c >= SAVE) {
            self.save_note();
        }
        if self.at(View::Command) {
            let text = self.ui.text(FieldId::Command);
            let b = &mut self.s.hub.bar;
            if b.asked.as_ref() != Some(&text) {
                b.asked = Some(text.clone());
                self.ask(HubOut::Ask(text));
            }
        }
    }
    /// El atajo de abrir, con una alarma sonando: la calla y deja a la vista cómo pararla. true: era para esto.
    pub(super) fn hush(&mut self) -> bool {
        if self.ui.hub.ring_until.take().is_none() {
            return false;
        }
        self.ask(HubOut::Ring(false));
        self.open(View::Timers, true);
        self.out.push(Out::Focus(true));
        true
    }
    fn hush_if_done(&mut self) {
        if self.s.hub.ringing.is_empty() && self.ui.hub.ring_until.take().is_some() {
            self.ask(HubOut::Ring(false));
        }
    }
    /// Segundos hasta el próximo cambio que se ve.
    pub(super) fn hub_next_visual(&self, now: &Now) -> f32 {
        let (h, open, view) = (&self.s.hub, self.shell.open, self.shell.view);
        let mut next = f32::INFINITY;
        let mut at = |s: f32| next = next.min(s.max(0.001));
        // Cada reloj cambia de segundo a su aire: se dibuja una vez, justo cuando lo hace.
        if !open && !self.s.config.tucked {
            let ticks = |l: &Live| if let Live::Hub(l) = l { l.next_second(&self.s, now) } else { None };
            [Some(&self.live.0), self.live.1.as_ref()].into_iter().flatten().filter_map(ticks).for_each(&mut at);
        }
        if open && view == View::Timers {
            let clock = match h.time {
                TimeTab::Stopwatch => HubLive::Stopwatch.next_second(&self.s, now),
                TimeTab::Pomodoro => HubLive::Pomodoro.next_second(&self.s, now),
                _ => None,
            };
            clock.into_iter().for_each(&mut at);
        }
        if open && !self.ui.instant && ((view == View::Control && !h.pending.is_empty()) || (view == View::Sound && self.wants().peaks)) {
            at(1.0 / 20.0);
        }
        next
    }
    /// Cuándo toca la próxima decisión, se vea o no.
    pub(super) fn hub_next_logic(&self) -> Option<f64> {
        let u = &self.ui.hub;
        let pending = self.s.hub.pending.values().map(|p| p.1 + PATIENCE + 0.01).reduce(f64::min);
        [u.toast.as_ref().map(|t| t.1), u.ring_until, u.editor.changed.map(|c| c + SAVE), pending].into_iter().flatten().reduce(f64::min)
    }

    // --- Deslizadores ---

    pub(super) fn hub_slide(&mut self, s: HubSlide, f: f32) {
        let h = &mut self.s.hub;
        match s {
            HubSlide::Program(k) => {
                let Some(p) = h.programs.iter_mut().find(|p| key(&p.id) == k) else { return };
                let v = (f.clamp(0.0, 1.0) * 100.0).round() / 100.0;
                if p.volume == v && !p.muted {
                    return;
                }
                let (id, muted) = (p.id.clone(), std::mem::take(&mut p.muted));
                p.volume = v;
                if muted {
                    self.ask(HubOut::ProgramMute(id.clone(), false));
                }
                self.ask(HubOut::ProgramVolume(id, v));
            }
            HubSlide::Screen(k) => {
                let Some(d) = h.screens.iter_mut().flatten().find(|p| key(&p.id) == k) else { return };
                let v = (f.clamp(0.0, 1.0) * 100.0).round() as u8;
                self.ui.hub.level_at = self.t;
                if d.level != v {
                    d.level = v;
                    let id = d.id.clone();
                    self.ask(HubOut::Level(id, v));
                }
            }
        }
    }
    pub(super) fn hub_nudge(&mut self, s: HubSlide, by: f32) {
        let now = match s {
            HubSlide::Program(k) => self.s.hub.program(k).map(|p| if p.muted { 0.0 } else { p.volume }),
            HubSlide::Screen(k) => self.s.hub.screen(k).map(|d| d.level as f32 / 100.0),
        };
        if let Some(v) = now {
            self.hub_slide(s, v + 0.05 * by);
        }
    }

    // --- Teclado ---

    /// true: lo tecleado ya tuvo dueño.
    pub(super) fn hub_insert(&mut self, s: &str) -> bool {
        match self.ui.focus {
            Some(FieldId::Note) => {
                self.ui.hub.editor.insert(s, self.t);
                self.ui.typed_at = self.t;
                self.dirty = true;
                true
            }
            Some(_) => {
                self.ui.asking = None;
                self.s.hub.bar.at = 0;
                false
            }
            // Escribir en Notas empieza a buscar.
            None if self.at(View::Notes) && !self.s.hub.writing && !s.trim().is_empty() && !self.s.hub.notes.is_empty() => {
                self.ui.focus = Some(FieldId::Notes);
                false
            }
            None if self.at(View::Command) && !s.trim().is_empty() => {
                self.ui.focus = Some(FieldId::Command);
                false
            }
            None => false,
        }
    }
    pub(super) fn hub_key(&mut self, k: Key, ctrl: bool, shift: bool) -> bool {
        match self.ui.focus {
            Some(FieldId::Note) if k != Key::Tab => {
                self.ui.typed_at = self.t;
                match self.ui.hub.editor.key(k, ctrl, shift, self.t) {
                    Ask::Nothing => {}
                    Ask::Copy(s) => self.out.push(Out::Copy(s)),
                    Ask::Cut(s) => self.out.push(Out::Cut(s)),
                    Ask::Paste => self.out.push(Out::Paste),
                    Ask::Leave => self.hub_run(HubCmd::CloseNote),
                }
                true
            }
            Some(FieldId::Command) => {
                let b = &mut self.s.hub.bar;
                let n = b.rows.len();
                match k {
                    Key::Enter => {
                        let text = self.ui.text(FieldId::Command);
                        if b.of.as_ref() == Some(&text) {
                            let at = b.at;
                            self.hub_run(HubCmd::Pick(at));
                        } else {
                            // Las filas son de lo que había antes de la última tecla.
                            b.enter = Some(text);
                        }
                    }
                    Key::Up | Key::Down if n > 0 => {
                        b.at = (b.at + if k == Key::Down { 1 } else { n - 1 }) % n;
                        self.ui.asking = None;
                    }
                    Key::PageUp => b.at = 0,
                    Key::PageDown => b.at = n.saturating_sub(1),
                    Key::Back | Key::Delete => {
                        (b.at, self.ui.asking) = (0, None);
                        return false;
                    }
                    _ => return false,
                }
                true
            }
            // Esc dentro de un apartado vuelve a la vista, no cierra la isla.
            None if k == Key::Esc && self.shell.view == View::Clipboard && self.s.hub.tools.is_some() => {
                self.s.hub.tools = None;
                true
            }
            None if k == Key::Esc && self.shell.view == View::Calendar && self.s.hub.adding => {
                self.s.hub.adding = false;
                true
            }
            None if k == Key::Esc && self.shell.view == View::Notes && self.s.hub.writing => {
                self.hub_run(HubCmd::CloseNote);
                true
            }
            _ => false,
        }
    }
    /// El servicio ya copió lo cortado. true: era de la nota.
    pub(super) fn hub_cut(&mut self, s: &str) -> bool {
        let e = &mut self.ui.hub.editor;
        if self.ui.focus != Some(FieldId::Note) {
            return false;
        }
        if e.selected() == s {
            e.erase(self.t);
            self.dirty = true;
        }
        true
    }

    // --- Notas ---

    fn save_note(&mut self) {
        let e = &mut self.ui.hub.editor;
        if e.changed.take().is_none() {
            return;
        }
        match (e.note, e.is_blank()) {
            (Some(id), false) => {
                let text = e.text();
                self.ask(HubOut::EditNote(id, text));
            }
            (None, false) => {
                let text = e.text();
                self.ask(HubOut::NewNote(text));
            }
            // En blanco se borra al dejarla: puede que se esté reescribiendo.
            _ => {}
        }
    }
    fn leave_note(&mut self) {
        if !std::mem::take(&mut self.s.hub.writing) {
            return;
        }
        self.save_note();
        let e = &self.ui.hub.editor;
        if let (Some(id), true) = (e.note, e.is_blank()) {
            self.ask(HubOut::DeleteNote(id));
        }
        if self.ui.focus == Some(FieldId::Note) {
            self.unfocus();
        }
    }
    /// Lo que se escribió en un widget, mientras se escribe. Una nota nueva llega varias veces con la misma marca.
    pub(super) fn note_from_widget(&mut self, id: Option<u64>, draft: u64, text: String) {
        match id.or_else(|| self.s.desk.made(draft)) {
            Some(id) if text.trim().is_empty() => self.hub_run(HubCmd::DeleteNote(id)),
            Some(id) => {
                // Si está abierta en la isla, que no la pise con lo de antes.
                if self.s.hub.writing && self.ui.hub.editor.note == Some(id) {
                    self.ui.hub.editor.open(Some(id), &text);
                }
                self.ask(HubOut::EditNote(id, text));
            }
            None if text.trim().is_empty() => {}
            None => self.ask(HubOut::WidgetNote { draft, text }),
        }
    }
    /// Islet se cierra: que se mande lo que falte por guardar.
    pub fn finish_note(&mut self) {
        self.leave_note();
    }
    /// La nota nueva ya tiene nombre propio.
    pub fn note_made(&mut self, id: u64) {
        self.ui.hub.editor.note.get_or_insert(id);
    }

    // --- Barra de comandos ---

    pub fn answered(&mut self, text: &str, found: Vec<Found>) {
        if self.s.hub.bar.asked.as_deref() != Some(text) {
            return;
        }
        let orders = orders(&self.s);
        let mut rows: Vec<Row> = found
            .into_iter()
            .filter_map(|(a, image)| {
                let shell = matches!(a.kind, Found2::Shell(_));
                let (icon, detail, cmd) = match a.kind {
                    Found2::App { id } => (Icon::Open, a.detail, HubOut::OpenApp(id).into()),
                    Found2::Command { id } => {
                        let o = orders.iter().find(|o| o.id == id)?;
                        (o.icon, "Islet".into(), o.cmd.clone())
                    }
                    Found2::Value { copy } => (Icon::Calculator, a.detail, HubCmd::Copy(copy).into()),
                    Found2::Web { text, link } => (if link { Icon::Globe } else { Icon::Search }, a.detail, HubCmd::Browse(text).into()),
                    Found2::Shell(c) => (Icon::Terminal, a.detail, HubOut::Shell(c).into()),
                };
                Some(Row { icon, image, title: a.title, detail, cmd, shell })
            })
            .collect();
        if let Some(r) = self.reminder_row(text) {
            // «10 min té» quiere decir una sola cosa; en «word 2010» seguramente se busca otra. Y una cuenta gana siempre.
            let clear = text.trim_start().starts_with(|c: char| c.is_ascii_digit()) || ["en ", "a las ", "mañana", "hoy "].iter().any(|w| text.trim_start().to_lowercase().starts_with(w));
            let value = matches!(rows.first(), Some(Row { icon: Icon::Calculator, .. }));
            rows.insert((value || !clear) as usize * rows.len().min(1), r);
        }
        rows.truncate(crate::views::command::ROWS);
        let b = &mut self.s.hub.bar;
        // Al buscar otra vez lo mismo (llegó un icono, hay programas nuevos) sigue elegida la misma fila, no el mismo hueco.
        let chosen = b.rows.get(b.at).filter(|_| b.at > 0 && b.of.as_deref() == Some(text));
        b.at = chosen.and_then(|c| rows.iter().position(|r| r.cmd == c.cmd)).unwrap_or(0);
        (b.rows, b.of) = (rows, Some(text.to_owned()));
        let enter = b.enter.take().is_some_and(|e| e == text);
        self.dirty = true;
        if enter && self.at(View::Command) {
            self.pick(0);
        }
    }
    fn reminder_row(&self, text: &str) -> Option<Row> {
        if text.trim_start().starts_with('>') {
            return None;
        }
        let now = self.unix_now();
        let named = |t: &str, what: &str| if t.is_empty() { what.to_owned() } else { t.to_owned() };
        let (icon, title, detail, action, when) = match parse::parse(text, now)? {
            parse::Entry::Timer { secs, text } => (Icon::Timer, named(&text, "Temporizador"), format!("Temporizador de {}", fmt::duration(secs)), Action::AddTimer { secs, text }, fmt::duration(secs)),
            parse::Entry::Reminder { due, text } => {
                let when = fmt::when(due, now, self.s.config.clock_24h);
                (Icon::Bell, named(&text, "Recordatorio"), format!("Recordatorio · {when}"), Action::AddReminder { due, text }, when)
            }
        };
        Some(Row { icon, image: None, title, detail, cmd: HubCmd::Remind(action, when).into(), shell: false })
    }
    fn pick(&mut self, i: usize) {
        let Some(r) = self.s.hub.bar.rows.get(i).cloned() else { return };
        self.s.hub.bar.at = i;
        // Lo que abre otra ventana le deja el teclado; lo demás se lo devuelve a la que lo tenía.
        let away = matches!(r.cmd, Cmd::Hub(HubCmd::Do(HubOut::OpenApp(_) | HubOut::Shell(_) | HubOut::Power(_))));
        self.run(r.cmd);
        if self.at(View::Command) && self.ui.asking.is_none() {
            self.close();
            if away {
                self.out.retain(|o| *o != Out::Focus(false));
            }
        }
    }

    // --- Órdenes ---

    /// Una alarma con lo que se escribió: «7:00 gimnasio».
    pub(super) fn add_alarm(&mut self, text: &str) -> bool {
        let Some((hour, minute, label)) = alarm_time(text, self.unix_now()) else { return false };
        self.ask(HubOut::AddAlarm(AlarmSpec { hour, minute, days: 0, enabled: true, label }));
        true
    }
    pub(super) fn hub_run(&mut self, c: HubCmd) {
        match c {
            HubCmd::Do(o) => {
                match &o {
                    HubOut::Join(_) | HubOut::Bring(_) | HubOut::Discord => {
                        self.close();
                        self.out.retain(|o| *o != Out::Focus(false));
                    }
                    HubOut::ScanScreens => self.s.hub.scanned = true,
                    _ => {}
                }
                self.done_with_notice();
                self.ui.hub.toast = None;
                self.ask(o);
            }
            HubCmd::Switch(s, on) => {
                use crate::hub::state::Switch::*;
                let area = match &s {
                    Wifi | Bluetooth | Airplane => Area::Radios,
                    Vpn(_) => Area::Vpn,
                    Clean => Area::Desktop,
                };
                self.s.hub.trouble.remove(&area);
                self.s.hub.pending.insert(s.clone(), (on, self.t));
                self.ask(match s {
                    Wifi => HubOut::Wifi(on),
                    Bluetooth => HubOut::Bluetooth(on),
                    Airplane => HubOut::Airplane(on),
                    Vpn(id) => HubOut::Vpn(id, on),
                    Clean => HubOut::Clean(on),
                });
            }
            HubCmd::Quiet(span) => {
                // Lo elegido a mano no lo quita el Pomodoro.
                self.s.hub.focus_quiet = false;
                self.ask(HubOut::Quiet(span));
            }
            HubCmd::QuietOff => {
                self.s.hub.focus_quiet = false;
                self.ask(HubOut::QuietOff);
            }
            HubCmd::Time(t) => {
                self.unfocus();
                self.open(View::Timers, false);
                self.s.hub.time = t;
            }
            HubCmd::AlarmDay(id, day) => {
                let Some(a) = self.s.hub.alarms.iter().find(|a| a.id == id) else { return };
                let spec = AlarmSpec { days: a.spec.days ^ (1 << day), enabled: true, ..a.spec.clone() };
                self.ask(HubOut::ChangeAlarm(id, spec));
            }
            HubCmd::AlarmDone(id) | HubCmd::AlarmLater(id) => {
                self.s.hub.ringing.retain(|a| a.id != id);
                self.ask(if matches!(c, HubCmd::AlarmDone(_)) { HubOut::DismissAlarm(id) } else { HubOut::SnoozeAlarm(id) });
                self.hush_if_done();
            }
            HubCmd::Write(note) => {
                self.leave_note();
                let text = note.and_then(|id| self.s.hub.notes.iter().find(|n| n.id == id)).map(|n| n.text.clone());
                self.open(View::Notes, false);
                self.ui.hub.editor.open(note.filter(|_| text.is_some()), text.as_deref().unwrap_or_default());
                self.s.hub.writing = true;
                self.focus(FieldId::Note);
            }
            HubCmd::CloseNote => self.leave_note(),
            HubCmd::PinNote => {
                self.save_note();
                if let Some(id) = self.ui.hub.editor.note {
                    let on = self.s.hub.notes.iter().any(|n| n.id == id && n.pinned);
                    self.ask(HubOut::PinNote(id, !on));
                }
            }
            HubCmd::DeleteNote(id) => {
                if self.ui.hub.editor.note == Some(id) {
                    self.save_note();
                    self.s.hub.writing = false;
                    self.unfocus();
                }
                self.ask(HubOut::DeleteNote(id));
                self.gone(HubNotice::NoteGone(id));
            }
            HubCmd::DeleteAlarm(id) => {
                let Some(a) = self.s.hub.alarms.iter().find(|a| a.id == id) else { return };
                let spec = a.spec.clone();
                self.ask(HubOut::DeleteAlarm(id));
                self.gone(HubNotice::AlarmGone(spec));
            }
            HubCmd::Undo => {
                (self.ui.hub.toast, self.notice) = (None, None);
                match self.ui.hub.gone.0.pop() {
                    Some(HubNotice::NoteGone(id)) => self.ask(HubOut::UndoNote(id)),
                    Some(HubNotice::AlarmGone(spec)) => self.ask(HubOut::AddAlarm(spec)),
                    _ => {}
                }
                if let Some(n) = self.ui.hub.gone.0.last().cloned() {
                    self.offer_undo(n);
                }
            }
            HubCmd::AddCalendar(on) => {
                self.s.hub.trouble.remove(&Area::Calendar);
                self.s.hub.adding = on;
            }
            HubCmd::Tools(clip) => {
                self.unfocus();
                let text = clip.and_then(|id| self.s.clips.iter().find(|c| c.id == id)).and_then(|c| if let ClipContent::Text(t) | ClipContent::Link(t) = &c.content { Some(Tools::new(c.id, t)) } else { None });
                self.s.hub.tools = text;
            }
            HubCmd::Tool(t) => {
                if let Some(q) = &mut self.s.hub.tools {
                    q.apply(t);
                }
            }
            HubCmd::CopyResult => {
                if let Some(Ok(r)) = self.s.hub.tools.take().map(|t| t.result) {
                    self.out.push(Out::Copy(r));
                }
            }
            HubCmd::Pick(i) => self.pick(i),
            HubCmd::Copy(s) => {
                self.out.push(Out::Copy(s));
                self.close();
                self.say(Notice::Copied("Resultado".into()));
            }
            HubCmd::Browse(s) => self.browse(Some(s)),
            HubCmd::Remind(a, when) => {
                self.act(a);
                self.close();
                self.tell(HubNotice::Set(when));
            }
            HubCmd::Hush => self.ui.hub.toast = None,
            HubCmd::Wear(theme, wear) => self.restyle(|c| (c.theme, c.style.wear) = (theme, wear)),
            HubCmd::Buddy(on) => self.restyle(|c| c.style.buddy = on),
            HubCmd::Widgets(on) => self.restyle(|c| c.style.widgets = on),
        }
    }
    /// Se quitó algo: se puede deshacer mientras dure el aviso, y con él lo que se quitó justo antes.
    fn gone(&mut self, n: HubNotice) {
        let (list, until) = &mut self.ui.hub.gone;
        if self.t >= *until {
            list.clear();
        }
        list.push(n.clone());
        self.offer_undo(n);
    }
    fn offer_undo(&mut self, n: HubNotice) {
        self.ui.hub.gone.1 = self.t + n.seconds();
        self.tell(n);
    }
    fn restyle(&mut self, f: impl FnOnce(&mut Config)) {
        let mut c = self.s.config.clone();
        f(&mut c);
        self.act(Action::SetConfig(Box::new(c)));
    }
    /// El enlace pegado no se queda en el historial de la isla.
    pub fn forget_link(&mut self, link: &str) {
        let ids: Vec<u64> = self.s.clips.iter().filter(|c| matches!(&c.content, ClipContent::Text(t) | ClipContent::Link(t) if t.trim() == link.trim())).map(|c| c.id).collect();
        for id in ids {
            self.out.push(Out::Act(Action::RemoveClip(id)));
        }
    }
    /// Cómo salió añadir un calendario por su enlace.
    pub fn link_pasted(&mut self, r: Result<(), String>) {
        self.dirty = true;
        match r {
            Ok(()) => {
                self.s.hub.adding = false;
                self.s.hub.trouble.remove(&Area::Calendar);
            }
            Err(m) => {
                self.s.hub.trouble.insert(Area::Calendar, m);
            }
        }
    }
}

/// (hora, minuto, nombre) de lo que se escribió para una alarma.
pub fn alarm_time(text: &str, now: u64) -> Option<(u8, u8, String)> {
    match parse::parse(text, now)? {
        parse::Entry::Reminder { due, text } => {
            let l = to_local(due);
            Some((l.hour as u8, l.minute as u8, text))
        }
        // «30 min» es una cuenta, no una hora.
        parse::Entry::Timer { .. } => None,
    }
}

/// Para las imágenes de prueba: un editor ya abierto.
pub fn open_note(ui: &mut Ui, text: &str, t: f64) {
    ui.hub.editor.open(Some(1), text);
    (ui.focus, ui.typed_at) = (Some(FieldId::Note), t);
}

#[cfg(test)]
#[path = "logic_tests.rs"]
mod tests;
