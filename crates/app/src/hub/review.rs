//! Revisión: qué funciona, qué no y por qué, con el botón que lo arregla. Sin nombres de redes, calendarios ni personas.
//! También los interruptores de esta parte en Ajustes → Módulos.
use super::{state::Area, HubCmd, HubOut};
use crate::{app::Do, state::{Meter, State}, state_b::Module, ui::{id, Cmd, Cx, Look}, views::{settings::{flag, Section}, View}};
use islet_core::Config;
use islet_gfx::{Icon, Rect, Weight};
use islet_live::notifications::Access;
use islet_look::{Blocked, Material};
use islet_plan::SourceStatus;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verdict {
    /// Está encendido y falla.
    Bad,
    /// Apagado, o le falta algo del usuario.
    Off,
    Good,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub verdict: Verdict,
    pub icon: Icon,
    pub name: &'static str,
    pub why: String,
    pub fix: Option<(&'static str, Cmd)>,
}

/// Lo que falla va primero y lo que está bien al final.
pub fn checks(s: &State) -> Vec<Check> {
    use Verdict::*;
    let (h, c) = (&s.hub, &s.config);
    let mut v = Vec::new();
    let mut add = |icon, name, verdict, why: &str, fix: Option<(&'static str, Cmd)>| v.push(Check { verdict, icon, name, why: why.into(), fix });
    let set = |f: fn(&mut Config)| {
        let mut c = c.clone();
        f(&mut c);
        Cmd::from(islet_core::Action::SetConfig(Box::new(c)))
    };
    let trouble = |a: Area| h.trouble.get(&a).map(String::as_str);
    let net = || Some(("Permitir", set(|c| c.offline = false)));

    if c.offline {
        add(Icon::Globe, "Navegador", Off, "«Sin internet» está encendido", net());
        add(Icon::Cloud, "Clima", Off, "«Sin internet» está encendido", net());
    } else {
        match s.extra.pc {
            Some(p) if !p.web => add(Icon::Globe, "Navegador", Bad, "Falta WebView2 de Microsoft. Es gratis: microsoft.com/edge/webview2", Some(("Abrir", Cmd::Extra(Do::OpenLink(WEBVIEW.into()))))),
            _ => add(Icon::Globe, "Navegador", Good, "Se conecta solo cuando lo abres", None),
        }
        match (&c.place, &s.sky.error) {
            (None, _) => add(Icon::Cloud, "Clima", Off, "Falta elegir una ciudad", Some(("Elegir", Cmd::EditCity(true)))),
            (_, Some(e)) => add(Icon::Cloud, "Clima", Bad, &e.to_string(), Some(("Reintentar", Cmd::RefreshWeather))),
            _ => add(Icon::Cloud, "Clima", Good, "Al día", None),
        }
    }
    let sources = &h.calendar.sources;
    let calendars = ("Ver", Cmd::from(HubCmd::AddCalendar(true)));
    match sources.iter().filter(|c| matches!(c.status, SourceStatus::Failed(_))).count() {
        _ if sources.is_empty() => add(Icon::Calendar, "Calendario", Off, "No has añadido ninguno", Some(("Añadir", calendars.1))),
        _ if c.offline && sources.iter().any(|c| !c.is_file) => add(Icon::Calendar, "Calendario", Off, "«Sin internet» está encendido: los de enlace no se actualizan", net()),
        0 => add(Icon::Calendar, "Calendario", Good, "Todos se leyeron", None),
        n => add(Icon::Calendar, "Calendario", Bad, &format!("{n} de {} no se pudieron leer", sources.len()), Some(calendars)),
    }
    match (c.notifications, s.notes.access) {
        (false, _) => add(Icon::Bell, "Notificaciones", Off, "Están apagadas", Some(("Encender", set(|c| c.notifications = true)))),
        (_, Some(Access::Allowed)) => add(Icon::Bell, "Notificaciones", Good, "Windows deja leerlas", None),
        (_, Some(Access::Denied)) => add(Icon::Bell, "Notificaciones", Bad, "Windows no deja leerlas: se permite en su Configuración", Some(("Abrir", Cmd::AccessSettings))),
        _ => add(Icon::Bell, "Notificaciones", Bad, "Falta que des permiso en Windows", Some(("Dar permiso", Cmd::AskAccess))),
    }
    match s.busy_keys.len() {
        0 => add(Icon::Keyboard, "Atajos", Good, "Ninguno choca con otro programa", None),
        n => add(Icon::Keyboard, "Atajos", Bad, &if n == 1 { "Uno ya lo usa otro programa".into() } else { format!("{n} ya los usa otro programa") }, Some(("Cambiar", Cmd::Section(Section::Keys)))),
    }
    if s.audio.outputs.is_empty() {
        add(Icon::Speaker, "Sonido", Bad, "Windows no encuentra ninguna salida de audio", None);
    } else {
        add(Icon::Speaker, "Sonido", Good, if s.audio.mic_present { "Salida y micrófono listos" } else { "Hay salida; esta PC no tiene micrófono" }, None);
    }
    match (trouble(Area::Radios), &h.radios) {
        (Some(m), _) => add(Icon::Wifi, "Wi-Fi y Bluetooth", Bad, m, Some(("Abrir", HubOut::RadioSettings.into()))),
        (_, None) => add(Icon::Wifi, "Wi-Fi y Bluetooth", Good, "Preguntando a Windows…", None),
        (_, Some(r)) => {
            let why = match (r.wifi.is_some(), r.bluetooth.is_some()) {
                (true, true) => "Se pueden encender y apagar desde Control",
                (true, _) => "Hay Wi-Fi; esta PC no tiene Bluetooth",
                (_, true) => "Hay Bluetooth; esta PC no tiene Wi-Fi",
                _ => "Esta PC no tiene ninguno",
            };
            add(Icon::Wifi, "Wi-Fi y Bluetooth", if r.wifi.is_some() || r.bluetooth.is_some() { Good } else { Off }, why, None);
        }
    }
    match (trouble(Area::Vpn), &h.vpns) {
        (Some(m), _) => add(Icon::Key, "VPN", Bad, m, Some(("Abrir", HubOut::VpnSettings.into()))),
        (_, Some(v)) if v.is_empty() => add(Icon::Key, "VPN", Off, "No hay ninguna en Windows", Some(("Añadir", HubOut::VpnSettings.into()))),
        (_, v) => add(Icon::Key, "VPN", Good, if v.is_some() { "Lista para conectarse" } else { "Preguntando a Windows…" }, None),
    }
    let scan = (!h.scanned).then(|| ("Buscar", Cmd::from(HubOut::ScanScreens)));
    match (trouble(Area::Screens), &h.screens) {
        (Some(m), _) => add(Icon::Sun, "Brillo", Bad, m, scan),
        (_, Some(v)) if v.is_empty() => add(Icon::Sun, "Brillo", Off, if h.scanned { "Ningún monitor deja cambiarlo desde la PC" } else { "Falta preguntar a los monitores; alguno puede parpadear" }, scan),
        (_, v) => add(Icon::Sun, "Brillo", Good, if v.is_some() { "Se puede cambiar desde Control" } else { "Buscando pantallas…" }, None),
    }
    match (trouble(Area::Quiet), &h.quiet) {
        (Some(m), _) => add(Icon::Moon, "No molestar", Bad, m, None),
        (_, None) => add(Icon::Moon, "No molestar", Bad, "Windows no dice cómo está", None),
        (_, Some(q)) => add(Icon::Moon, "No molestar", Good, if q.active && !q.ours { "Lo encendiste en Windows: Islet no lo toca" } else { "Se puede poner desde Control" }, None),
    }
    match (trouble(Area::Desktop), h.clean) {
        (Some(m), _) => add(Icon::Desktop, "Escritorio limpio", Bad, m, None),
        (_, on) => add(Icon::Desktop, "Escritorio limpio", if on.is_some() { Good } else { Bad }, if h.icons_off { "Ya ocultas los iconos desde Windows: no hace falta" } else if on.is_some() { "Los iconos vuelven al cerrar Islet" } else { "Windows no dice cómo está el escritorio" }, None),
    }
    if let Some(m) = trouble(Area::Plan) {
        add(Icon::Note, "Notas y alarmas", Bad, m, None);
    } else {
        add(Icon::Note, "Notas y alarmas", if h.pomodoro.is_some() { Good } else { Bad }, if h.pomodoro.is_some() { "Se guardan en esta PC" } else { "No pudieron arrancar. Cierra Islet y vuelve a abrirlo" }, None);
    }
    if let Some(m) = trouble(Area::Launcher) {
        add(Icon::Search, "Barra de comandos", Bad, m, None);
    }
    if c.clipboard_history {
        add(Icon::Clipboard, "Portapapeles", Good, "El historial vive solo en memoria", None);
    } else {
        add(Icon::Clipboard, "Portapapeles", Off, "El historial está apagado", Some(("Encender", set(|c| c.clipboard_history = true))));
    }
    if s.capture_refused {
        add(Icon::Shield, "Ocultar en capturas", Bad, "Windows no lo permitió en esta PC", None);
    }
    tools(s, &mut add);
    match s.fps.meter {
        Meter::Running => add(Icon::Gamepad, "FPS en juegos", Good, "Midiendo", None),
        Meter::Declined | Meter::Failed(_) => add(Icon::Gamepad, "FPS en juegos", Bad, "No se pudo medir: falta el permiso de administrador", Some(("Ver", Cmd::Go(View::Stats)))),
        _ => add(Icon::Gamepad, "FPS en juegos", Off, "Se encienden en Sistema", Some(("Ver", Cmd::Go(View::Stats)))),
    }
    let own = s.looks.worn(&c.style).filter(|o| o.theme.material != Material::Solid);
    match (own, s.looks.blocked) {
        (None, _) => {}
        (_, None) => add(Icon::Palette, "Vidrio del tema", Good, "Se ve con la isla abierta", None),
        // Que se apague para ahorrar o porque así está Windows no es una avería.
        (_, Some(b)) => add(Icon::Palette, "Vidrio del tema", if b == Blocked::Unsupported { Bad } else { Off }, b.text(), Some(("Cambiar", Cmd::Section(Section::Look)))),
    }
    let widgets = ("Ver", Cmd::Go(View::Widgets));
    match (&s.desk.failed, s.desk.placed.len()) {
        (Some(m), _) => add(Icon::Grid, "Widgets", Bad, m, Some(widgets)),
        (_, 0) => add(Icon::Grid, "Widgets", Off, "No has puesto ninguno en el escritorio", Some(("Elegir", widgets.1))),
        _ if !c.style.widgets => add(Icon::Grid, "Widgets", Off, "En pausa: no se ven ni gastan nada", Some(("Reanudar", set(|c| c.style.widgets = true)))),
        _ => add(Icon::Grid, "Widgets", Good, "En tu escritorio, detrás de las ventanas", None),
    }
    v.sort_by_key(|c| c.verdict);
    v
}

type Add<'a> = dyn FnMut(Icon, &'static str, Verdict, &str, Option<(&'static str, Cmd)>) + 'a;
const WEBVIEW: &str = "https://www.microsoft.com/edge/webview2/";

/// Captura, video, voz y lo que se enciende para usar internet.
fn tools(s: &State, add: &mut Add) {
    use Verdict::*;
    let (x, t) = (&s.extra, &s.config.tools);
    let modules = |label| Some((label, Cmd::Section(Section::Modules)));
    let capture = || Some(("Ver", Cmd::Go(View::Capture)));
    match (&x.trouble, x.pc) {
        (Some(m), _) => add(Icon::Snip, "Captura y video", Bad, m, capture()),
        (_, Some(p)) if !p.encoder => add(Icon::Snip, "Captura y video", Bad, "Capturar sí; para grabar falta el «Paquete de características multimedia» de Windows", None),
        (_, None) => add(Icon::Snip, "Captura y video", Good, "Preguntando a Windows…", None),
        _ => add(Icon::Snip, "Captura y video", Good, "Listos; todo se hace en esta PC", None),
    }
    match (x.pc, x.languages.is_empty()) {
        (Some(_), true) => add(Icon::Text, "Leer texto de la pantalla", Bad, "Windows no tiene ningún idioma para leer: se añade en su Configuración, en Idioma", None),
        _ => add(Icon::Text, "Leer texto de la pantalla", Good, "Lo lee Windows, sin internet", None),
    }
    match (t.voice, x.pc) {
        (false, _) => add(Icon::Voice, "Órdenes de voz", Off, "Están apagadas", modules("Ver")),
        (_, Some(p)) if !p.voice => add(Icon::Voice, "Órdenes de voz", Bad, "Falta la voz en español de Windows: Configuración > Hora e idioma > Voz", modules("Ver")),
        _ if !s.audio.mic_present => add(Icon::Voice, "Órdenes de voz", Bad, "Esta PC no tiene micrófono", modules("Ver")),
        _ => add(Icon::Voice, "Órdenes de voz", Good, "El micrófono se abre solo mientras lo mantienes pulsado", None),
    }
    let on = Module::ALL.into_iter().filter(|m| !matches!(m, Module::Voice | Module::Browsers) && m.on(t)).count();
    match (on, &x.sky_error) {
        (0, _) => add(Icon::Globe, "Funciones con internet", Off, "Apagadas: letra, radio, traducción, chats y clima ampliado", modules("Ver")),
        _ if s.config.offline => add(Icon::Globe, "Funciones con internet", Off, "«Sin internet» está encendido", modules("Ver")),
        (_, Some(e)) if t.sky => add(Icon::Globe, "Funciones con internet", Bad, &format!("Clima ampliado: {}", e.message()), Some(("Ver", Cmd::Go(View::Weather)))),
        (n, _) => add(Icon::Globe, "Funciones con internet", Good, &format!("{} de 5; cada una se conecta solo al usarla", crate::fmt::count(n, "encendida", "encendidas")), None),
    }
}

pub fn draw(cx: &mut Cx, k: &mut Rect) {
    let p = cx.p;
    let list = checks(cx.s);
    let bad = list.iter().filter(|c| c.verdict == Verdict::Bad).count();
    let mut head = cx.row(k, 34.0);
    let (icon, c, text) = match bad {
        0 => (Icon::Check, p.good, "Todo lo que está encendido funciona".to_owned()),
        n => (Icon::Flag, p.warn, format!("{} por arreglar", crate::fmt::count(n, "cosa", "cosas"))),
    };
    cx.c.icon(icon, head.cut_left(22.0).centered(17.0, 17.0), c);
    head.cut_left(8.0);
    cx.c.text(&text, head, &cx.t(13.5, p.text).weight(Weight::Semibold));
    for (i, c) in list.into_iter().enumerate() {
        let color = match c.verdict {
            Verdict::Good => p.good,
            Verdict::Bad => p.warn,
            Verdict::Off => p.text3,
        };
        let t = cx.t(11.0, if c.verdict == Verdict::Bad { p.warn } else { p.text2 }).lines(2).top();
        let button = c.fix.as_ref().map_or(0.0, |f| cx.button_width(f.0, None));
        // Lo que explica un fallo se lee entero.
        let h = cx.c.measure(&c.why, k.w - 70.0 - button, &t).1.max(14.0);
        let r = cx.row(k, h + 28.0);
        cx.card(r);
        let mut q = r.inset_xy(13.0, 0.0);
        if let Some((label, cmd)) = c.fix {
            cx.button(id("arreglar", i as u64), q.cut_right(button).offset(5.0, 0.0).centered(button, 28.0), label, None, if c.verdict == Verdict::Bad { Look::Primary } else { Look::Soft }, cmd);
            q.cut_right(8.0);
        }
        if cx.unseen(r) {
            continue;
        }
        cx.c.icon(c.icon, q.cut_left(17.0), p.text2);
        q.cut_left(10.0);
        let dot = q.cut_right(8.0);
        cx.c.circle(dot.center(), 3.2, color);
        q.cut_right(8.0);
        let mut two = q.centered(q.w, h + 17.0);
        cx.c.text(c.name, two.cut_top(17.0), &cx.t(12.5, p.text).weight(Weight::Medium));
        cx.c.text(&c.why, two, &t);
    }
    cx.note(k, "Esta página no se envía a ningún lado ni muestra nombres tuyos.");
}

/// Interruptores de lo que esta parte vigila y avisa.
pub fn modules(cx: &mut Cx, k: &mut Rect) {
    cx.title(k, "Avisos breves en la isla");
    flag(cx, k, "Volumen y brillo", "", |c| &mut c.modules.levels);
    flag(cx, k, "Bloq Mayús", "", |c| &mut c.modules.caps_lock);
    flag(cx, k, "Idioma del teclado", "", |c| &mut c.modules.layout);
    flag(cx, k, "Batería de tus dispositivos", "Al bajar de 20 % y de 10 %", |c| &mut c.modules.devices);
    cx.title(k, "Lo que pasa en la PC");
    flag(cx, k, "Descargas", "Mira la carpeta Descargas: nombre, tamaño y velocidad", |c| &mut c.modules.downloads);
    flag(cx, k, "Trabajos largos", "Programas que ponen un porcentaje en su título", |c| &mut c.modules.jobs);
    flag(cx, k, "Cámara y micrófono", "Un punto y el programa que los usa. Nunca se abren", |c| &mut c.modules.privacy);
    flag(cx, k, "Llamada de Discord", "Cuánto dura; un clic la trae al frente", |c| &mut c.modules.calls);
    cx.note(k, "Todo se mira en esta PC. No se guarda ni sale de ella.");
}

#[cfg(test)]
mod tests {
    use super::*;
    fn find(s: &State, name: &str) -> Check {
        checks(s).into_iter().find(|c| c.name == name).unwrap()
    }
    #[test]
    fn lo_que_falla_primero_y_con_arreglo() {
        let (mut s, now) = crate::demo::state();
        s.hub = crate::hub::demo::hub(now.secs());
        assert!(checks(&s).iter().all(|c| c.verdict != Verdict::Bad), "{:?}", checks(&s));
        s.notes.access = Some(Access::Denied);
        s.busy_keys = vec![islet_core::Shortcut::Open];
        s.hub.trouble.insert(Area::Radios, "Windows no dejó cambiarlo".into());
        let v = checks(&s);
        assert!(v[..3].iter().all(|c| c.verdict == Verdict::Bad && c.fix.is_some()) && v[3].verdict != Verdict::Bad);
        assert!(v.windows(2).all(|w| w[0].verdict <= w[1].verdict));
        s.config.offline = true;
        let c = find(&s, "Clima");
        assert_eq!(c.verdict, Verdict::Off);
        assert!(matches!(c.fix, Some((_, Cmd::Act(islet_core::Action::SetConfig(c)))) if !c.offline));
    }
    #[test]
    fn dice_lo_que_le_falta_a_windows() {
        let (mut s, _) = crate::demo::state();
        crate::demo_b::equip(&mut s);
        let v = |s: &State, name: &str| find(s, name).verdict;
        assert_eq!((v(&s, "Órdenes de voz"), v(&s, "Funciones con internet"), v(&s, "Captura y video"), v(&s, "Leer texto de la pantalla")), (Verdict::Off, Verdict::Off, Verdict::Good, Verdict::Good));
        (s.config.tools.voice, s.config.tools.radio) = (true, true);
        assert_eq!((v(&s, "Órdenes de voz"), v(&s, "Funciones con internet")), (Verdict::Good, Verdict::Good));
        s.extra.pc = Some(crate::state_b::Pc { voice: false, encoder: false, web: false });
        s.extra.languages.clear();
        for name in ["Órdenes de voz", "Captura y video", "Leer texto de la pantalla", "Navegador"] {
            assert_eq!(v(&s, name), Verdict::Bad, "{name}");
        }
        // Apagada la voz, que falte su motor no es una avería; sin internet, el navegador tampoco.
        (s.config.tools.voice, s.config.offline) = (false, true);
        assert_eq!((v(&s, "Órdenes de voz"), v(&s, "Navegador")), (Verdict::Off, Verdict::Off));
    }
    #[test]
    fn sin_datos_personales() {
        let (mut s, now) = crate::demo::state();
        s.hub = crate::hub::demo::hub(now.secs());
        let all = format!("{:?}", checks(&s).iter().map(|c| (c.name, &c.why)).collect::<Vec<_>>());
        let network = s.hub.radios.as_ref().and_then(|r| r.network.clone()).unwrap();
        let mut names = vec![network];
        names.extend(s.hub.calendar.sources.iter().map(|c| c.name.clone()));
        names.extend(s.hub.vpns.iter().flatten().map(|v| v.name.clone()));
        names.extend(s.hub.devices.iter().map(|v| v.name.clone()));
        assert!(names.iter().all(|n| !all.contains(n.as_str())), "{all}");
    }
}
