//! Piezas de interfaz: zonas de clic, animaciones por control y los controles comunes.
//! Cada cuadro se dibuja entero y registra de nuevo sus zonas; lo que dura entre cuadros vive en `Ui`.
use crate::{clock::Now, field::Field, hub::{HubCmd, HubSlide, HubUi}, os::Choose, state::State, theme::Palette, views::{settings::Section, View}};
use islet_convert::{JobId, Target};
use islet_core::{config::{OPEN_DELAY, REST_OPACITY, SIZE}, Action, Config, Pixels, Place, Shortcut, Spring};
use islet_gfx::{Canvas, Color, Icon, Rect, Text, Weight};
use std::{collections::HashMap, path::PathBuf, sync::Arc};

pub type Id = u64;

/// FNV-1a: ids estables entre cuadros sin guardar textos.
pub const fn id(name: &str, n: u64) -> Id {
    let (b, mut h, mut i) = (name.as_bytes(), 0xcbf2_9ce4_8422_2325u64, 0);
    while i < b.len() {
        h = (h ^ b[i] as u64).wrapping_mul(0x100_0000_01b3);
        i += 1;
    }
    (h ^ n).wrapping_mul(0x100_0000_01b3)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FieldId {
    Todo,
    Timer,
    Search,
    /// Ciudad del clima.
    City,
    /// Dirección o búsqueda en internet.
    Web,
    /// Programa o carpeta ante los que ocultarse.
    HideApp,
    /// Texto que traducir.
    Translate,
    /// Emisora de radio.
    Station,
    /// Canción de la carpeta propia.
    Song,
    /// Barra de comandos.
    Command,
    /// Buscar en las notas.
    Notes,
    /// Hora de una alarma nueva.
    Alarm,
    /// La nota abierta. No es un `Field`: la lleva `hub::editor`.
    Note,
    /// Del editor de temas: nombre y color escrito.
    ThemeName,
    ThemeColor,
}
/// Dónde se pueden soltar archivos.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zone {
    /// Elegir el formato después.
    Convert,
    /// Convertir ya a este formato.
    To(Target),
    Shelf,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Slide {
    Volume,
    Seek,
    /// Un ajuste: se aplica al soltarlo.
    Knob(Knob),
    Hub(HubSlide),
    /// Tono del color que se edita.
    Hue,
}
/// Ajustes con deslizador. Para añadir otro basta una entrada aquí: `Cx::knob` lo dibuja y `App` ya sabe moverlo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Knob {
    Size,
    RestOpacity,
    OpenDelay,
    /// Volumen del reproductor de Islet.
    Player,
}
impl Knob {
    /// (menor, mayor, paso)
    fn range(self) -> (f32, f32, f32) {
        match self {
            Knob::Size => (*SIZE.start() as f32, *SIZE.end() as f32, 5.0),
            Knob::RestOpacity => (*REST_OPACITY.start() as f32, *REST_OPACITY.end() as f32, 5.0),
            Knob::OpenDelay => (*OPEN_DELAY.start() as f32, *OPEN_DELAY.end() as f32, 50.0),
            Knob::Player => (0.0, 100.0, 5.0),
        }
    }
    /// Lo elegido, de 0 a 1.
    pub fn get(self, c: &Config) -> f32 {
        let (lo, hi, _) = self.range();
        let v = match self {
            Knob::Size => c.size as f32,
            Knob::RestOpacity => c.rest_opacity as f32,
            Knob::OpenDelay => c.open_delay as f32,
            Knob::Player => c.tools.player_volume as f32,
        };
        (v - lo) / (hi - lo)
    }
    fn value(self, f: f32) -> f32 {
        let (lo, hi, step) = self.range();
        (((lo + (hi - lo) * f.clamp(0.0, 1.0)) / step).round() * step).clamp(lo, hi)
    }
    pub fn set(self, c: &mut Config, f: f32) {
        let v = self.value(f);
        match self {
            Knob::Size => c.size = v as u8,
            Knob::RestOpacity => c.rest_opacity = v as u8,
            Knob::OpenDelay => c.open_delay = v as u16,
            Knob::Player => c.tools.player_volume = v as u8,
        }
    }
    /// Un paso, como fracción.
    pub fn step(self) -> f32 {
        let (lo, hi, step) = self.range();
        step / (hi - lo)
    }
    pub fn label(self, f: f32) -> String {
        let v = self.value(f);
        match self {
            Knob::OpenDelay if v == 0.0 => "Al instante".into(),
            Knob::OpenDelay => format!("{:.2} s", v / 1000.0),
            _ => format!("{v:.0} %"),
        }
    }
}
/// Filas que se reordenan arrastrando.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortList {
    Bar,
    Home,
    Favorites,
}
/// Lo que se está cambiando de lugar: el elemento, dónde va el puntero y de dónde se agarró.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sorting {
    pub list: SortList,
    pub id: Id,
    pub x: f32,
    pub grip: f32,
}
/// Lo que pasa al activar un control. Lo que no es de `core` lo resuelve la app.
#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    Act(Action),
    /// Abre la isla si hace falta.
    Go(View),
    Submit(FieldId),
    ClearField(FieldId),
    ToggleTodo(usize),
    RemoveTodo(usize),
    Autostart(bool),
    /// Convierte lo que espera formato.
    To(Target),
    /// Elegir formato para estos archivos.
    Offer(Vec<PathBuf>),
    /// Olvidar lo que esperaba formato, o guardarlo en el estante.
    DropOffer,
    ShelveOffer,
    PickFiles,
    CancelJob(JobId),
    /// Quitar de la lista; los archivos se quedan donde están.
    ForgetJob(JobId),
    ForgetJobs,
    OpenFile(PathBuf),
    RevealFile(PathBuf),
    /// Mostrar u ocultar el buscador de ciudad.
    EditCity(bool),
    PickCity(Place),
    RefreshWeather,
    AskAccess,
    AccessSettings,
    OpenNote(u32),
    RemoveNote(u32),
    ClearNotes,
    Fps(bool),
    /// Poner o quitar una sección de la barra.
    PinTab(View),
    Welcomed(View),
    /// Apartado de Ajustes.
    Section(Section),
    /// Devolver la isla a su sitio de siempre en este monitor.
    Center,
    /// Grabar una combinación para este atajo; otra vez, dejarlo.
    Learn(Shortcut),
    /// Abrir un favorito.
    Launch(PathBuf),
    /// Ocultarse ante el programa que estaba delante.
    HideFront,
    Choose(Choose),
    /// Pide un segundo clic en el mismo botón antes de hacer lo otro.
    Ask(Id, Box<Cmd>),
    /// Captura, música propia, traducción, chats y voz.
    Extra(crate::app::Do),
    /// Temas propios y personaje.
    Style(crate::style::Order),
    /// Widgets del escritorio.
    Desk(crate::desk::Order),
    Hub(HubCmd),
}
impl Cmd {
    /// ¿Quita un elemento de una lista, y el siguiente ocupa su sitio?
    pub fn removes(&self) -> bool {
        match self {
            Cmd::RemoveTodo(_) | Cmd::RemoveNote(_) | Cmd::ForgetJob(_) => true,
            Cmd::Act(a) => matches!(a, Action::RemoveClip(_) | Action::RemoveShelf(_) | Action::RemoveReminder(_) | Action::DismissAgent(_)),
            Cmd::Hub(h) => matches!(h, HubCmd::DeleteNote(_) | HubCmd::DeleteAlarm(_)),
            _ => false,
        }
    }
}
impl From<Action> for Cmd {
    fn from(a: Action) -> Self {
        Cmd::Act(a)
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Button(Cmd),
    /// La isla compacta (o su tira): el clic hace esto; arrastrarla la lleva a otro sitio.
    Pill(Cmd),
    /// Un lado de la compacta (-1 izquierda, 1 derecha): jalarlo cambia su ancho.
    Edge(f32, Cmd),
    /// Un elemento de una fila ordenable, con su posición en la configuración.
    Sort { list: SortList, at: usize, cmd: Cmd },
    /// Se puede arrastrar hacia otra ventana; el clic hace lo otro.
    Drag(Vec<PathBuf>, Cmd),
    /// Solo cuenta mientras se arrastran archivos.
    Zone(Zone),
    Slider(Slide, Rect),
    /// Cuadro de saturación y brillo del selector de color.
    Area(Rect),
    Field(FieldId, Rect),
    /// Barra de una lista: (lista, carril, alto de la barra, recorrido máximo).
    Scroll(Id, Rect, f32, f32),
}
#[derive(Clone, Debug)]
pub struct Hit {
    pub id: Id,
    pub rect: Rect,
    pub kind: Kind,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct ScrollArea {
    pub id: Id,
    pub rect: Rect,
    pub max: f32,
}

/// Parada del teclado. A diferencia de `Hit` incluye lo que una lista tiene fuera de la vista.
#[derive(Clone, Debug)]
pub struct Stop {
    pub id: Id,
    pub rect: Rect,
    pub kind: Kind,
    /// Índice en `areas` de la lista que lo contiene.
    pub area: Option<usize>,
    /// El elemento al que pertenece un botón que solo aparece sobre él.
    pub owner: Option<Id>,
    /// Lo que hace la tecla Supr.
    pub remove: Option<Cmd>,
}

pub struct Ui {
    pub hits: Vec<Hit>,
    pub stops: Vec<Stop>,
    pub areas: Vec<ScrollArea>,
    pub hover: Option<Id>,
    pub pressed: Option<Id>,
    /// Foco del teclado (Tab), distinto del campo donde se escribe.
    pub key_focus: Option<Id>,
    pub fields: HashMap<FieldId, Field>,
    pub focus: Option<FieldId>,
    /// Clic pendiente dentro de un campo: (campo, x, ampliar selección). Se resuelve al dibujar, que es cuando se puede medir.
    pub point: Option<(FieldId, f32, bool)>,
    /// Cuándo se tecleó por última vez: el cursor no parpadea mientras se escribe.
    pub typed_at: f64,
    /// Desde cuándo está el puntero sobre lo mismo, y si ya toca enseñar su nombre.
    pub hover_at: f64,
    pub tip_on: bool,
    /// Lo que está bajo el puntero tiene un nombre que enseñar.
    pub tip_here: bool,
    tip: Option<(Rect, String)>,
    /// Botón que espera el segundo clic.
    pub asking: Option<(Id, f64)>,
    /// Hay avisos de agentes que llegaron con la isla abierta en otra vista.
    pub news: bool,
    /// Cuándo se tomó cada muestra de `State::stats_history`.
    pub stats_at: Vec<f64>,
    pub scrolls: HashMap<Id, Spring>,
    anims: HashMap<Id, (Spring, u64)>,
    frame: u64,
    /// Sin transiciones: imágenes de prueba o animaciones apagadas en Windows.
    pub instant: bool,
    pub autostart: bool,
    /// Hay archivos suspendidos sobre la isla, y la zona en la que están.
    pub dropping: bool,
    pub zone: Option<Zone>,
    /// Cuándo se quiso fijar un icono más de los que caben en la barra.
    pub full: Option<f64>,
    /// Valor mostrado mientras se arrastra la posición de la canción.
    pub seek: Option<f32>,
    /// Fragmento recién copiado, para confirmarlo en su tarjeta.
    pub copied: Option<(u64, f64)>,
    /// Ajuste que se está deslizando y su valor de 0 a 1.
    pub knob: Option<(Knob, f32)>,
    pub sorting: Option<Sorting>,
    /// Apartado abierto de Ajustes.
    pub section: Section,
    /// Atajo que espera su combinación, y qué salió mal con la última.
    pub learning: Option<Shortcut>,
    pub refused: Option<(Shortcut, String)>,
    pub buddy: crate::buddy::Companion,
    /// Alto de cada `stack`, medido al dibujarlo.
    heights: HashMap<Id, f32>,
    /// Lo recién medido no era lo supuesto: hace falta otro cuadro.
    pub again: bool,
    pub hub: HubUi,
}

impl Default for Ui {
    fn default() -> Self {
        Self {
            hits: Vec::new(),
            stops: Vec::new(),
            areas: Vec::new(),
            hover: None,
            pressed: None,
            key_focus: None,
            fields: HashMap::new(),
            focus: None,
            point: None,
            typed_at: 0.0,
            hover_at: 0.0,
            tip_on: false,
            tip_here: false,
            tip: None,
            asking: None,
            news: false,
            stats_at: Vec::new(),
            scrolls: HashMap::new(),
            anims: HashMap::new(),
            frame: 0,
            instant: false,
            autostart: false,
            dropping: false,
            zone: None,
            full: None,
            seek: None,
            copied: None,
            knob: None,
            sorting: None,
            section: Section::default(),
            learning: None,
            refused: None,
            buddy: Default::default(),
            heights: HashMap::new(),
            again: false,
            hub: HubUi::default(),
        }
    }
}

pub fn tune(s: &mut Spring, response: f32, ratio: f32) {
    let t = Spring::new(0.0, response, ratio);
    (s.stiffness, s.damping) = (t.stiffness, t.damping);
}

impl Ui {
    /// Sin transiciones, para imágenes.
    pub fn still() -> Self {
        Self { instant: true, ..Self::default() }
    }
    /// Al empezar un cuadro (que gfx puede repetir si se perdió el dispositivo).
    pub fn begin(&mut self) {
        self.hits.clear();
        self.stops.clear();
        self.areas.clear();
        (self.tip, self.tip_here) = (None, false);
        self.buddy.seen = None;
        self.frame += 1;
    }
    pub fn end(&mut self) {
        let f = self.frame;
        self.anims.retain(|_, a| a.1 + 2 > f);
        let areas = &self.areas;
        for a in areas {
            if let Some(s) = self.scrolls.get_mut(&a.id) {
                s.to(s.target.clamp(0.0, a.max));
            }
        }
    }
    pub fn step(&mut self, dt: f32) {
        for (s, _) in self.anims.values_mut() {
            s.step(dt);
        }
        for s in self.scrolls.values_mut() {
            s.step(dt);
        }
    }
    pub fn moving(&self) -> bool {
        self.anims.values().any(|a| !a.0.at_rest()) || self.scrolls.values().any(|s| !s.at_rest())
    }
    /// Valor que persigue a `target` con un resorte propio de `id`. La primera vez nace en su sitio.
    pub fn anim(&mut self, id: Id, target: f32, response: f32) -> f32 {
        let f = self.frame;
        let e = self.anims.entry(id).or_insert_with(|| (Spring::new(target, response, 1.0), f));
        e.1 = f;
        if self.instant {
            e.0.snap(target);
        } else {
            e.0.to(target);
        }
        e.0.value
    }
    /// Como `anim`, pero solo se desliza si `gliding`; si no, sigue a `target` sin retraso.
    fn follow(&mut self, id: Id, target: f32, gliding: bool) -> f32 {
        let v = self.anim(id, target, 0.22);
        match self.anims.get_mut(&id) {
            Some(a) if !gliding && a.0.velocity == 0.0 => {
                a.0.snap(target);
                target
            }
            _ => v,
        }
    }
    pub fn at(&self, x: f32, y: f32) -> Option<&Hit> {
        self.hits.iter().rev().find(|h| h.rect.contains(x, y))
    }
    pub fn stop(&self, id: Id) -> Option<&Stop> {
        self.stops.iter().find(|s| s.id == id)
    }
    /// Las paradas en el orden en que se leen: de arriba a abajo, cada lista en su sitio aunque siga más allá de la
    /// vista, y los botones de un elemento justo detrás de él.
    pub fn tab_order(&self) -> Vec<&Stop> {
        let line = |y: f32| (y / 12.0).round() as i32;
        let place = |s: &Stop| {
            let own = s.owner.and_then(|o| self.stop(o)).unwrap_or(s);
            let top = own.area.and_then(|a| self.areas.get(a)).map_or(own.rect.y, |a| a.rect.y);
            (line(top), line(own.rect.y), own.rect.x as i32, own.id != s.id, s.rect.x as i32)
        };
        let mut v: Vec<&Stop> = self.stops.iter().collect();
        v.sort_by_key(|s| place(s));
        v
    }
    pub fn field(&mut self, f: FieldId) -> &mut Field {
        self.fields.entry(f).or_default()
    }
    pub fn text(&self, f: FieldId) -> String {
        self.fields.get(&f).map(Field::text).unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    /// Relleno con el acento.
    Primary,
    /// Tarjeta suave.
    Soft,
    /// Solo texto hasta que pasa el puntero.
    Ghost,
    /// A un clic de borrar algo.
    Danger,
}

/// Lo que recibe cada vista para dibujarse.
pub struct Cx<'a> {
    pub c: &'a Canvas<'a>,
    pub s: &'a State,
    pub p: &'a Palette,
    pub ui: &'a mut Ui,
    pub now: &'a Now,
    /// Las zonas de clic se recortan a esto (listas con desplazamiento). None = no registrar.
    pub clip: Option<Rect>,
    /// Lista y elemento a los que pertenece lo que se está dibujando.
    pub area: Option<usize>,
    pub owner: Option<Id>,
}

pub const RADIUS: f32 = 14.0;
const HINT_W: f32 = 356.0;

impl<'a> Cx<'a> {
    pub fn t(&self, size: f32, color: Color) -> Text {
        Text::new(size, color)
    }
    pub fn hit(&mut self, id: Id, r: Rect, kind: Kind) {
        let Some(k) = self.clip else { return };
        if !matches!(kind, Kind::Scroll(..) | Kind::Zone(_) | Kind::Edge(..)) {
            self.ui.stops.push(Stop { id, rect: r, kind: kind.clone(), area: self.area, owner: self.owner, remove: None });
        }
        let (x, y) = (r.x.max(k.x), r.y.max(k.y));
        let (w, h) = (r.right().min(k.right()) - x, r.bottom().min(k.bottom()) - y);
        if w > 2.0 && h > 2.0 {
            self.ui.hits.push(Hit { id, rect: Rect::new(x, y, w, h), kind });
        }
    }
    pub fn button_hit(&mut self, id: Id, r: Rect, cmd: Cmd) {
        self.hit(id, r, Kind::Button(cmd));
    }
    /// Supr sobre `id`, o sobre sus botones, hace esto. Llamar después de registrarlo.
    pub fn removable(&mut self, id: Id, cmd: Cmd) {
        if let Some(s) = self.ui.stops.iter_mut().rev().find(|s| s.id == id) {
            s.remove = Some(cmd);
        }
    }
    /// ¿Queda fuera de la parte visible de su lista? Basta con registrarlo para el teclado.
    pub fn unseen(&self, r: Rect) -> bool {
        self.area.and_then(|a| self.ui.areas.get(a)).is_some_and(|a| r.bottom() <= a.rect.y || r.y >= a.rect.bottom())
    }
    /// Nombre de un control que solo tiene icono: aparece al dejar el puntero encima o al llegar con el teclado.
    pub fn tip(&mut self, id: Id, r: Rect, text: &str) {
        if self.clip.is_none() {
            return;
        }
        let over = self.ui.hover == Some(id);
        self.ui.tip_here |= over;
        if over && self.ui.tip_on || self.ui.key_focus == Some(id) {
            self.ui.tip = Some((r, text.to_owned()));
        }
    }
    /// La pista pendiente, encima de todo y sin salirse de `frame`.
    pub fn draw_tip(&mut self, frame: Rect) {
        let tip = self.ui.tip.take();
        let v = self.ui.anim(id("pista", 0), tip.is_some() as u32 as f32, 0.14);
        let Some((r, text)) = tip else { return };
        let t = self.t(11.5, self.p.bg).weight(Weight::Medium).center();
        let (w, h) = (self.c.measure(&text, 240.0, &t).0 + 18.0, 23.0);
        let x = (r.center().0 - w / 2.0).clamp(frame.x + 8.0, (frame.right() - 8.0 - w).max(frame.x + 8.0));
        let y = if r.bottom() + 5.0 + h < frame.bottom() - 4.0 { r.bottom() + 5.0 } else { r.y - 5.0 - h };
        let b = self.c.snap_rect(Rect::new(x, y, w, h));
        self.c.layer(v, |c| {
            c.shadow(b.offset(0.0, 2.0), 8.0, 10.0, Color::BLACK.alpha(0.35));
            c.fill_round(b, 8.0, self.p.text);
            c.text(&text, b, &t);
        });
    }
    /// 0..1 según el puntero (o el foco del teclado) esté encima, y si está apretado.
    pub fn heat(&mut self, id: Id) -> f32 {
        let on = (self.ui.hover == Some(id) || self.ui.pressed == Some(id) || self.ui.key_focus == Some(id)) as u32 as f32;
        self.ui.anim(id ^ 0x5bd1, on, 0.18)
    }
    fn press(&mut self, id: Id) -> f32 {
        let on = (self.ui.pressed == Some(id)) as u32 as f32;
        self.ui.anim(id ^ 0x9e37, on, 0.12)
    }
    pub fn focus_ring(&self, id: Id, r: Rect, radius: f32) {
        if self.ui.key_focus == Some(id) {
            self.c.stroke_round(r.inset(-2.5), radius + 2.5, 1.5, self.p.accent);
        }
    }
    pub fn card(&self, r: Rect) {
        self.c.fill_round(r, RADIUS, self.p.fill);
    }

    pub fn icon_button(&mut self, id: Id, r: Rect, icon: Icon, size: f32, color: Color, cmd: Cmd) {
        let (h, k) = (self.heat(id), self.press(id));
        let radius = (r.h / 2.0).min(10.0);
        self.c.fill_round(r, radius, self.p.fill2.alpha(h * (1.0 - 0.3 * k)));
        let s = size * (1.0 - 0.08 * k);
        self.c.icon(icon, r.centered(s, s), color.mix(self.p.text, h * 0.6));
        self.focus_ring(id, r, radius);
        self.button_hit(id, r, cmd);
    }
    /// Ancho natural del botón de texto.
    pub fn button_width(&self, label: &str, icon: Option<Icon>) -> f32 {
        let t = self.t(12.0, self.p.text).weight(Weight::Semibold);
        self.c.measure(label, 400.0, &t).0 + 24.0 + if icon.is_some() { 20.0 } else { 0.0 }
    }
    pub fn button(&mut self, id: Id, r: Rect, label: &str, icon: Option<Icon>, look: Look, cmd: Cmd) {
        let (h, k) = (self.heat(id), self.press(id));
        let radius = (r.h / 2.0).min(11.0);
        let p = self.p;
        let fg = match look {
            Look::Primary => {
                let lift = if p.dark { Color::WHITE } else { Color::BLACK };
                self.c.fill_round(r, radius, p.accent.mix(lift, 0.14 * h).mix(p.bg, 0.12 * k));
                p.on_accent
            }
            Look::Soft => {
                self.c.fill_round(r, radius, p.fill2.alpha(0.8 + 0.6 * h - 0.4 * k));
                p.text
            }
            Look::Ghost => {
                self.c.fill_round(r, radius, p.fill2.alpha(h * (1.0 - 0.3 * k)));
                p.text2.mix(p.text, h)
            }
            Look::Danger => {
                self.c.fill_round(r, radius, p.danger.alpha(0.16 + 0.08 * h));
                p.danger
            }
        };
        let t = self.t(12.0, fg).weight(Weight::Semibold);
        let w = self.c.measure(label, r.w, &t).0;
        let gap = if icon.is_some() { 20.0 } else { 0.0 };
        let mut x = r.x + (r.w - w - gap) / 2.0;
        if let Some(i) = icon {
            self.c.icon(i, Rect::new(x - 1.0, r.y, 15.0, r.h), fg);
            x += gap;
        }
        self.c.text(label, Rect::new(x, r.y, w + 2.0, r.h), &t);
        self.focus_ring(id, r, radius);
        self.button_hit(id, r, cmd);
    }
    /// Botón que pide un segundo clic antes de hacer `cmd`: `label` pasa a `ask`. Se alinea a la derecha de `bar`.
    pub fn confirm(&mut self, id: Id, bar: &mut Rect, (label, ask): (&str, &str), icon: Option<Icon>, cmd: Cmd) {
        let on = self.ui.asking.is_some_and(|a| a.0 == id);
        // Siempre del ancho mayor: nada se mueve bajo el puntero entre un clic y otro.
        let w = self.button_width(label, icon).max(self.button_width(ask, icon));
        let (text, look) = if on { (ask, Look::Danger) } else { (label, Look::Ghost) };
        self.button(id, bar.cut_right(w), text, icon, look, Cmd::Ask(id, Box::new(cmd)));
    }
    pub fn wipe_button(&mut self, id: Id, bar: &mut Rect, cmd: Cmd) {
        self.confirm(id, bar, ("Vaciar", "¿Vaciar?"), Some(Icon::Trash), cmd);
    }
    pub fn toggle(&mut self, id: Id, r: Rect, on: bool) {
        let v = self.ui.anim(id ^ 0x70, on as u32 as f32, 0.24);
        let r = r.centered(36.0, 22.0);
        let p = self.p;
        self.c.fill_round(r, 11.0, p.fill2.alpha(1.5).mix(p.accent, v));
        let off = if p.dark { p.text2 } else { p.text3 };
        if !p.dark {
            // Sobre papel, el carril apagado apenas se distingue de la tarjeta sin un contorno.
            self.c.stroke_round(r, 11.0, 1.25, p.text3.alpha(1.0 - v));
        }
        self.c.circle((r.x + 11.0 + 14.0 * v, r.y + 11.0), 8.0, off.mix(p.on_accent, v));
        self.focus_ring(id, r, 11.0);
    }
    /// Opciones excluyentes en una sola pieza. Reparte `r` en partes iguales.
    pub fn segments(&mut self, name: &str, r: Rect, list: Vec<(&str, bool, Cmd)>) {
        let p = self.p;
        self.c.fill_round(r, 9.0, p.fill2.alpha(0.9));
        let n = list.len();
        let at = list.iter().position(|l| l.1).unwrap_or(0) as f32;
        let at = self.ui.anim(id(name, 99), at, 0.24);
        let w = r.w / n.max(1) as f32;
        self.c.fill_round(Rect::new(r.x + w * at, r.y, w, r.h).inset(2.5), 7.0, p.accent.alpha(0.20));
        for (i, ((label, on, cmd), b)) in list.into_iter().zip(r.columns(n, 0.0)).enumerate() {
            let key = id(name, i as u64);
            let h = self.heat(key);
            let t = self.t(12.0, if on { p.text } else { p.text2.mix(p.text, h) }).weight(if on { Weight::Semibold } else { Weight::Medium }).center();
            self.c.text(label, b, &t);
            self.focus_ring(key, b.inset(2.5), 7.0);
            self.button_hit(key, b, cmd);
        }
    }
    /// Texto corto en una cápsula. Devuelve lo que ocupó a la izquierda de `r`.
    pub fn tag(&self, r: &mut Rect, text: &str, color: Color) {
        let t = self.t(11.0, color).weight(Weight::Semibold).center();
        let w = self.c.measure(text, 200.0, &t).0 + 14.0;
        let b = r.cut_left(w).centered(w, 19.0);
        self.c.fill_round(b, 9.5, color.alpha(0.14));
        self.c.text(text, b, &t);
    }
    /// Barra fina que engorda bajo el puntero. La zona de clic es toda la altura de `r`.
    pub fn slider(&mut self, id: Id, r: Rect, value: f32, color: Color, kind: Option<Slide>) {
        let h = if kind.is_some() { self.heat(id) } else { 0.0 };
        let v = value.clamp(0.0, 1.0);
        let thick = 5.0 + 2.0 * h;
        let bar = Rect::new(r.x, r.y + (r.h - thick) / 2.0, r.w, thick);
        self.c.fill_round(bar, thick / 2.0, self.p.fill2.alpha(1.35));
        let w = (r.w * v).max(if v > 0.0 { thick } else { 0.0 });
        self.c.fill_round(Rect { w, ..bar }, thick / 2.0, color);
        if h > 0.01 {
            let x = (r.x + r.w * v).clamp(r.x + 6.0, r.right() - 6.0);
            self.c.circle((x, r.y + r.h / 2.0), 7.0 * h, if self.p.dark { Color::WHITE } else { color });
        }
        if let Some(k) = kind {
            self.focus_ring(id, Rect::new(r.x, r.y + r.h / 2.0 - 8.0, r.w, 16.0), 8.0);
            self.hit(id, r.inset(-3.0), Kind::Slider(k, r));
        }
    }
    /// Orden que cambia la configuración.
    pub fn set(&self, f: impl FnOnce(&mut Config)) -> Cmd {
        let mut c = self.s.config.clone();
        f(&mut c);
        Cmd::Act(Action::SetConfig(Box::new(c)))
    }
    /// Arco que gira mientras se espera algo sin saber cuánto falta (`App::next_visual` le pone el ritmo).
    pub fn spinner(&self, center: (f32, f32), radius: f32) {
        let a = if self.ui.instant { 40.0 } else { (self.now.t * 300.0 % 360.0) as f32 };
        self.c.arc(center, radius, 0.0, 360.0, 2.6, self.p.accent.alpha(0.20));
        self.c.arc(center, radius, a, 95.0, 2.6, self.p.accent);
    }
    /// Lista vacía o paso pendiente, con lo que se puede hacer al respecto.
    pub fn empty_with(&mut self, r: Rect, icon: Icon, title: &str, hint: &str, actions: Vec<(&str, Option<Icon>, Look, Cmd)>) {
        let widths: Vec<f32> = actions.iter().map(|a| self.button_width(a.0, a.1) + 6.0).collect();
        let total = widths.iter().sum::<f32>() + 8.0 * (widths.len().max(1) - 1) as f32;
        let text = self.empty_height(r, hint);
        let mut b = r.centered(r.w, text + 14.0 + 32.0);
        self.empty(b.cut_top(text), icon, title, hint);
        let mut row = b.cut_bottom(32.0).centered(total, 32.0);
        for (i, ((label, icon, look, cmd), w)) in actions.into_iter().zip(widths).enumerate() {
            self.button(id("vacio", i as u64), row.cut_left(w), label, icon, look, cmd);
            row.cut_left(8.0);
        }
    }
    fn empty_height(&self, r: Rect, hint: &str) -> f32 {
        let t = self.t(12.0, self.p.text2).center().lines(3).top();
        44.0 + 12.0 + 20.0 + 3.0 + self.c.measure(hint, HINT_W.min(r.w - 24.0), &t).1
    }
    pub fn empty(&self, r: Rect, icon: Icon, title: &str, hint: &str) {
        let p = self.p;
        let hint_t = self.t(12.0, p.text2).center().lines(3).top();
        let hint_w = HINT_W.min(r.w - 24.0);
        let mut b = r.centered(r.w - 16.0, self.empty_height(r, hint));
        let top = b.cut_top(44.0).centered(44.0, 44.0);
        self.c.fill_round(top, 15.0, p.accent.alpha(0.13));
        self.c.icon(icon, top.centered(22.0, 22.0), p.accent);
        b.cut_top(12.0);
        self.c.text(title, b.cut_top(20.0), &self.t(14.0, p.text).weight(Weight::Semibold).center());
        b.cut_top(3.0);
        self.c.text(hint, b.centered(hint_w, b.h), &hint_t);
    }
    /// Lista con desplazamiento: `f` recibe el rectángulo del contenido, ya corrido. `in_card`: vive dentro de una
    /// tarjeta; si no, al desbordar aprovecha el margen inferior de la isla para que la última fila se vea entera.
    pub fn scroll(&mut self, id: Id, view: Rect, content_h: f32, in_card: bool, f: impl FnOnce(&mut Self, Rect)) {
        let extra = if !in_card && content_h > view.h + 0.5 { 11.0 } else { 0.0 };
        let (view, content_h) = (Rect { h: view.h + extra, ..view }, content_h + extra);
        let max = (content_h - view.h).max(0.0);
        let outer_area = self.area;
        if self.clip.is_some() {
            self.area = Some(self.ui.areas.len());
            self.ui.areas.push(ScrollArea { id, rect: view, max });
        }
        let s = self.ui.scrolls.entry(id).or_insert_with(|| Spring::new(0.0, 0.22, 1.0));
        if self.ui.instant {
            s.snap(s.target.clamp(0.0, max));
        }
        let at_rest = s.at_rest();
        let y = if at_rest { self.c.snap(s.value) } else { s.value }.clamp(-20.0, max + 20.0);
        let outer = self.clip;
        self.clip = outer.map(|_| view);
        let c = self.c;
        // Los bordes se desvanecen para que se note que sigue.
        let (deep, near) = (if in_card { 10.0 } else { 14.0 }, |d: f32| (d / 14.0).clamp(0.0, 1.0));
        c.clip_fade(view, deep, near(y), near(max - y), |_| f(self, Rect::new(view.x, view.y - y, view.w, content_h - extra)));
        (self.clip, self.area) = (outer, outer_area);
        if max > 0.5 {
            let track = view.h - extra;
            let h = (track * view.h / content_h).max(24.0);
            let k = Rect::new(view.right() + if in_card { 1.0 } else { 5.0 }, view.y + (track - h) * (y / max).clamp(0.0, 1.0), 3.0, h);
            let key = id ^ 0x5c20;
            let hot = self.heat(key);
            c.fill_round(k.inset_xy(-0.75 * hot, 0.0), 1.5 + 0.75 * hot, self.p.text3.mix(self.p.text2, hot).alpha(0.75 + 0.25 * hot));
            self.hit(key, Rect::new(k.x - 3.0, view.y, 11.0, track), Kind::Scroll(id, Rect { h: track, ..view }, h, max));
        }
    }
    pub fn field(&mut self, f: FieldId, r: Rect, icon: Icon, placeholder: &str) {
        let p = self.p;
        let key = id("campo", f as u64);
        let on = self.ui.focus == Some(f);
        let (h, k) = (self.heat(key), self.ui.anim(key ^ 0x33, on as u32 as f32, 0.18));
        let c = self.c;
        c.fill_round(r, 11.0, p.fill.mix(p.fill2, (h * 0.5 + k * 0.4).min(1.0)));
        if k > 0.01 {
            c.stroke_round(r, 11.0, 1.25, p.accent.alpha(k * 0.75));
        }
        c.icon(icon, Rect::new(r.x + 10.0, r.y, 16.0, r.h), p.text3.mix(p.accent, k));
        let mut inner = Rect::new(r.x + 34.0, r.y, r.w - 46.0, r.h);
        if let Some((q, x, select)) = self.ui.point {
            if q == f {
                self.ui.point = None;
                let e = self.ui.fields.entry(f).or_default();
                let at = caret_at(c, e, inner, x);
                e.place(at, select);
            }
        }
        let field = self.ui.fields.entry(f).or_default().clone();
        self.hit(key, r, Kind::Field(f, inner));
        if !field.is_empty() {
            let b = Rect::new(r.right() - r.h, r.y, r.h, r.h).centered(28.0, 28.0);
            self.icon_button(key ^ 0x44, b, Icon::Close, 12.0, p.text3, Cmd::ClearField(f));
            inner.w -= 18.0;
        }
        let t = self.t(13.0, p.text);
        // `measure` ignora los espacios del final; con una marca detrás, no.
        let mark = c.measure("|", 100.0, &t).0;
        let x_of = |n: usize| if n == 0 { 0.0 } else { c.measure(&(field.prefix(n) + "|"), f32::INFINITY, &t).0 - mark };
        let caret = x_of(field.caret());
        let full = x_of(field.len());
        let mut sx = field.scroll.min((full - inner.w + 2.0).max(0.0));
        if on {
            sx = sx.clamp((caret - inner.w + 2.0).max(0.0), caret.max(0.0));
        } else {
            sx = 0.0;
        }
        if let Some(q) = self.ui.fields.get_mut(&f) {
            q.scroll = sx;
        }
        if field.is_empty() {
            c.text(placeholder, inner, &t.color(p.text3));
        }
        c.clip_round(Rect::new(inner.x - 1.0, inner.y, inner.w + 2.0, inner.h), 0.0, |c| {
            let (a, b) = field.selection();
            if on && a != b {
                let (xa, xb) = (x_of(a), x_of(b));
                c.fill_round(Rect::new(inner.x + xa - sx, inner.y + (inner.h - 20.0) / 2.0, xb - xa, 20.0), 4.0, p.accent.alpha(0.32));
            }
            let w = if on { full + 40.0 } else { inner.w };
            c.text(&field.text(), Rect::new(inner.x - sx, inner.y, w, inner.h), &t);
            if on && a == b && self.caret_visible() {
                let x = c.snap(inner.x + caret - sx);
                c.fill_round(Rect::new(x, inner.y + (inner.h - 17.0) / 2.0, 1.6, 17.0), 0.8, p.accent);
            }
        });
    }
    pub fn caret_visible(&self) -> bool {
        caret_phase(self.now.t, self.ui.typed_at).0
    }
}

/// Alto de una fila de ajustes y aire entre ellas.
const ROW: f32 = 42.0;
const GAP: f32 = 6.0;

/// Filas de ajustes y formularios. Todas se cortan de arriba de `k`, así que se escriben una debajo de otra dentro de un
/// `stack`, que se encarga del desplazamiento.
impl Cx<'_> {
    /// Contenido de alto desconocido con desplazamiento: mide lo que `f` corta de `k` y lo recuerda para el cuadro
    /// siguiente.
    pub fn stack(&mut self, id: Id, r: Rect, f: impl FnOnce(&mut Self, &mut Rect)) {
        const LONG: f32 = 10_000.0;
        let known = self.ui.heights.get(&id).copied();
        let mut used = 0.0;
        self.scroll(id, r, known.unwrap_or(r.h), false, |cx, body| {
            let mut k = Rect { h: LONG, ..body };
            f(cx, &mut k);
            used = (LONG - k.h - GAP).max(0.0);
        });
        if known.is_none_or(|h| (h - used).abs() > 0.5) {
            self.ui.heights.insert(id, used);
            self.ui.again = true;
        }
    }
    pub fn row(&mut self, k: &mut Rect, h: f32) -> Rect {
        let r = k.cut_top(h);
        k.cut_top(GAP);
        r
    }
    /// Título de un grupo de filas.
    pub fn title(&mut self, k: &mut Rect, s: &str) {
        k.cut_top(6.0);
        let r = k.cut_top(18.0);
        k.cut_top(4.0);
        self.c.text(s, Rect { x: r.x + 2.0, ..r }, &self.t(12.0, self.p.text2).weight(Weight::Semibold));
    }
    /// Párrafo de ayuda.
    pub fn note(&mut self, k: &mut Rect, s: &str) {
        let t = self.t(11.5, self.p.text2).lines(6).top();
        let h = self.c.measure(s, k.w - 4.0, &t).1.ceil();
        let r = self.row(k, h + 2.0);
        self.c.text(s, r.inset_xy(2.0, 0.0), &t);
    }
    pub fn labels(&self, q: Rect, title: &str, sub: &str, color: Color) {
        let t = self.t(12.5, self.p.text).weight(Weight::Medium);
        if sub.is_empty() {
            return self.c.text(title, q, &t);
        }
        let mut two = q.centered(q.w, 32.0);
        self.c.text(title, two.cut_top(17.0), &t);
        self.c.text(sub, two, &self.t(11.0, color));
    }
    /// Fila que es un botón entero. Devuelve su interior, o None si no se ve y basta con el teclado.
    pub fn pressable(&mut self, k: &mut Rect, id: Id, cmd: Cmd) -> Option<(Rect, f32)> {
        let r = self.row(k, ROW);
        self.button_hit(id, r, cmd);
        if self.unseen(r) {
            return None;
        }
        let h = self.heat(id);
        self.c.fill_round(r, RADIUS, self.p.fill.mix(self.p.fill2, h * 0.7));
        Some((r.inset_xy(13.0, 0.0), h))
    }
    pub fn switch(&mut self, k: &mut Rect, id: Id, title: &str, sub: &str, on: bool, cmd: Cmd) {
        let Some((mut q, _)) = self.pressable(k, id, cmd) else { return };
        self.toggle(id, q.cut_right(36.0), on);
        q.cut_right(10.0);
        self.labels(q, title, sub, self.p.text2);
    }
    /// Fila que lleva a otra parte o hace algo.
    pub fn link(&mut self, k: &mut Rect, id: Id, title: &str, sub: &str, label: &str, cmd: Cmd) {
        let at = Rect { h: ROW, ..*k };
        let Some((mut q, h)) = self.pressable(k, id, cmd) else { return };
        let p = self.p;
        self.focus_ring(id, at.inset(2.5), RADIUS - 2.5);
        self.c.icon(Icon::Right, q.cut_right(14.0).offset(3.0, 0.0), p.text3.mix(p.text, h));
        q.cut_right(4.0);
        let t = self.t(12.0, p.text2.mix(p.text, h)).weight(Weight::Medium).end();
        let w = self.c.measure(label, 160.0, &t).0;
        self.c.text(label, q.cut_right(w), &t);
        q.cut_right(10.0);
        self.labels(q, title, sub, p.text2);
    }
    /// Una de varias opciones cortas. `w`: ancho de la pieza de la derecha.
    pub fn choice(&mut self, k: &mut Rect, name: &str, title: &str, sub: &str, w: f32, list: Vec<(&str, bool, Cmd)>) {
        let r = self.row(k, ROW);
        self.card(r);
        let mut q = r.inset_xy(13.0, 0.0);
        let s = q.cut_right(w).offset(6.0, 0.0);
        self.segments(name, s.centered(w, 30.0), list);
        q.cut_right(10.0);
        self.labels(q, title, sub, self.p.text2);
    }
    /// Ajuste con deslizador: el valor se ve mientras se mueve y se guarda al soltarlo.
    pub fn knob(&mut self, k: &mut Rect, title: &str, sub: &str, knob: Knob) {
        let r = self.row(k, ROW);
        self.card(r);
        let f = self.ui.knob.filter(|q| q.0 == knob).map_or_else(|| knob.get(&self.s.config), |q| q.1);
        let mut q = r.inset_xy(13.0, 0.0);
        let t = self.t(12.0, self.p.text2).weight(Weight::Medium).tabular().end();
        self.c.text(&knob.label(f), q.cut_right(62.0), &t);
        q.cut_right(8.0);
        let bar = q.cut_right(120.0);
        q.cut_right(12.0);
        self.slider(id("perilla", knob as u64), bar.centered(120.0, 30.0), f, self.p.accent, Some(Slide::Knob(knob)));
        self.labels(q, title, sub, self.p.text2);
    }
    /// Campo de texto con su botón. Entrar hace lo mismo que el botón: `Cmd::Submit`.
    pub fn entry(&mut self, k: &mut Rect, f: FieldId, icon: Icon, placeholder: &str, button: &str) {
        let mut r = self.row(k, 34.0);
        let w = self.button_width(button, None);
        let go = r.cut_right(w);
        r.cut_right(6.0);
        self.field(f, r, icon, placeholder);
        self.button(id("enviar", f as u64), go, button, None, Look::Soft, Cmd::Submit(f));
    }
    /// Cosas que se encienden por separado, en los renglones que hagan falta.
    pub fn chips(&mut self, k: &mut Rect, name: &str, list: Vec<(&str, Option<Icon>, bool, Cmd)>) {
        self.flow(k, list.len(), |cx, i| cx.button_width(list[i].0, list[i].1), |cx, i, r| {
            let (label, icon, on, cmd) = &list[i];
            let (key, p) = (id(name, i as u64), cx.p);
            let (h, v) = (cx.heat(key), cx.ui.anim(id(name, i as u64) ^ 0x71, *on as u32 as f32, 0.2));
            cx.c.fill_round(r, 11.0, p.fill.mix(p.fill2, h * 0.7).mix(p.accent.alpha(0.20), v));
            cx.c.stroke_round(r.inset(0.5), 10.5, 1.0, p.accent.alpha(0.55 * v));
            let fg = p.text2.mix(p.text, h.max(v));
            let mut q = r.inset_xy(12.0, 0.0);
            if let Some(i) = icon {
                cx.c.icon(*i, q.cut_left(15.0).offset(-1.0, 0.0), fg.mix(p.accent, v));
                q.cut_left(5.0);
            }
            cx.c.text(label, q, &cx.t(12.0, fg).weight(Weight::Semibold).center());
            cx.focus_ring(key, r, 11.0);
            cx.button_hit(key, r, cmd.clone());
        });
    }
    /// Botones sueltos bajo unas filas.
    pub fn buttons(&mut self, k: &mut Rect, name: &str, list: Vec<(&str, Option<Icon>, Look, Cmd)>) {
        self.flow(k, list.len(), |cx, i| cx.button_width(list[i].0, list[i].1), |cx, i, r| {
            let (label, icon, look, cmd) = list[i].clone();
            cx.button(id(name, i as u64), r, label, icon, look, cmd);
        });
    }
    fn flow(&mut self, k: &mut Rect, n: usize, width: impl Fn(&Self, usize) -> f32, draw: impl Fn(&mut Self, usize, Rect)) {
        const H: f32 = 30.0;
        let mut line = self.row(k, H);
        for i in 0..n {
            let w = width(self, i);
            if w > line.w && line.x > k.x {
                line = self.row(k, H);
            }
            let r = line.cut_left(w);
            line.cut_left(GAP);
            draw(self, i, r);
        }
    }
    /// Elemento de una lista que se puede quitar (también con Supr).
    #[allow(clippy::too_many_arguments)]
    pub fn item(&mut self, k: &mut Rect, id: Id, icon: Icon, image: Option<&Arc<Pixels>>, text: &str, sub: &str, remove: Cmd) {
        let r = self.row(k, 36.0);
        let del = Rect::new(r.right() - 33.0, r.y + 4.0, 28.0, 28.0);
        self.icon_button(id, del, Icon::Close, 12.0, self.p.text3, remove.clone());
        self.removable(id, remove);
        self.tip(id, del, "Quitar");
        if self.unseen(r) {
            return;
        }
        self.c.fill_round(r, 11.0, self.p.fill);
        let mut q = r.inset_xy(11.0, 0.0);
        q.cut_right(28.0);
        let i = q.cut_left(18.0);
        match image {
            Some(p) => self.c.image(p, i.centered(18.0, 18.0), 4.0),
            None => self.c.icon(icon, i.centered(16.0, 16.0), self.p.text2),
        }
        q.cut_left(9.0);
        let t = self.t(12.5, self.p.text);
        let w = self.c.measure(text, q.w, &t).0;
        self.c.text(text, q.cut_left(w + 1.0), &t);
        q.cut_left(8.0);
        self.c.text(sub, q, &self.t(11.0, self.p.text3));
    }
    /// Lista lateral de apartados.
    pub fn side_list(&mut self, r: Rect, name: &str, list: Vec<(Icon, &str, bool, Cmd)>) {
        const H: f32 = 34.0;
        let p = self.p;
        let at = list.iter().position(|l| l.2).unwrap_or(0) as f32;
        let at = self.ui.anim(id(name, 99), at, 0.26);
        self.c.fill_round(Rect::new(r.x, r.y + at * (H + 3.0), r.w, H), 11.0, p.fill2.alpha(0.95));
        for (i, ((icon, label, on, cmd), b)) in list.into_iter().zip((0..).map(|i| Rect::new(r.x, r.y + i as f32 * (H + 3.0), r.w, H))).enumerate() {
            let key = id(name, i as u64);
            let h = self.heat(key);
            let v = self.ui.anim(key ^ 0x71, on as u32 as f32, 0.2);
            self.c.fill_round(b, 11.0, p.fill2.alpha(0.5 * h * (1.0 - v)));
            let mut q = b.inset_xy(10.0, 0.0);
            self.c.icon(icon, q.cut_left(17.0).centered(17.0, 17.0), p.text2.mix(p.text, h).mix(p.accent, v));
            q.cut_left(8.0);
            self.c.text(label, q, &self.t(12.5, p.text2.mix(p.text, h.max(v))).weight(if on { Weight::Semibold } else { Weight::Medium }));
            self.focus_ring(key, b.inset(2.0), 9.0);
            self.button_hit(key, b, cmd);
        }
    }
    /// Combinación de teclas con aspecto de tecla. `live`: esperando que se pulse.
    pub fn shortcut(&mut self, k: &mut Rect, which: Shortcut, title: &str, sub: (&str, Color)) {
        let key = id("atajo", which as u64);
        let live = self.ui.learning == Some(which);
        let at = Rect { h: ROW, ..*k };
        let Some((mut q, h)) = self.pressable(k, key, Cmd::Learn(which)) else { return };
        let p = self.p;
        self.focus_ring(key, at.inset(2.5), RADIUS - 2.5);
        let chord = self.s.config.shortcuts.get(which);
        let text = if live { "Pulsa las teclas…".to_owned() } else { chord.map_or("Sin atajo".into(), |c| c.label()) };
        let t = self.t(12.0, if live { p.accent } else if chord.is_some() { p.text } else { p.text3.mix(p.text2, h) }).weight(Weight::Semibold).center();
        let w = self.c.measure(&text, 220.0, &t).0 + 20.0;
        let b = q.cut_right(w).offset(5.0, 0.0).centered(w, 26.0);
        self.c.fill_round(b, 8.0, if live { p.accent.alpha(0.14) } else { p.fill2.alpha(0.9) });
        if live {
            self.c.stroke_round(b.inset(0.5), 7.5, 1.0, p.accent.alpha(0.7));
        }
        self.c.text(&text, b, &t);
        q.cut_right(6.0);
        self.labels(q, title, sub.0, sub.1);
    }
    /// Dónde dibujar un elemento ordenable cuyo lugar es `slot`: la mano lleva el que se arrastra y los demás le hacen
    /// sitio. La zona de clic (`Kind::Sort`) va en `slot`.
    pub fn slide_into(&mut self, list: SortList, key: Id, slot: Rect) -> Rect {
        let moving = self.ui.sorting.filter(|s| s.list == list);
        let place = key ^ 0x50;
        match moving {
            Some(s) if s.id == key => {
                let r = Rect { x: s.x - s.grip, ..slot };
                self.ui.follow(place, r.x, false);
                let lift = r.inset(-1.0);
                self.c.shadow(lift.offset(0.0, 2.0), 11.0, 8.0, Color::BLACK.alpha(0.30));
                self.c.fill_round(lift, 12.0, self.p.bg2.mix(self.p.text, 0.12));
                r
            }
            _ => Rect { x: self.ui.follow(place, slot.x, moving.is_some()), ..slot },
        }
    }
}

/// Posición del texto (en caracteres) más cercana a `x`.
fn caret_at(c: &Canvas, field: &Field, inner: Rect, x: f32) -> usize {
    let t = Text::new(13.0, Color::WHITE);
    let mark = c.measure("|", 100.0, &t).0;
    let target = x - inner.x + field.scroll;
    let mut last = 0.0;
    for n in 1..=field.len() {
        let w = c.measure(&(field.prefix(n) + "|"), f32::INFINITY, &t).0 - mark;
        if target < (last + w) / 2.0 {
            return n - 1;
        }
        last = w;
    }
    field.len()
}

const BLINK: f64 = 0.53;
/// (se ve, segundos hasta el próximo cambio)
pub fn caret_phase(t: f64, typed_at: f64) -> (bool, f32) {
    let q = ((t - typed_at).max(0.0) / BLINK).floor();
    ((q as u64).is_multiple_of(2), ((q + 1.0) * BLINK - (t - typed_at).max(0.0)) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ids_distintos() {
        assert_ne!(id("fila", 1), id("fila", 2));
        assert_ne!(id("fila", 1), id("filb", 1));
    }
    #[test]
    fn gana_la_zona_de_encima() {
        let mut u = Ui::default();
        u.hits.push(Hit { id: 1, rect: Rect::new(0.0, 0.0, 100.0, 100.0), kind: Kind::Button(Cmd::Go(View::Home)) });
        u.hits.push(Hit { id: 2, rect: Rect::new(10.0, 10.0, 20.0, 20.0), kind: Kind::Button(Cmd::Go(View::Home)) });
        assert_eq!((u.at(15.0, 15.0).map(|h| h.id), u.at(50.0, 50.0).map(|h| h.id), u.at(500.0, 0.0).map(|h| h.id)), (Some(2), Some(1), None));
    }
    #[test]
    fn animacion_por_control() {
        let mut u = Ui::default();
        u.begin();
        assert_eq!(u.anim(7, 0.0, 0.2), 0.0);
        u.begin();
        assert_eq!(u.anim(7, 1.0, 0.2), 0.0);
        assert!(u.moving());
        for _ in 0..200 {
            u.step(1.0 / 60.0);
        }
        assert!(!u.moving());
        assert_eq!(u.anim(7, 1.0, 0.2), 1.0);
        // Lo que deja de dibujarse se olvida.
        for _ in 0..3 {
            u.begin();
            u.end();
        }
        assert_eq!(u.anim(7, 0.0, 0.2), 0.0);
    }
    #[test]
    fn deslizadores_de_ajustes() {
        let mut c = Config::default();
        for (k, f, shown) in [(Knob::Size, 0.0, "80 %"), (Knob::Size, 1.0, "130 %"), (Knob::RestOpacity, 0.5, "65 %"), (Knob::OpenDelay, 0.0, "Al instante"), (Knob::OpenDelay, 0.26, "0.20 s")] {
            k.set(&mut c, f);
            assert_eq!(k.label(k.get(&c)), shown);
            // Un paso con el teclado siempre cambia algo.
            let from = k.get(&c);
            k.set(&mut c, from + if f > 0.5 { -k.step() } else { k.step() });
            assert_ne!(k.get(&c), from);
        }
        assert_eq!(c.open_delay, 250);
    }
    #[test]
    fn parpadeo() {
        assert!(caret_phase(10.0, 10.0).0 && !caret_phase(10.6, 10.0).0);
        assert!(caret_phase(10.6, 10.0).1 > 0.0);
    }
}
