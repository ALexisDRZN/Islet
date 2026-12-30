//! `ISLET_PRUEBA=control`: cada servicio de esta parte de verdad, solo leyendo. No cambia volumen, brillo, radios, No
//! molestar ni iconos, no suena nada y no pide el foco. Anota cuántos hay, nunca cómo se llaman.
use super::{state::TimeTab, HubOut, Press};
use crate::{hub::HubCmd, probe::{rest, Wait}, ui::FieldId, views::{settings::Section, View}, window::Main};
use islet_plan::SourceStatus;

fn step(name: &str, f: impl FnMut(&mut Main) -> Option<String> + 'static) -> (String, Wait) {
    (name.into(), Box::new(f))
}
fn open(name: &str, v: View) -> (String, Wait) {
    step(name, move |m| {
        m.app.open(v, true);
        Some(String::new())
    })
}
fn send(name: &str, list: Vec<HubOut>) -> (String, Wait) {
    step(name, move |m| {
        m.app.out.extend(list.iter().cloned().map(Into::into));
        Some(String::new())
    })
}
fn state(m: &Main) -> String {
    let h = &m.app.s.hub;
    let quiet = h.quiet.as_ref().map(|q| (q.active, q.ours));
    format!("No molestar (puesto, nuestro) {quiet:?}, iconos ocultos por Islet {:?}", h.clean)
}

pub fn script() -> Vec<(String, Wait)> {
    let now = in_two_hours();
    let ics = format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//islet//prueba//ES\r\nBEGIN:VEVENT\r\nUID:prueba\r\nSUMMARY:Prueba\r\nLOCATION:https://meet.google.com/abc-defg-hij\r\nDTSTART:{now}\r\nDURATION:PT30M\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n");
    let file = islet_core::config::data_dir().join("prueba.ics");
    let path = file.clone();
    vec![
        ("arranque".into(), rest(2.0)),
        step("al empezar", |m| Some(state(m))),
        ("cerrada".into(), rest(6.0)),
        open("abrir Control", View::Control),
        step("radios, VPN y brillo", |m| {
            let h = &m.app.s.hub;
            let (r, v, s) = (h.radios.as_ref()?, h.vpns.as_ref()?, h.screens.as_ref()?);
            Some(format!("Wi-Fi {}, Bluetooth {}, red con nombre {}, {} VPN, {} pantallas, {} aparatos", r.wifi.is_some(), r.bluetooth.is_some(), r.network.is_some(), v.len(), s.len(), h.devices.len()))
        }),
        ("asentarse".into(), rest(1.5)),
        ("Control quieta".into(), rest(3.0)),
        open("abrir Sonido", View::Sound),
        step("programas con sonido", |m| (!m.app.s.hub.programs.is_empty()).then(|| format!("{} programas", m.app.s.hub.programs.len()))),
        ("asentarse".into(), rest(1.5)),
        ("Sonido quieta".into(), rest(3.0)),
        open("abrir la barra de comandos", View::Command),
        // Escrito en el campo sin pedirle el foco a Windows.
        step("buscar «calc»", |m| {
            if m.app.ui.text(FieldId::Command).is_empty() {
                m.app.ui.focus = Some(FieldId::Command);
                m.app.insert("calc");
            }
            let b = &m.app.s.hub.bar;
            (b.asked.as_deref() == Some("calc") && b.rows.len() > 1).then(|| format!("{} respuestas", b.rows.len()))
        }),
        step("cuenta", |m| {
            if m.app.ui.text(FieldId::Command) == "calc" {
                m.app.ui.field(FieldId::Command).clear();
                m.app.insert("18% de 2450");
            }
            let b = &m.app.s.hub.bar;
            b.rows.first().filter(|r| r.title.contains("441")).map(|r| r.title.clone())
        }),
        send("nota, cronómetro y Pomodoro", vec![HubOut::NewNote("Nota de prueba".into()), HubOut::Stopwatch(Press::Start), HubOut::Pomodoro(Press::Start)]),
        step("contestan", |m| {
            let h = &m.app.s.hub;
            (h.notes.len() == 1 && h.stopwatch.since.is_some() && h.pomodoro?.left(std::time::Instant::now()).as_secs() < 1500).then(|| format!("{} nota, cronómetro y Pomodoro en marcha", h.notes.len()))
        }),
        step("Tiempo en el cronómetro", |m| {
            m.app.run(HubCmd::Time(TimeTab::Stopwatch).into());
            Some(String::new())
        }),
        ("asentarse".into(), rest(1.5)),
        ("cronómetro a la vista".into(), rest(4.0)),
        send("ponerlos en cero", vec![HubOut::Stopwatch(Press::Pause), HubOut::Stopwatch(Press::Reset), HubOut::Pomodoro(Press::Reset)]),
        step("calendario de un archivo", move |m| {
            if !path.exists() {
                std::fs::write(&path, &ics).ok()?;
                m.app.out.push(HubOut::AddCalendar(path.clone()).into());
                m.app.open(View::Calendar, true);
            }
            let c = &m.app.s.hub.calendar;
            c.sources.first().filter(|s| s.status == SourceStatus::Ready).map(|_| format!("{} evento, con «Unirse» {}", c.events.len(), c.events.iter().any(|e| e.join.is_some())))
        }),
        step("Revisión", |m| {
            m.app.open(View::Settings, true);
            m.app.ui.section = Section::Review;
            let v = super::review::checks(&m.app.s);
            Some(format!("{} revisadas, {} con fallo: {:?}", v.len(), v.iter().filter(|c| c.verdict == super::review::Verdict::Bad).count(), v.iter().filter(|c| c.verdict == super::review::Verdict::Bad).map(|c| c.name).collect::<Vec<_>>()))
        }),
        step("cerrar", move |m| {
            let _ = std::fs::remove_file(&file);
            m.app.close();
            Some(String::new())
        }),
        ("se apagan los servicios".into(), rest(10.0)),
        ("cerrada otra vez".into(), rest(6.0)),
        step("al terminar", |m| Some(state(m))),
    ]
}
/// Dentro de dos horas, en UTC, como lo escribe un calendario.
fn in_two_hours() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) as i64 + 7200;
    let (days, s) = (t.div_euclid(86_400), t.rem_euclid(86_400));
    // Días civiles a partir de los de 1970.
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, mo) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + (mo <= 2) as i64;
    format!("{y:04}{mo:02}{d:02}T{:02}{:02}{:02}Z", s / 3600, s / 60 % 60, s % 60)
}
