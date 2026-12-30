//! Guiones de aspecto (`ISLET_PRUEBA=aspecto`) y widgets (`ISLET_PRUEBA=widgets`), con temas y datos inventados.
use super::*;
use crate::{desk::Order, style::{seasons, Order as Look}, ui::Cmd};
use islet_core::{Action, Config, Theme as Classic, Wear};
use islet_look::{Material, Rgb, Scene, Theme};
use islet_widgets::Kind;

fn act(name: impl Into<String>, mut f: impl FnMut(&mut Main) -> String + 'static) -> (String, Wait) {
    (name.into(), Box::new(move |m| Some(f(m))))
}
fn set(name: &str, f: impl Fn(&mut Config) + 'static) -> (String, Wait) {
    act(name, move |m| {
        let mut c = m.app.s.config.clone();
        f(&mut c);
        m.app.run(Cmd::Act(Action::SetConfig(Box::new(c))));
        String::new()
    })
}
/// Reposo con sus horas, para cruzarlo con lo que se mida desde fuera (GPU, DWM).
fn phase(name: &str, secs: f64) -> [(String, Wait); 2] {
    let clock = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    let (mut run, mut from) = (rest(secs), None);
    [("  asentarse".into(), rest(2.0)), (format!("FASE {name}"), Box::new(move |m| {
        let from = *from.get_or_insert_with(clock);
        run(m).map(|s| format!("{s} <{from:.1} {:.1}> abierta {}, moviéndose {}, música {}, vidrio {}", clock(), m.app.shell.open, m.moving(), m.app.s.media.as_ref().is_some_and(|m| m.playing), m.app.shell.look.as_ref().is_some_and(islet_look::Look::glassy)))
    }))]
}
fn wear(m: &mut Main, change: impl Fn(&mut Theme)) {
    let mut t = Theme::new("Prueba", Rgb::hex(0x2B0F24), Rgb::hex(0xFF5FA8));
    change(&mut t);
    m.app.pasted_theme(Some(&t.export()));
    // Pegar solo trae los colores: lo demás se pone como lo haría el editor.
    m.app.run(Cmd::Style(Look::Scene(t.scene)));
    if t.scene.is_none() {
        m.app.run(Cmd::Style(Look::Material(t.material)));
    }
}

pub fn look_script() -> Vec<(String, Wait)> {
    let mut v = vec![act("a una esquina", |m| {
        let mut c = m.app.s.config.clone();
        c.set_spot(&m.app.s.screen, Some((0.02, 0.98)));
        m.app.run(Cmd::Act(Action::SetConfig(Box::new(c))));
        String::new()
    })];
    let open = |on: bool| act(if on { "abrir" } else { "cerrar" }, move |m| {
        if on { m.app.open(View::Home, true) } else { m.app.close() }
        String::new()
    });
    v.push(set("personaje apagado", |c| c.style.buddy = false));
    v.extend(phase("compacta, tema de siempre, sin personaje", 10.0));
    v.push(open(true));
    v.extend(phase("abierta, tema de siempre, sin personaje", 6.0));
    v.push(set("personaje encendido", |c| c.style.buddy = true));
    v.extend(phase("abierta, tema de siempre, con personaje", 6.0));
    v.push(open(false));
    v.extend(phase("compacta, tema de siempre, con personaje", 10.0));
    for (name, scene, material) in [("esmerilado", None, Material::Frost), ("líquido", None, Material::Liquid), ("escena", Some(Scene::ALL[3]), Material::Solid)] {
        v.push(act(format!("ponerse uno propio: {name}"), move |m| {
            wear(m, |t| (t.scene, t.material) = (scene, material));
            String::new()
        }));
        v.push(open(true));
        v.extend(phase(&format!("abierta, {name}"), 6.0));
        v.push(act("  ", |m| format!("bloqueado: {:?}", m.app.s.looks.blocked)));
        v.push(open(false));
        v.push(("  esperar a que se apague".into(), rest(4.0)));
        v.extend(phase(&format!("compacta, {name}"), 6.0));
    }
    v.push(open(true));
    for round in 1..=4 {
        let (mut n, mut next, mut hidden, mut seen) = (0, None::<Instant>, 0, 0);
        v.push((format!("20 cambios de tema, vuelta {round}"), Box::new(move |m| {
            hidden += !m.on_screen() as u32;
            if next.is_some_and(|t| Instant::now() < t) {
                return None;
            }
            seen += m.app.shell.look.is_some() as u32;
            if n == 20 {
                return Some(format!("oculta {hidden} veces, {seen} con tema propio"));
            }
            let own = m.app.s.looks.list().to_vec();
            let mut c = m.app.s.config.clone();
            match n % 5 {
                0 => c.style.wear = Wear::Own(own[0].id),
                1 => c.style.wear = Wear::Season(seasons()[n as usize / 5].0.clone()),
                2 => c.style.wear = Wear::Own(own[1].id),
                3 => (c.theme, c.style.wear) = (Classic::Aurora, Wear::Classic),
                _ => c.style.wear = Wear::Own(own[2].id),
            }
            m.app.run(Cmd::Act(Action::SetConfig(Box::new(c))));
            (n, next) = (n + 1, Some(Instant::now() + Duration::from_millis(400)));
            None
        })));
        v.push(("  asentarse".into(), rest(1.0)));
    }
    v.push(set("volver al de siempre, sin personaje", |c| (c.theme, c.style.wear, c.style.buddy) = (Classic::Ink, Wear::Classic, false)));
    v.push(open(false));
    v.extend(phase("compacta, de vuelta al de siempre", 10.0));
    v
}

/// Sin tocar el volumen ni la música: solo tipos que no actúan sobre nada, y `pretend` para que se crean a la vista.
pub fn widgets_script() -> Vec<(String, Wait)> {
    let state = |m: &mut Main| {
        let d = &m.app.s.desk;
        let p = m.services.desk.probe().map(|p| format!("{} tarjetas ({} a la vista, {} con vidrio), {} cuadros, edición {}, arriba {}", p.cards.len(), p.cards.iter().filter(|c| c.seen).count(), p.cards.iter().filter(|c| c.glass).count(), p.drawn, p.editing, p.raised));
        format!("hilo {}, puestos {:?}, visibles {:?}, mide {}, {}", m.services.desk.is_on(), d.placed, d.visible, m.app.watches_stats(), p.unwrap_or_default())
    };
    let wait = |s: f64| ("  un momento".to_owned(), rest(s));
    let pretend = |on: bool| act(format!("a la vista {on}"), move |m| {
        m.services.desk.pretend(on);
        String::new()
    });
    let mut v = vec![act("sin ninguno", state)];
    v.extend(phase("sin widgets", 6.0));
    v.push(act("agregar el primero desde la vista", |m| {
        m.app.run(Cmd::Desk(Order::Add(Kind::Clock)));
        String::new()
    }));
    v.extend([wait(1.0), act("  ", state)]);
    v.push(act("más y terminar la edición", |m| {
        for k in [Kind::System, Kind::Todo, Kind::Moon, Kind::Weather] {
            m.app.run(Cmd::Desk(Order::Add(k)));
        }
        m.app.run(Cmd::Desk(Order::Edit(false)));
        String::new()
    }));
    v.extend([wait(1.5), act("  ", state), pretend(false)]);
    v.extend(phase("widgets tapados o como estén", 8.0));
    v.extend([act("  ", state), pretend(true)]);
    v.extend(phase("a la vista, con sistema cada segundo", 10.0));
    v.push(act("  ", state));
    v.push(act("nota, cronómetro, mes y volumen", |m| {
        for k in [Kind::Note, Kind::Stopwatch, Kind::Month, Kind::Mixer] {
            m.app.run(Cmd::Desk(Order::Add(k)));
        }
        m.app.run(Cmd::Desk(Order::Edit(false)));
        m.app.widget(islet_widgets::Action::SaveNote { id: None, draft: 1, text: "Prueba desde un widget".into() });
        m.app.widget(islet_widgets::Action::StartStop);
        String::new()
    }));
    v.push(("  contestan".into(), Box::new(|m| {
        let h = &m.app.s.hub;
        (h.notes.iter().any(|n| &*n.text == "Prueba desde un widget") && h.stopwatch.since.is_some() && !h.programs.is_empty()).then(|| format!("{} nota, cronómetro en marcha, {} programas con sonido", h.notes.len(), h.programs.len()))
    })));
    v.extend(phase("con los nuevos a la vista", 6.0));
    v.push(act("  parar el cronómetro", move |m| {
        m.app.widget(islet_widgets::Action::StartStop);
        m.app.widget(islet_widgets::Action::ResetStopwatch);
        state(m)
    }));
    v.push(act("cambiar de tema", |m| {
        wear(m, |_| {});
        String::new()
    }));
    v.extend([wait(1.0), act("  ", state)]);
    v.push(set("pausar", |c| c.style.widgets = false));
    v.extend(phase("en pausa", 6.0));
    v.push(act("  ", state));
    v.push(set("reanudar", |c| c.style.widgets = true));
    v.extend([wait(1.5), act("  ", state)]);
    v.push(set("pausar", |c| c.style.widgets = false));
    v.push(wait(1.0));
    v.push(act("quitar todos, en pausa", |m| {
        m.app.run(Cmd::Desk(Order::Clear));
        String::new()
    }));
    v.push(wait(1.5));
    v.push(act("  ", |m| format!("hilo {}, puestos {:?}, guardados {:?}", m.services.desk.is_on(), m.app.s.desk.placed, islet_widgets::Widgets::saved())));
    v
}
