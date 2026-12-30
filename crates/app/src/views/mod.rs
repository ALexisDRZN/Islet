//! Vistas abiertas. Cada una es una función del estado; para añadir otra basta una entrada en `View` y en `page`.
mod agents;
pub mod calendar;
mod capture;
mod chats;
mod clipboard;
pub mod clocks;
pub mod command;
mod consent;
mod control;
pub mod convert;
mod drop;
pub mod home;
pub mod media;
mod mixer;
mod more;
mod music_b;
mod notes;
mod notifications;
mod running;
pub mod settings;
mod shelf;
mod sound;
pub mod stats;
mod text_tools;
mod timers;
mod translate;
pub mod weather;
mod theme;
mod weather_b;
mod welcome;
mod widgets;

use crate::{state::State, ui::{Cmd, Cx, Look}};
use islet_core::{Config, Tab};
use islet_gfx::{Icon, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum View {
    #[default]
    Home,
    Media,
    Convert,
    Shelf,
    Clipboard,
    /// Su ventana es aparte: elegirla la abre o la oculta (`App::browse`).
    Web,
    Notifications,
    Stats,
    Timers,
    Weather,
    Sound,
    Agents,
    Control,
    Notes,
    Calendar,
    /// Lo que se escribe para abrir, calcular o hacer algo.
    Command,
    /// Los del escritorio.
    Widgets,
    /// Todas las secciones y el buscador.
    More,
    Settings,
    /// Mientras hay archivos suspendidos sobre la isla.
    Drop,
    /// La primera vez.
    Welcome,
    Capture,
    Translate,
    /// Cada chat es otra ventana; esta es la lista.
    Chats,
}
pub struct Page {
    pub icon: Icon,
    pub label: &'static str,
    /// Nombre en `--shot`.
    pub slug: &'static str,
    /// Alto del contenido, sin la barra de iconos.
    pub height: fn(&State) -> f32,
    pub draw: fn(&mut Cx, Rect),
}
/// Lo más alto que puede ser el contenido de una vista.
pub const MAX_BODY: f32 = 352.0;
/// Tope de las listas: con más, un vistazo se vuelve una página. Las que se leen usan `MAX_BODY`.
pub const LIST_BODY: f32 = 304.0;

/// Las que pueden tener icono en la barra, en su orden. Además van Inicio, "Más" y Ajustes.
///
/// "Más" las pone en este orden, cinco por fila: archivos, internet, el día y la PC.
pub const SECTIONS: &[View] = &[
    View::Media, View::Capture, View::Convert, View::Shelf, View::Clipboard,
    View::Web, View::Chats, View::Translate, View::Weather, View::Agents,
    View::Timers, View::Calendar, View::Notes, View::Notifications,
    View::Control, View::Sound, View::Stats, View::Widgets,
];

impl View {
    pub fn page(self) -> Page {
        let page = |icon, label, slug, height, draw| Page { icon, label, slug, height, draw };
        match self {
            View::Home => page(Icon::Home, "Inicio", "inicio", home::height, home::draw),
            View::Media => page(Icon::Music, "Música", "musica", music_b::height, music_b::draw),
            View::Convert => page(Icon::Convert, "Convertir", "convertir", convert::height, convert::draw),
            View::Shelf => page(Icon::Shelf, "Estante", "estante", shelf::height, shelf::draw),
            View::Clipboard => page(Icon::Clipboard, "Portapapeles", "portapapeles", clipboard::height, clipboard::draw),
            View::Web => page(Icon::Globe, "Navegador", "navegador", more::height, more::draw),
            View::Notifications => page(Icon::Bell, "Notificaciones", "notificaciones", notifications::height, notifications::draw),
            View::Stats => page(Icon::Chart, "Sistema", "sistema", stats::height, stats::draw),
            View::Timers => page(Icon::Timer, "Tiempo", "tiempo", timers::height, timers::draw),
            View::Weather => page(Icon::Cloud, "Clima", "clima", weather::height, weather::draw),
            View::Sound => page(Icon::Speaker, "Sonido", "sonido", sound::height, sound::draw),
            View::Agents => page(Icon::Agents, "Agentes", "agentes", agents::height, agents::draw),
            View::Control => page(Icon::Control, "Control", "control", control::height, control::draw),
            View::Notes => page(Icon::Note, "Notas", "notas", notes::height, notes::draw),
            View::Calendar => page(Icon::Calendar, "Calendario", "calendario", calendar::height, calendar::draw),
            View::Command => page(Icon::Terminal, "Comandos", "comandos", command::height, command::draw),
            View::Widgets => page(Icon::Grid, "Widgets", "widgets", widgets::height, widgets::draw),
            View::More => page(Icon::More, "Más", "mas", more::height, more::draw),
            View::Settings => page(Icon::Settings, "Ajustes", "ajustes", settings::height, settings::draw),
            View::Drop => page(Icon::ArrowDown, "Soltar", "soltar", drop::height, drop::draw),
            View::Welcome => page(Icon::Home, "Bienvenida", "bienvenida", welcome::height, welcome::draw),
            View::Capture => page(Icon::Snip, "Captura", "captura", capture::height, capture::draw),
            View::Translate => page(Icon::Translate, "Traducir", "traducir", translate::height, translate::draw),
            View::Chats => page(Icon::Chat, "Chats de IA", "chats", chats::height, chats::draw),
        }
    }
    /// Las que se pueden ver abiertas, en orden.
    pub fn all() -> impl Iterator<Item = View> {
        [View::Home].into_iter().chain(SECTIONS.iter().copied().filter(|v| *v != View::Web)).chain([View::Command, View::More, View::Settings, View::Drop, View::Welcome])
    }
    /// Solo para saber hacia qué lado se desliza el contenido.
    pub fn index(self) -> usize {
        View::all().position(|v| v == self).unwrap_or(0)
    }
    pub fn tab(self) -> Option<Tab> {
        Tab::ALL.into_iter().find(|t| View::from(*t) == self)
    }
    /// Las que recorren las flechas: lo que se ve en la barra, menos el navegador.
    pub fn step(self, by: isize, c: &Config) -> View {
        let v: Vec<View> = bar(c, self).into_iter().filter(|v| *v != View::Web).chain([View::More, View::Settings]).collect();
        let at = v.iter().position(|v| *v == self).unwrap_or(0) as isize;
        v[(at + by).rem_euclid(v.len() as isize) as usize]
    }
}
/// Los textos de privacidad, iguales en todas partes.
pub const PRIVACY: &str = "Islet no tiene servidores, cuentas ni rastreo. Tus archivos, capturas, notas, avisos, lo que copias y tu voz no salen de tu PC; un texto solo sale si pulsas Traducir. De fábrica solo se conectan el clima, al elegir ciudad, y el navegador.";
pub const PRIVACY_NET: &str = "El servicio del clima recibe la ciudad que escribes y las páginas que abres reciben tu visita, como en cualquier navegador. El motor, de Microsoft, le consulta si un sitio es riesgoso. Letras, radio, traducción, clima ampliado y chats de IA están apagados: cada uno dice qué envía antes de encenderse. Un calendario por enlace, si lo añades, se lee cada 15 minutos del servidor que lo publica.";

/// En lugar de lo que necesita la red mientras "Sin internet" está encendido.
fn no_internet(cx: &mut Cx, r: Rect, hint: &str) {
    let on = cx.set(|c| c.offline = false);
    cx.empty_with(r, Icon::Offline, "«Sin internet» está encendido", hint, vec![("Permitir internet", None, Look::Soft, on)]);
}
fn quiet_button(label: &str, cmd: Cmd) -> (&str, Option<Icon>, Look, Cmd) {
    (label, None, Look::Ghost, cmd)
}

/// Lo que muestra la barra a la izquierda: Inicio, lo elegido en su orden y, si no estaba, la sección abierta.
pub fn bar(c: &Config, now: View) -> Vec<View> {
    let mut v = vec![View::Home];
    v.extend(c.bar.iter().map(|t| View::from(*t)));
    if SECTIONS.contains(&now) && !v.contains(&now) {
        v.push(now);
    }
    v
}
impl From<Tab> for View {
    fn from(t: Tab) -> Self {
        match t {
            Tab::Home => View::Home,
            Tab::Media => View::Media,
            Tab::Convert => View::Convert,
            Tab::Shelf => View::Shelf,
            Tab::Clipboard => View::Clipboard,
            Tab::Web => View::Web,
            Tab::Notifications => View::Notifications,
            Tab::Stats => View::Stats,
            Tab::Timers => View::Timers,
            Tab::Weather => View::Weather,
            Tab::Sound => View::Sound,
            Tab::Agents => View::Agents,
            Tab::Control => View::Control,
            Tab::Notes => View::Notes,
            Tab::Calendar => View::Calendar,
            Tab::Widgets => View::Widgets,
            Tab::Settings => View::Settings,
            Tab::Capture => View::Capture,
            Tab::Translate => View::Translate,
            Tab::Chats => View::Chats,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn alto_maximo() {
        assert_eq!(MAX_BODY, crate::shell::MAX_BODY);
    }
    #[test]
    fn recorrido() {
        let c = Config::default();
        assert_eq!(View::Home.step(-1, &c), View::Settings);
        assert_eq!(View::Settings.step(1, &c), View::Home);
        assert_eq!(View::Media.step(1, &c), View::Convert);
        // El navegador es otra ventana: las flechas lo saltan.
        assert_eq!(View::Clipboard.step(1, &c), View::Notifications);
        // Una sección sin icono fijo aparece al final mientras está abierta.
        assert_eq!((View::Agents.step(-1, &c), View::Agents.step(1, &c)), (View::Stats, View::More));
        assert_eq!(bar(&c, View::Agents).len(), 9);
        assert_eq!(bar(&Config { bar: vec![Tab::Agents, Tab::Media], ..c.clone() }, View::Home), [View::Home, View::Agents, View::Media]);
        assert_eq!(bar(&Config { bar: Vec::new(), ..c }, View::More), [View::Home]);
    }
    #[test]
    fn cada_seccion_tiene_nombre_en_la_configuracion() {
        assert!(SECTIONS.iter().all(|v| v.tab().is_some_and(|t| View::from(t) == *v)));
        assert_eq!(SECTIONS.len() + 2, Tab::ALL.len());
    }
}
