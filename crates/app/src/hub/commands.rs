//! Las órdenes de la barra de comandos. Todas salen de `orders`: para sumar una basta otra línea ahí, con su nombre, su
//! icono, las palabras con las que también se la puede buscar y su `Action` (o cualquier `Cmd`).
use super::{state::Switch, HubCmd, HubOut, Press};
use crate::{app::Do, desk, state::State, state_b::Recording, style::seasons, theme, ui::{id, Cmd}, views::{View, SECTIONS}};
use islet_control::{PowerOrder, QUIET_SPANS};
use islet_core::{Action, Theme, Wear};
use islet_gfx::Icon;
use islet_online::chats::CHATS;
use islet_plan::Status;
use islet_watch::Command;
use std::borrow::Cow;

#[derive(Clone, Debug)]
pub struct Order {
    /// Estable: con él se recuerda cuál se eligió.
    pub id: Cow<'static, str>,
    pub name: String,
    pub icon: Icon,
    pub words: &'static [&'static str],
    pub cmd: Cmd,
}
impl Order {
    pub fn new(id: impl Into<Cow<'static, str>>, name: impl Into<String>, icon: Icon, words: &'static [&'static str], cmd: impl Into<Cmd>) -> Self {
        Self { id: id.into(), name: name.into(), icon, words, cmd: cmd.into() }
    }
    pub fn to_command(&self) -> Command {
        Command::new(&self.id, &self.name, self.words)
    }
}

/// Las disponibles ahora mismo, las más útiles primero.
pub fn orders(s: &State) -> Vec<Order> {
    let h = &s.hub;
    let mut v = vec![
        Order::new("nota", "Nota nueva", Icon::Note, &["apuntar", "escribir"], HubCmd::Write(None)),
        Order::new("region", "Capturar una región", Icon::Snip, &["recorte", "pantalla", "foto"], Action::Snip),
        Order::new("pantalla", "Capturar la pantalla completa", Icon::Screen, &["recorte", "monitor", "foto"], Cmd::Extra(Do::Screen)),
        Order::new("color", "Cuentagotas", Icon::Picker, &["color", "tomar color"], Action::PickColor),
        Order::new("texto", "Leer texto de la pantalla", Icon::Text, &["ocr", "copiar texto"], Action::ReadText),
        Order::new("codigo", "Leer un código QR", Icon::Qr, &["barras", "escanear"], Cmd::Extra(Do::ReadCode)),
        Order::new("convertir-archivos", "Convertir archivos", Icon::Convert, &["formato", "pdf", "imagen"], Cmd::PickFiles),
        if s.audio.muted {
            Order::new("mudo", "Quitar silencio", Icon::Speaker, &["volumen", "sonido", "mudo"], Action::ToggleMute)
        } else {
            Order::new("mudo", "Silenciar", Icon::SpeakerOff, &["volumen", "sonido", "mudo"], Action::ToggleMute)
        },
    ];
    v.extend(tools(s));
    if s.audio.mic_present {
        let (name, icon) = if s.audio.mic_muted { ("Activar micrófono", Icon::Mic) } else { ("Silenciar micrófono", Icon::MicOff) };
        v.push(Order::new("micro", name, icon, &["micro", "voz"], Action::ToggleMic));
    }
    if s.media.is_some() {
        v.extend([
            Order::new("pausa", "Pausar o reproducir", Icon::Play, &["musica", "cancion", "play"], Action::PlayPause),
            Order::new("siguiente", "Canción siguiente", Icon::Next, &["musica", "saltar"], Action::Next),
            Order::new("anterior", "Canción anterior", Icon::Previous, &["musica", "atras"], Action::Previous),
        ]);
    }
    if h.our_quiet().is_some() {
        v.push(Order::new("molestar-no", "Quitar No molestar", Icon::Moon, &["silencio", "avisos", "notificaciones"], HubCmd::QuietOff));
    } else if h.quiet.as_ref().is_none_or(|q| !q.active) {
        let names = [("molestar-30", "No molestar 30 minutos"), ("molestar-60", "No molestar 1 hora"), ("molestar-120", "No molestar 2 horas"), ("molestar", "No molestar")];
        v.extend(names.into_iter().zip(QUIET_SPANS).map(|((id, name), span)| Order::new(id, name, Icon::Moon, &["silencio", "avisos", "concentracion"], HubCmd::Quiet(span))));
    }
    v.push(match h.pomodoro.map(|p| p.status) {
        Some(Status::Running { .. }) => Order::new("pomodoro", "Pausar el Pomodoro", Icon::Tomato, &["concentracion", "descanso"], HubOut::Pomodoro(Press::Pause)),
        _ => Order::new("pomodoro", "Empezar un Pomodoro", Icon::Tomato, &["concentracion", "enfoque"], HubOut::Pomodoro(Press::Start)),
    });
    v.push(match h.stopwatch.since {
        Some(_) => Order::new("cronometro", "Parar el cronómetro", Icon::Stopwatch, &["tiempo"], HubOut::Stopwatch(Press::Pause)),
        None => Order::new("cronometro", "Iniciar el cronómetro", Icon::Stopwatch, &["tiempo", "medir"], HubOut::Stopwatch(Press::Start)),
    });
    if let Some(clean) = h.clean.filter(|c| *c || !h.icons_off) {
        let name = if clean { "Mostrar los iconos del escritorio" } else { "Ocultar los iconos del escritorio" };
        v.push(Order::new("escritorio", name, Icon::Desktop, &["limpio", "iconos"], HubCmd::Switch(Switch::Clean, !clean)));
    }
    v.extend(SECTIONS.iter().chain(&[View::Home, View::Settings]).map(|p| Order::new(p.page().slug, p.page().label, p.page().icon, &["ir", "abrir", "ver"], Cmd::Go(*p))));
    v.extend(look(s));
    v.push(Order::new("esconder", "Esconder la isla", Icon::Tuck, &["ocultar"], Action::Tuck(true)));
    v.push(Order::new("bloquear", "Bloquear la PC", Icon::Lock, &["sesion", "pantalla"], HubOut::Power(PowerOrder::Lock)));
    // Estas piden confirmarse con otra pulsación.
    for (name, title, icon, order) in [("suspender", "Suspender la PC", Icon::Moon, PowerOrder::Sleep), ("reiniciar", "Reiniciar la PC", Icon::Refresh, PowerOrder::Restart), ("apagar", "Apagar la PC", Icon::Power, PowerOrder::ShutDown)] {
        v.push(Order::new(name, title, icon, &["energia", "computadora"], Cmd::Ask(id("orden", id(name, 0)), Box::new(HubOut::Power(order).into()))));
    }
    v.push(Order::new("salir", "Salir de Islet", Icon::Close, &["cerrar"], Cmd::Ask(id("orden", id("salir", 0)), Box::new(Action::Quit.into()))));
    v
}

/// Grabar, radio y chats.
fn tools(s: &State) -> Vec<Order> {
    const VIDEO: &[&str] = &["video", "gif", "grabacion"];
    let (x, t) = (&s.extra, &s.config.tools);
    let mut v = match x.recording {
        None => vec![
            Order::new("grabar", "Grabar una región", Icon::Record, VIDEO, Action::Record),
            Order::new("grabar-pantalla", "Grabar la pantalla completa", Icon::Record, VIDEO, Cmd::Extra(Do::RecordScreen)),
        ],
        Some(r) => {
            let mut v = vec![Order::new("grabar", "Detener la grabación", Icon::Stop, VIDEO, Cmd::Extra(Do::StopRecording))];
            if let Recording::On(q) = r {
                v.push(Order::new("grabar-pausa", if q.paused { "Seguir grabando" } else { "Pausar la grabación" }, Icon::Pause, VIDEO, Cmd::Extra(Do::PauseRecording(!q.paused))));
            }
            v
        }
    };
    if x.player.source.is_some() {
        v.push(Order::new("parar-radio", "Parar la radio o tu música", Icon::Stop, &["emisora", "reproductor"], Cmd::Extra(Do::StopPlayer)));
    }
    // Lo que está apagado o necesita internet se busca en su sección, que explica por qué.
    if t.radio && !s.config.offline {
        v.push(Order::new("radio", "Radio", Icon::Radio, &["emisora", "escuchar"], Cmd::Extra(Do::Radio)));
        let mut seen = std::collections::HashSet::new();
        v.extend(x.stations.iter().filter(|r| seen.insert(r.name.clone())).map(|r| Order::new(format!("emisora-{}", r.url), format!("Escuchar {}", r.name), Icon::Radio, &["radio", "emisora"], Cmd::Extra(Do::PlayRadio(r.clone())))));
    }
    if t.chats && !s.config.offline {
        v.extend(CHATS.iter().map(|c| Order::new(format!("chat-{}", c.id), format!("Hablar con {}", c.name), Icon::Chat, &["chat", "ia", "preguntar", "abrir"], Cmd::Extra(Do::Chat(c)))));
    }
    v
}

/// Temas, personaje y widgets. El tema que ya se lleva puesto no se ofrece.
fn look(s: &State) -> Vec<Order> {
    const WORDS: &[&str] = &["aspecto", "color", "apariencia", "cambiar tema"];
    let (c, style) = (&s.config, &s.config.style);
    let mut v = vec![Order::new("widgets-editar", if s.desk.placed.is_empty() { "Poner widgets en el escritorio" } else { "Editar los widgets del escritorio" }, Icon::Grid, &["agregar", "mover"], Cmd::Desk(desk::Order::Edit(true)))];
    if !s.desk.placed.is_empty() {
        let name = if style.widgets { "Pausar los widgets" } else { "Reanudar los widgets" };
        v.push(Order::new("widgets-pausa", name, Icon::Grid, &["escritorio"], HubCmd::Widgets(!style.widgets)));
    }
    v.push(Order::new("personaje", if style.buddy { "Quitar el personaje" } else { "Mostrar el personaje" }, Icon::Palette, &["mascota", "cara"], HubCmd::Buddy(!style.buddy)));
    let classic = s.looks.worn(style).is_none();
    let ids = ["tema-tinta", "tema-aurora", "tema-brasa", "tema-musgo", "tema-papel"];
    v.extend(Theme::ALL.into_iter().zip(ids).filter(|t| !classic || c.theme != t.0).map(|(t, id)| Order::new(id, format!("Tema {}", theme::name(t)), Icon::Palette, WORDS, HubCmd::Wear(t, Wear::Classic))));
    let mut own = |id: String, name: String, w: Wear| {
        if style.wear != w {
            v.push(Order::new(id, name, Icon::Palette, WORDS, HubCmd::Wear(c.theme, w)));
        }
    };
    seasons().iter().for_each(|(key, o)| own(format!("tema-{key}"), format!("Tema {}", o.theme.name), Wear::Season(key.clone())));
    s.looks.list().iter().for_each(|o| own(format!("tema-mio-{}", o.id), format!("Tu tema {}", o.theme.name), Wear::Own(o.id)));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    #[test]
    fn ordenes_sin_repetir_y_las_delicadas_preguntan() {
        let (mut s, _) = crate::demo::state();
        s.hub = crate::hub::demo::hub(1_798_576_328);
        let v = orders(&s);
        assert_eq!(v.iter().map(|o| o.id.clone()).collect::<HashSet<_>>().len(), v.len());
        assert_eq!(v.iter().map(|o| o.name.as_str()).collect::<HashSet<_>>().len(), v.len());
        let direct = |c: &Cmd| matches!(c, Cmd::Act(Action::Quit)) || *c == HubOut::Power(PowerOrder::Sleep).into() || *c == HubOut::Power(PowerOrder::Restart).into() || *c == HubOut::Power(PowerOrder::ShutDown).into();
        assert!(!v.iter().any(|o| direct(&o.cmd)));
        // Con No molestar puesto por el usuario no se ofrece tocarlo.
        s.hub.quiet = Some(islet_control::QuietState { active: true, ours: false, until: None });
        assert!(!orders(&s).iter().any(|o| o.id.starts_with("molestar")));
    }
    #[test]
    fn grabar_radio_y_chats_segun_como_esten() {
        let (mut s, _) = crate::demo::state();
        let ids = |s: &State| orders(s).into_iter().map(|o| o.id.into_owned()).collect::<HashSet<_>>();
        let v = ids(&s);
        assert!(["region", "pantalla", "grabar", "grabar-pantalla", "texto", "codigo", "color", "traducir", "chats"].iter().all(|i| v.contains(*i)));
        assert!(!v.iter().any(|i| i.starts_with("chat-") || i.starts_with("emisora-") || i == "radio"), "apagados no se ofrecen");
        (s.config.tools.radio, s.config.tools.chats) = (true, true);
        let r = islet_online::radio::Station { name: "Una".into(), url: "https://radio.example/a".into(), country: String::new(), codec: String::new(), kbps: 0 };
        s.extra.stations = vec![r.clone(), islet_online::radio::Station { url: "https://radio.example/b".into(), ..r }];
        s.extra.recording = Some(Recording::Starting);
        let v = orders(&s);
        assert!(v.iter().any(|o| o.id == "grabar" && o.cmd == Cmd::Extra(Do::StopRecording)) && !v.iter().any(|o| o.id == "grabar-pantalla"));
        assert!(v.iter().filter(|o| o.id.starts_with("chat-")).count() == CHATS.len() && v.iter().filter(|o| o.id.starts_with("emisora-")).count() == 1);
        assert_eq!(v.iter().map(|o| o.name.as_str()).collect::<HashSet<_>>().len(), v.len());
        s.config.offline = true;
        assert!(!ids(&s).iter().any(|i| i.starts_with("chat-") || i.starts_with("emisora-") || i == "radio"));
    }
    #[test]
    fn el_tema_puesto_no_se_ofrece() {
        let (mut s, _) = crate::demo::state();
        let themes = |s: &State| orders(s).into_iter().filter(|o| matches!(o.cmd, Cmd::Hub(HubCmd::Wear(..)))).map(|o| o.id).collect::<Vec<_>>();
        let n = themes(&s).len();
        assert!(n == Theme::ALL.len() - 1 + seasons().len() && !themes(&s).iter().any(|i| i == "tema-tinta"));
        let mine = s.looks.add(seasons()[0].1.theme.clone()).unwrap();
        s.config.style.wear = Wear::Own(mine);
        assert!(themes(&s).len() == n + 1 && themes(&s).iter().any(|i| i == "tema-tinta"));
    }
}
