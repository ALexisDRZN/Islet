//! `ISLET_PRUEBA=herramientas`: clima ampliado, radio, traducción y archivos propios de verdad, y el reposo con todo
//! encendido. No toca nada con sonido, no abre el micrófono ni los chats, ni captura la pantalla.
use super::{rest, Wait};
use crate::{app::Do, demo, state_b::{Module, MusicTab}, ui::{Cmd, FieldId}, views::{settings::Section, View}, voice_b, window::Main};
use islet_core::{Action, Config};

fn set(m: &mut Main, f: impl FnOnce(&mut Config)) {
    let mut c = m.app.s.config.clone();
    f(&mut c);
    m.app.run(Cmd::Act(Action::SetConfig(Box::new(c))));
}
fn once(mut f: impl FnMut(&mut Main) + 'static) -> Wait {
    Box::new(move |m| {
        f(m);
        Some(String::new())
    })
}
/// Pide algo una vez y espera la respuesta.
fn ask(ask: impl Fn(&mut Main) + 'static, answer: impl Fn(&Main) -> Option<String> + 'static) -> Wait {
    let mut asked = false;
    Box::new(move |m| {
        if !std::mem::replace(&mut asked, true) {
            ask(m);
        }
        answer(m)
    })
}

pub fn script() -> Vec<(String, Wait)> {
    let music = islet_core::config::data_dir().join("musica-de-prueba");
    vec![
        ("clima de siempre, sin lo ampliado".into(), once(|m| {
            set(m, |c| c.place = Some(demo::place()));
            m.app.open(View::Weather, true);
        })),
        ("  esperar".into(), rest(3.0)),
        ("  nada nuevo llegó".into(), Box::new(|m| Some(format!("{}", m.app.s.extra.sky.is_none() && m.app.s.extra.sky_error.is_none())))),
        ("encender lo ampliado".into(), ask(|m| m.app.run(Cmd::Extra(Do::Allow(Module::Sky))), |m| {
            let x = &m.app.s.extra;
            x.sky.as_ref().map(|k| format!("UV {:?}, aire {:?}, {} cuartos, {} horas: {}", k.uv, k.air.map(|a| a.aqi), k.quarters.len(), k.hours.len(), k.advice(k.observed_at, true))).or(x.sky_error.map(|e| e.message().into()))
        })),
        ("buscar emisoras".into(), ask(|m| {
            m.app.run(Cmd::Extra(Do::Allow(Module::Radio)));
            m.app.run(Cmd::Go(View::Media));
            m.app.run(Cmd::Extra(Do::Tab(MusicTab::Radio)));
            m.app.insert("jazz");
            m.app.run(Cmd::Submit(FieldId::Station));
        }, |m| m.app.s.extra.found.as_ref().map(|r| r.as_ref().map_or_else(|e| e.message().into(), |v| format!("{} emisoras", v.len()))))),
        ("leer una carpeta".into(), ask(move |m| {
            set(m, |c| c.tools.music_folder = Some(music.clone()));
            m.app.run(Cmd::Extra(Do::Tab(MusicTab::Files)));
        }, |m| m.app.s.extra.songs.as_ref().map(|s| format!("{} canciones", s.len())))),
        ("traducir".into(), ask(|m| {
            m.app.run(Cmd::Extra(Do::Allow(Module::Translate)));
            m.app.run(Cmd::Extra(Do::Translate("The library opens at nine in the morning.".into())));
        }, |m| m.app.s.extra.translation.result.as_ref().map(|r| r.as_ref().map_or_else(|e| e.message().into(), |t| format!("{} → {}: {}", t.from, t.to, t.text))))),
        // La letra se queda fuera: preguntaría por lo que de verdad esté sonando.
        ("todo encendido y cerrada".into(), once(|m| {
            set(m, |c| (c.tools.voice, c.tools.chats) = (true, true));
            m.app.close();
        })),
        ("  programas que se abren por voz".into(), Box::new(|m| {
            let (c, apps) = (&m.app.s.config, &m.app.s.extra.programs);
            (!apps.is_empty()).then(|| format!("{} de {} del menú Inicio", voice_b::programs(c, apps).len() - c.favorites.len(), apps.len()))
        })),
        ("  qué trae Windows".into(), ask(|m| {
            m.app.run(Cmd::Go(View::Settings));
            m.app.run(Cmd::Section(Section::Review));
        }, |m| m.app.s.extra.pc.map(|p| format!("{p:?}, {} idiomas", m.app.s.extra.languages.len())))),
        ("  cerrar".into(), once(|m| m.app.close())),
        ("  asentarse".into(), rest(3.0)),
        ("  quieta".into(), rest(8.0)),
        ("sin internet".into(), once(|m| set(m, |c| c.offline = true))),
        ("  asentarse".into(), rest(2.0)),
        ("  quieta".into(), rest(5.0)),
        ("todo apagado".into(), once(|m| set(m, |c| c.tools = Default::default()))),
        ("  asentarse".into(), rest(2.0)),
        ("  quieta".into(), rest(5.0)),
    ]
}
