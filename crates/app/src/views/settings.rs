//! Ajustes, en apartados con lista lateral. Las filas son las de `ui.rs`.
use crate::{app::shortcut_name, os::Choose, state_b::Module, state::{file_name, State}, ui::{id, Cmd, Cx, FieldId, Knob, Look}, views::{consent, home, welcome, View}};
use islet_core::{config::{Corner, BAR_MAX, FAVORITES_MAX}, Action, Config, Quick, Shortcut, Units};
use islet_gfx::{Icon, Rect};
use islet_web::SearchEngine;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    General,
    Look,
    Island,
    Keys,
    Privacy,
    Modules,
    Review,
}
impl Section {
    pub const ALL: [Section; 7] = [Section::General, Section::Look, Section::Island, Section::Keys, Section::Privacy, Section::Modules, Section::Review];
    fn page(self) -> (Icon, &'static str, fn(&mut Cx, &mut Rect)) {
        match self {
            Section::General => (Icon::Settings, "General", general),
            Section::Look => (Icon::Palette, "Apariencia", look),
            Section::Island => (Icon::Island, "Isla", island),
            Section::Keys => (Icon::Keyboard, "Atajos", keys),
            Section::Privacy => (Icon::Shield, "Privacidad", privacy),
            Section::Modules => (Icon::Grid, "Módulos", modules),
            Section::Review => (Icon::Check, "Revisión", crate::hub::review::draw),
        }
    }
}

const SIDE: f32 = 128.0;

pub fn height(_: &State) -> f32 {
    320.0
}

pub fn draw(cx: &mut Cx, mut r: Rect) {
    let now = cx.ui.section;
    let mut side = r.cut_left(SIDE);
    r.cut_left(14.0);
    let p = cx.p;
    cx.c.text(concat!("Islet ", env!("CARGO_PKG_VERSION")), side.cut_bottom(18.0).offset(10.0, 0.0), &cx.t(11.0, p.text3));
    let list = Section::ALL.map(|s| (s.page().0, s.page().1, s == now, Cmd::Section(s)));
    cx.side_list(side, "apartado", list.into());
    cx.stack(id("ajustes", now as u64), r, |cx, k| (now.page().2)(cx, k));
}

type Change = fn(&mut Config);
/// Interruptor de un campo de la configuración.
pub fn flag(cx: &mut Cx, k: &mut Rect, title: &str, sub: &str, get: fn(&mut Config) -> &mut bool) {
    let mut c = cx.s.config.clone();
    let on = *get(&mut c);
    *get(&mut c) = !on;
    cx.switch(k, id(title, 0), title, sub, on, Cmd::Act(Action::SetConfig(Box::new(c))));
}

fn general(cx: &mut Cx, k: &mut Rect) {
    let c = &cx.s.config;
    let auto = cx.ui.autostart;
    flag(cx, k, "Abrir al pasar el puntero", if c.open_on_hover { "Apagado, se abre con un clic" } else { "Ahora se abre con un clic" }, |c| &mut c.open_on_hover);
    if c.open_on_hover {
        cx.knob(k, "Espera antes de abrirse", "", Knob::OpenDelay);
    }
    cx.switch(k, id("inicia", 0), "Iniciar con Windows", "", auto, Cmd::Autostart(!auto));
    flag(cx, k, "Reloj de 24 horas", "", |c| &mut c.clock_24h);
    let unit = |cx: &Cx, u| (cx.s.config.units == u, cx.set(|c| c.units = u));
    let (a, b) = (unit(cx, Units::Celsius), unit(cx, Units::Fahrenheit));
    cx.choice(k, "unidades", "Temperatura", "", 120.0, vec![("°C", a.0, a.1), ("°F", b.0, b.1)]);
    let city = c.place.as_ref().map_or("Apagado: falta elegir ciudad".into(), |p| p.label());
    cx.link(k, id("ciudad-clima", 0), "Clima", &city, if c.place.is_some() { "Cambiar" } else { "Elegir" }, Cmd::EditCity(true));
    let engine = SearchEngine::from_id(&c.search_engine);
    let list = SearchEngine::ALL.into_iter().map(|e| (e.name(), e == engine, cx.set(|c| c.search_engine = e.id().to_owned()))).collect();
    cx.choice(k, "buscador", "Buscador", "", 268.0, list);
    cx.buttons(k, "general", vec![("Carpeta de datos", Some(Icon::Folder), Look::Ghost, Cmd::Act(Action::OpenConfigFolder)), ("Salir de Islet", Some(Icon::Power), Look::Ghost, Cmd::Act(Action::Quit))]);
    cx.note(k, "Clima: Open-Meteo.com (CC BY 4.0). Calidad del aire: CAMS");
}

fn look(cx: &mut Cx, k: &mut Rect) {
    if cx.s.looks.edited().is_some() {
        return super::theme::editor(cx, k);
    }
    super::theme::gallery(cx, k);
    cx.title(k, "La isla");
    cx.knob(k, "Tamaño de la isla", "Compacta y abierta", Knob::Size);
    cx.knob(k, "Opacidad en reposo", "Con un aviso se ve entera", Knob::RestOpacity);
    flag(cx, k, "Sombra", "", |c| &mut c.shadow);
    cx.title(k, "En reposo muestra");
    let c = &cx.s.config;
    let list: [(&str, bool, Change); 5] = [
        ("Hora", c.rest_time, |c| c.rest_time ^= true),
        ("Segundos", c.clock_seconds, |c| c.clock_seconds ^= true),
        ("Fecha", c.rest_date, |c| c.rest_date ^= true),
        ("Clima", c.weather_in_clock, |c| c.weather_in_clock ^= true),
        ("Batería", c.rest_battery, |c| c.rest_battery ^= true),
    ];
    let list = list.map(|(name, on, f)| (name, None, on, cx.set(f)));
    cx.chips(k, "reposo", list.into());
    if c.weather_in_clock && c.place.is_none() {
        cx.note(k, "El clima aparece al elegir una ciudad en General.");
    }
    cx.title(k, "Compañía");
    super::theme::companion(cx, k);
}

fn island(cx: &mut Cx, k: &mut Rect) {
    let c = &cx.s.config;
    let moved = c.spot(&cx.s.screen).is_some();
    if moved {
        cx.link(k, id("centro", 0), "Está donde la dejaste", "Se recuerda en cada monitor", "Volver al centro", Cmd::Center);
    } else {
        cx.note(k, "Arrástrala cerrada para llevarla a otro sitio, lánzala hacia arriba para esconderla y jala uno de sus lados para ensancharla.");
    }
    flag(cx, k, "Fijar en su sitio", "Ni se arrastra ni cambia de ancho", |c| &mut c.locked);
    let notch = cx.set(|c| c.top_margin = if c.top_margin < 1.0 { 8.0 } else { 0.0 });
    cx.switch(k, id("muesca", 0), "Pegada al borde", "Arriba, como una muesca de la pantalla", c.top_margin < 1.0, notch);
    if c.extra_width > 0.0 {
        let back = cx.set(|c| c.extra_width = 0.0);
        cx.link(k, id("ancho", 0), "Ancho", &format!("{} px más de lo justo", c.extra_width.round()), "Restablecer", back);
    }
    flag(cx, k, "Seguir al ratón", "Se va al monitor donde estés", |c| &mut c.follow_mouse);
    flag(cx, k, "Ceder el paso", "Si el puntero la cruza deprisa, deja pasar el clic", |c| &mut c.give_way);
    flag(cx, k, "Ocultar en pantalla completa", "En juegos, videos y presentaciones", |c| &mut c.hide_in_fullscreen);

    cx.title(k, "Barra e Inicio");
    cx.link(k, id("iconos-barra", 0), "Iconos de la barra", &format!("{} de {BAR_MAX}. Se ordenan arrastrándolos", c.bar.len()), "Elegir", Cmd::Go(View::More));
    let list = Quick::ALL.into_iter().map(|q| {
        // Con el nombre de cuando no está activo: aquí se elige, no se usa.
        let (icon, name, ..) = home::quick(q, &State::default());
        let on = c.home_buttons.contains(&q);
        let set = cx.set(|c| if on { c.home_buttons.retain(|b| *b != q) } else { c.home_buttons.push(q) });
        (name, Some(icon), on, set)
    });
    let list = list.collect();
    cx.chips(k, "botones-inicio", list);
    cx.title(k, "Programas en Inicio");
    for f in &c.favorites {
        let remove = cx.set(|c| c.favorites.retain(|p| p != f));
        let image = cx.s.icons.get(f).and_then(Option::as_ref);
        cx.item(k, id("quitar-favorito", id(&f.to_string_lossy(), 0)), Icon::Open, image, &home::app_name(f), "", remove);
    }
    if c.favorites.len() < FAVORITES_MAX {
        cx.buttons(k, "favoritos", vec![("Añadir programa", Some(Icon::Plus), Look::Soft, Cmd::Choose(Choose::Favorite))]);
    }
}

fn keys(cx: &mut Cx, k: &mut Rect) {
    cx.note(k, "Funcionan desde cualquier programa. Haz clic en uno y pulsa la combinación; Supr lo quita y Esc lo deja como estaba.");
    for s in Shortcut::ALL {
        let p = cx.p;
        let refused = cx.ui.refused.as_ref().filter(|r| r.0 == s).map(|r| r.1.clone());
        let sub = if let Some(r) = &refused {
            (r.as_str(), p.warn)
        } else if cx.s.busy_keys.contains(&s) {
            ("Ocupado: ya lo usa otro programa", p.warn)
        } else if s == Shortcut::Voice && !cx.s.config.tools.voice {
            ("Enciende antes «Órdenes de voz» en Módulos", p.text3)
        } else {
            ("", p.text2)
        };
        cx.shortcut(k, s, shortcut_name(s), sub);
    }
}

fn privacy(cx: &mut Cx, k: &mut Rect) {
    let c = &cx.s.config;
    welcome::privacy(cx, k.cut_top(PRIVACY_H));
    k.cut_top(6.0);
    flag(cx, k, "Sin internet", if c.offline { "Ninguna conexión" } else { "Corta todo: clima, navegador, radio, calendarios…" }, |c| &mut c.offline);
    flag(cx, k, "Historial del portapapeles", "Solo en memoria", |c| &mut c.clipboard_history);
    flag(cx, k, "Leer avisos en la isla", if c.notifications_content { "Se ve el texto" } else { "Solo se ve qué programa avisa" }, |c| &mut c.notifications_content);
    let sub = if cx.s.capture_refused { "Windows no lo permitió en esta PC" } else { "Tú la ves; las grabaciones y capturas, no" };
    flag(cx, k, "Ocultar en capturas", sub, |c| &mut c.hide_in_capture);
    if c.hide_in_capture {
        cx.note(k, "Algunas grabadoras de tarjeta de video se niegan a grabar mientras haya una ventana así.");
        if !cx.s.desk.placed.is_empty() {
            cx.note(k, "Los widgets del escritorio sí salen en ellas.");
        }
    }
    cx.title(k, "Ocultarse ante estos programas");
    for a in &c.hide_apps {
        let remove = cx.set(|c| c.hide_apps.retain(|b| b != a));
        let path = std::path::Path::new(a);
        let whole = a.contains(['\\', '/']);
        let icon = if whole && path.extension().is_none() { Icon::Folder } else { Icon::Offline };
        cx.item(k, id("quitar-programa", id(a, 0)), icon, None, &if whole { file_name(path) } else { a.clone() }, if whole { a } else { "" }, remove);
    }
    cx.entry(k, FieldId::HideApp, Icon::Plus, "juego.exe, o una ruta", "Añadir");
    cx.buttons(k, "ocultarse", vec![
        ("El que está delante", None, Look::Soft, Cmd::HideFront),
        ("Programa…", None, Look::Soft, Cmd::Choose(Choose::HideApp)),
        ("Carpeta…", None, Look::Soft, Cmd::Choose(Choose::HideFolder)),
    ]);
    cx.title(k, "Barra de comandos");
    let key = id("olvidar-uso", 0);
    let (label, look) = if cx.ui.asking.is_some_and(|a| a.0 == key) { ("¿Olvidarlo?", Look::Danger) } else { ("Olvidar lo que más uso", Look::Soft) };
    let r = cx.row(k, 30.0);
    let w = cx.button_width("Olvidar lo que más uso", None);
    cx.button(key, Rect { w, ..r }, label, None, look, Cmd::Ask(key, Box::new(crate::hub::HubOut::ForgetUsage.into())));
    cx.note(k, "Recuerda qué programas eliges para ponerlos primero. Se guarda en esta PC; lo que escribes, no.");
}
/// Más angosta que en la bienvenida: los textos ocupan otro renglón.
const PRIVACY_H: f32 = 190.0;

fn modules(cx: &mut Cx, k: &mut Rect) {
    if let Some(m) = cx.s.extra.asking {
        return consent::ask(cx, k, m);
    }
    flag(cx, k, "Isla lista", "Se abre en lo que importa en ese momento", |c| &mut c.modules.ready);
    flag(cx, k, "Notificaciones", "Las de Windows, en la isla", |c| &mut c.notifications);
    consent::row(cx, k, Module::Voice);
    cx.title(k, "Se conectan a internet");
    for m in Module::ALL.into_iter().filter(|m| *m != Module::Voice) {
        if m == Module::Browsers && !cx.s.config.tools.lyrics {
            continue;
        }
        consent::row(cx, k, m);
        if m == Module::Browsers {
            flag(cx, k, "Letra con la isla cerrada", "El renglón que se canta, en vez del título", |c| &mut c.tools.lyrics_compact);
        }
    }
    crate::hub::review::modules(cx, k);
    cx.title(k, "Fuera de la isla");
    let corners = [("Izquierda", Corner::Left), ("Centro", Corner::Center), ("Derecha", Corner::Right)].map(|(l, v)| (l, cx.s.config.fps_corner == v, cx.set(|c| c.fps_corner = v)));
    cx.choice(k, "esquina", "FPS en el juego", "Se activan en Sistema", 216.0, corners.into());
    if !cx.s.desk.placed.is_empty() {
        flag(cx, k, "Widgets del escritorio", "Apagado no se pierden: vuelven donde estaban", |c| &mut c.style.widgets);
    }
    cx.link(k, id("widgets", 0), "Widgets", "Reloj, clima, música y más sobre tu escritorio", if cx.s.desk.placed.is_empty() { "Agregar" } else { "Editar" }, Cmd::Go(View::Widgets));
}
