use super::*;
use crate::time::tests::{at, madrid};

/// Lunes 28 de diciembre de 2026, 00:00 en Madrid.
fn day0() -> i64 {
    at(2026, 12, 27, 23, 0)
}
fn wrap(body: &str) -> String {
    format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{}END:VCALENDAR\r\n", body.trim_start().lines().map(|l| l.to_owned() + "\r\n").collect::<String>())
}
fn event(body: &str) -> String {
    wrap(&format!("BEGIN:VEVENT\nUID:u1\nSUMMARY:X\n{}\nEND:VEVENT", body.trim()))
}
fn all(ics: &str) -> (Vec<CalEvent>, Vec<Warning>) {
    Calendar::parse(ics.as_bytes(), day0()).unwrap().expand(7, &madrid(), day0(), day0() + 60 * DAY)
}
/// "12/28 09:00-10:00 Título", en hora de Madrid.
fn show(ics: &str) -> Vec<String> {
    let z = madrid();
    let t = |u: u64| {
        let l = z.to_local(u as i64);
        let (_, m, d) = civil(l.div_euclid(DAY));
        (format!("{m}/{d}"), format!("{:02}:{:02}", l.rem_euclid(DAY) / 3600, l.rem_euclid(3600) / 60))
    };
    all(ics)
        .0
        .iter()
        .map(|e| {
            let ((d, a), (d2, b)) = (t(e.start), t(e.end));
            if e.all_day {
                format!("{d}..{d2} {}", e.title)
            } else {
                format!("{d} {a}-{b} {}", e.title)
            }
        })
        .collect()
}
fn starts(body: &str) -> String {
    show(&event(body)).iter().map(|s| s.split(' ').take(2).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join(", ")
}

/// Formato de Google: hora en UTC para eventos sueltos, TZID para los que se repiten, texto plegado a 75 bytes.
#[test]
fn google() {
    let ics = wrap(
        r"
PRODID:-//Google Inc//Google Calendar 70.9054//EN
CALSCALE:GREGORIAN
METHOD:PUBLISH
X-WR-CALNAME:Trabajo\, equipo
X-WR-TIMEZONE:America/Mexico_City
BEGIN:VTIMEZONE
TZID:America/Mexico_City
X-LIC-LOCATION:America/Mexico_City
BEGIN:STANDARD
TZOFFSETFROM:-0600
TZOFFSETTO:-0600
TZNAME:CST
DTSTART:19700101T000000
END:STANDARD
END:VTIMEZONE
BEGIN:VEVENT
DTSTART:20261228T150000Z
DTEND:20261228T153000Z
DTSTAMP:20261227T101010Z
UID:aaa111@google.com
DESCRIPTION:Notas\nUnirse con Google Meet: https://meet.google.com/zzz-zzzz-
 zzz\n
X-GOOGLE-CONFERENCE:https://meet.google.com/abc-defg-hij
SEQUENCE:0
STATUS:CONFIRMED
SUMMARY:Revisión del diseño con acentos: ñ
 andú y café
TRANSP:OPAQUE
BEGIN:VALARM
ACTION:DISPLAY
DESCRIPTION:https://zoom.us/j/999
TRIGGER:-P0DT0H10M0S
END:VALARM
END:VEVENT
BEGIN:VEVENT
DTSTART;TZID=America/Mexico_City:20260105T090000
DTEND;TZID=America/Mexico_City:20260105T093000
RRULE:FREQ=WEEKLY;BYDAY=MO,WE
EXDATE;TZID=America/Mexico_City:20261230T090000
UID:bbb222@google.com
SUMMARY:Diaria
END:VEVENT
BEGIN:VEVENT
DTSTART;TZID=America/Mexico_City:20270104T113000
DTEND;TZID=America/Mexico_City:20270104T120000
UID:bbb222@google.com
RECURRENCE-ID;TZID=America/Mexico_City:20270104T090000
SUMMARY:Diaria (movida)
END:VEVENT
BEGIN:VEVENT
DTSTART;VALUE=DATE:20261231
DTEND;VALUE=DATE:20270102
UID:ccc333@google.com
SUMMARY:Año nuevo
END:VEVENT
",
    );
    let v = show(&ics);
    assert_eq!(
        v[..6],
        ["12/28 16:00-16:30 Revisión del diseño con acentos: ñandú y café", "12/28 16:00-16:30 Diaria", "12/31..1/2 Año nuevo", "1/4 18:30-19:00 Diaria (movida)", "1/6 16:00-16:30 Diaria", "1/11 16:00-16:30 Diaria"]
    );
    let c = Calendar::parse(ics.as_bytes(), day0()).unwrap();
    assert_eq!(c.name.as_deref(), Some("Trabajo, equipo"));
    let (e, w) = all(&ics);
    assert_eq!(e[0].join.as_ref().unwrap().url, "https://meet.google.com/abc-defg-hij");
    assert!(w.is_empty() && e[1].join.is_none() && e.iter().all(|e| e.source == 7));
    assert_ne!(e[1].id, e[4].id);
}

/// Formato de Outlook: nombres de zona de Windows, VTIMEZONE desde 1601, repeticiones con WKST y enlace de Teams.
#[test]
fn outlook() {
    let ics = wrap(
        r"
METHOD:PUBLISH
PRODID:Microsoft Exchange Server 2010
X-WR-CALNAME:Calendario
BEGIN:VTIMEZONE
TZID:Romance Standard Time
BEGIN:STANDARD
DTSTART:16010101T030000
TZOFFSETFROM:+0200
TZOFFSETTO:+0100
RRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=-1SU;BYMONTH=10
END:STANDARD
BEGIN:DAYLIGHT
DTSTART:16010101T020000
TZOFFSETFROM:+0100
TZOFFSETTO:+0200
RRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=-1SU;BYMONTH=3
END:DAYLIGHT
END:VTIMEZONE
BEGIN:VEVENT
DESCRIPTION:________________\nReunión de Microsoft Teams\nUnirse: https://teams.microsoft.com/meet/123?p=x\n
RRULE:FREQ=WEEKLY;UNTIL=20270112T080000Z;INTERVAL=2;BYDAY=TU;WKST=MO
EXDATE;TZID=Romance Standard Time:20261229T090000
UID:040000008200E00074C5B7101A82E008000000
SUMMARY;LANGUAGE=es-ES:Seguimiento
DTSTART;TZID=Romance Standard Time:20261201T090000
DTEND;TZID=Romance Standard Time:20261201T094500
CLASS:PUBLIC
SEQUENCE:2
LOCATION;LANGUAGE=es-ES:Reunión de Microsoft Teams
X-MICROSOFT-CDO-BUSYSTATUS:BUSY
X-MICROSOFT-SKYPETEAMSMEETINGURL:https://teams.microsoft.com/l/meetup-join/
 19%3ameeting_abc%40thread.v2/0?context=%7b%22Tid%22%3a%221%22%7d
END:VEVENT
BEGIN:VEVENT
UID:040000008200E00074C5B7101A82E008000001
SUMMARY:Cancelada
DTSTART;TZID=Romance Standard Time:20261229T100000
DTEND;TZID=Romance Standard Time:20261229T110000
STATUS:CANCELLED
END:VEVENT
",
    );
    assert_eq!(show(&ics), ["1/12 09:00-09:45 Seguimiento"]);
    let e = &all(&ics).0[0];
    assert_eq!((e.join.as_ref().unwrap().service, &*e.place), ("Teams", "Reunión de Microsoft Teams"));
    assert!(e.join.as_ref().unwrap().url.ends_with("%7d"));
}

/// Formato de iCloud: VTIMEZONE con historia, DURATION, URL con parámetro, cumpleaños desde 1604.
#[test]
fn icloud() {
    let ics = wrap(
        r#"
METHOD:PUBLISH
PRODID:-//Apple Inc.//macOS 15.0//EN
X-WR-CALNAME:Casa
X-APPLE-CALENDAR-COLOR:#1BADF8
BEGIN:VTIMEZONE
TZID:Europe/Madrid
BEGIN:DAYLIGHT
TZOFFSETFROM:+0100
RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU
DTSTART:19810329T020000
TZNAME:GMT+2
TZOFFSETTO:+0200
END:DAYLIGHT
BEGIN:STANDARD
TZOFFSETFROM:+0200
RRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU
DTSTART:19961027T030000
TZNAME:GMT+1
TZOFFSETTO:+0100
END:STANDARD
END:VTIMEZONE
BEGIN:VEVENT
CREATED:20260101T000000Z
UID:11111111-2222-3333-4444-555555555555
DTEND;TZID=Europe/Madrid:20261228T210000
X-APPLE-TRAVEL-ADVISORY-BEHAVIOR:AUTOMATIC
SUMMARY:Cena
DTSTART;TZID=Europe/Madrid:20261228T200000
X-APPLE-STRUCTURED-LOCATION;VALUE=URI;X-ADDRESS="Calle 1; piso 2: B";X-TITLE=
 Casa:geo:40.0,-3.0
LOCATION:Casa\nCalle 1
URL;VALUE=URI:https://us02web.zoom.us/j/123?pwd=a
SEQUENCE:0
END:VEVENT
BEGIN:VEVENT
UID:cumple
DTSTART;VALUE=DATE:16040115
RRULE:FREQ=YEARLY
SUMMARY:Cumpleaños de Ana
DURATION:P1D
END:VEVENT
BEGIN:VEVENT
UID:gym
DTSTART;TZID=Europe/Madrid:20261229T070000
DURATION:PT1H30M
RRULE:FREQ=DAILY;COUNT=3
SUMMARY:Gimnasio
END:VEVENT
"#,
    );
    assert_eq!(show(&ics), ["12/28 20:00-21:00 Cena", "12/29 07:00-08:30 Gimnasio", "12/30 07:00-08:30 Gimnasio", "12/31 07:00-08:30 Gimnasio", "1/15..1/16 Cumpleaños de Ana"]);
    let e = &all(&ics).0[0];
    assert_eq!((&*e.place, e.join.as_ref().unwrap().service), ("Casa Calle 1", "Zoom"));
}

#[test]
fn zonas() {
    let one = |tz: &str| starts(&format!("DTSTART{tz}:20261229T090000\nDURATION:PT1H"));
    assert_eq!(one(""), "12/29 09:00-10:00");
    assert_eq!(one(";TZID=America/New_York"), "12/29 15:00-16:00");
    assert_eq!(one(";TZID=america/new_york"), "12/29 15:00-16:00");
    assert_eq!(one(";TZID=\"America/New_York\";X=1"), "12/29 15:00-16:00");
    assert_eq!(one(";TZID=Eastern Standard Time"), "12/29 15:00-16:00");
    assert_eq!(one(";TZID=/freeassociation.sourceforge.net/America/New_York"), "12/29 15:00-16:00");
    assert_eq!(one(";TZID=/mozilla.org/20070129_1/America/Argentina/Buenos_Aires"), "12/29 13:00-14:00");
    assert_eq!(one(";TZID=UTC"), "12/29 10:00-11:00");
    assert_eq!(one(";TZID=Asia/Kolkata"), "12/29 04:30-05:30");
    assert!(all(&event("DTSTART;TZID=America/New_York:20261229T090000")).1.is_empty());
    // Desconocida: se toma como hora de esta PC y se dice.
    assert_eq!(one(";TZID=Marte/Olimpo"), "12/29 09:00-10:00");
    assert_eq!(all(&event("DTSTART;TZID=Marte/Olimpo:20261229T090000")).1, [Warning::UnknownZone]);
}
/// "Zona personalizada" de Outlook: solo existe en el archivo.
#[test]
fn zona_solo_del_archivo() {
    let tz = |extra: &str| {
        wrap(&format!(
            "BEGIN:VTIMEZONE\nTZID:Customized Time Zone\nBEGIN:STANDARD\nDTSTART:16010101T020000\nTZOFFSETFROM:-0230\nTZOFFSETTO:-0330\nRRULE:FREQ=YEARLY;BYDAY=1SU;BYMONTH=1\nEND:STANDARD\nBEGIN:DAYLIGHT\nDTSTART:16010101T020000\nTZOFFSETFROM:-0330\nTZOFFSETTO:-0230\nRRULE:FREQ=YEARLY;BYDAY=2SU;BYMONTH=3\nEND:DAYLIGHT\nEND:VTIMEZONE\nBEGIN:VEVENT\nUID:1\nSUMMARY:X\nDTSTART;TZID=Customized Time Zone:20261230T120000\n{extra}\nEND:VEVENT"
        ))
    };
    // El primer domingo de enero (día 3) esa zona pasa de -2:30 a -3:30.
    assert_eq!(show(&tz("RRULE:FREQ=WEEKLY;COUNT=2")), ["12/30 15:30-15:30 X", "1/6 16:30-16:30 X"]);
    assert!(all(&tz("")).1.is_empty());
}
/// Repetición semanal de Nueva York vista desde Madrid: entre cambios de horario se mueve una hora.
#[test]
fn repeticion_que_cruza_el_horario_de_verano() {
    let ics = event("DTSTART;TZID=America/New_York:20260304T090000\nRRULE:FREQ=WEEKLY;COUNT=5");
    let from = at(2026, 3, 1, 0, 0);
    let c = Calendar::parse(ics.as_bytes(), from).unwrap();
    let v: Vec<i64> = c.expand(0, &madrid(), from, from + 60 * DAY).0.iter().map(|e| e.start as i64).collect();
    // Nueva York cambia el 8 de marzo: 14:00 UTC y luego 13:00 UTC.
    assert_eq!(v, [at(2026, 3, 4, 14, 0), at(2026, 3, 11, 13, 0), at(2026, 3, 18, 13, 0), at(2026, 3, 25, 13, 0), at(2026, 4, 1, 13, 0)]);
}

#[test]
fn excepciones_y_fechas_sueltas() {
    let base = "DTSTART;TZID=Europe/Madrid:20261228T090000\nDURATION:PT30M\nRRULE:FREQ=DAILY;COUNT=4";
    assert_eq!(starts(base), "12/28 09:00-09:30, 12/29 09:00-09:30, 12/30 09:00-09:30, 12/31 09:00-09:30");
    // EXDATE en otra zona, en UTC, con varias fechas y solo con fecha. Las excluidas cuentan para COUNT.
    assert_eq!(starts(&format!("{base}\nEXDATE:20261229T080000Z\nEXDATE;TZID=America/New_York:20261230T030000")), "12/28 09:00-09:30, 12/31 09:00-09:30");
    assert_eq!(starts(&format!("{base}\nEXDATE;VALUE=DATE:20261228,20261230,20261231")), "12/29 09:00-09:30");
    assert_eq!(starts("DTSTART:20261228T080000Z\nRDATE:20261229T080000Z,20261230T100000Z\nRDATE;VALUE=PERIOD:20270101T080000Z/PT1H\nRDATE:20261229T080000Z"), "12/28 09:00-09:00, 12/29 09:00-09:00, 12/30 11:00-11:00, 1/1 09:00-09:00");
    assert_eq!(show(&event("DTSTART;VALUE=DATE:20261228\nRRULE:FREQ=DAILY;COUNT=3\nEXDATE;VALUE=DATE:20261229")), ["12/28..12/29 X", "12/30..12/31 X"]);
}
#[test]
fn repeticiones_modificadas() {
    let master = "BEGIN:VEVENT\nUID:s\nSUMMARY:Serie\nDTSTART:20261228T080000Z\nRRULE:FREQ=DAILY;COUNT=4\nEND:VEVENT\n";
    let change = |rid: &str, body: &str| format!("BEGIN:VEVENT\nUID:s\nRECURRENCE-ID:{rid}\n{body}\nEND:VEVENT\n");
    let run = |parts: &[String]| show(&wrap(&(parts.concat())));
    let m = || master.to_owned();
    // Una cancelada y otra adelantada al día anterior; el orden en el archivo no importa.
    let cancelled = change("20261229T080000Z", "STATUS:CANCELLED\nDTSTART:20261229T080000Z");
    let moved = change("20261231T080000Z", "SUMMARY:Movida\nDTSTART:20261230T180000Z");
    let want = ["12/28 09:00-09:00 Serie", "12/30 09:00-09:00 Serie", "12/30 19:00-19:00 Movida"];
    assert_eq!(run(&[m(), cancelled.clone(), moved.clone()]), want);
    assert_eq!(run(&[moved.clone(), cancelled, m()]), want);
    // Dos revisiones de la misma: manda SEQUENCE.
    let newer = change("20261231T080000Z", "SEQUENCE:3\nSUMMARY:Final\nDTSTART:20261231T100000Z");
    assert_eq!(run(&[m(), newer, moved.clone()]).last().unwrap(), "12/31 11:00-11:00 Final");
    // Invitado solo a una sesión: no hay serie.
    assert_eq!(run(std::slice::from_ref(&moved)), ["12/30 19:00-19:00 Movida"]);
    // Serie entera cancelada.
    let off = "BEGIN:VEVENT\nUID:s\nSEQUENCE:9\nSTATUS:CANCELLED\nDTSTART:20261228T080000Z\nRRULE:FREQ=DAILY\nEND:VEVENT\n".to_owned();
    assert!(run(&[m(), moved.clone(), off]).is_empty());
    // Traída a la ventana desde muy lejos.
    let far = "BEGIN:VEVENT\nUID:s\nSUMMARY:Anual\nDTSTART:20200601T080000Z\nRRULE:FREQ=YEARLY\nEND:VEVENT\n".to_owned();
    assert_eq!(run(&[far, change("20270601T080000Z", "SUMMARY:Adelantada\nDTSTART:20270110T080000Z")]), ["1/10 09:00-09:00 Adelantada"]);
    assert!(show(&wrap(&format!("METHOD:CANCEL\n{master}"))).is_empty());
}
#[test]
fn ventana_y_duraciones() {
    // En curso, terminado ayer, dentro de 59 días y dentro de 61.
    assert_eq!(starts("DTSTART:20261220T080000Z\nDTEND:20261228T100000Z").len(), "12/20 09:00-11:00".len());
    assert_eq!(starts("DTSTART:20261227T080000Z\nDTEND:20261227T100000Z"), "");
    assert_eq!(starts("DTSTART:20270224T080000Z"), "2/24 09:00-09:00");
    assert_eq!(starts("DTSTART:20270227T080000Z"), "");
    // Fin anterior al inicio, y duración negativa.
    assert_eq!(starts("DTSTART:20261228T080000Z\nDTEND:20261227T100000Z"), "12/28 09:00-09:00");
    assert_eq!(starts("DTSTART:20261228T080000Z\nDURATION:-PT1H"), "12/28 09:00-09:00");
    assert_eq!(show(&event("DTSTART;VALUE=DATE:20261228")), ["12/28..12/29 X"]);
    assert_eq!(show(&event("DTSTART;VALUE=DATE:20261228\nDTEND;VALUE=DATE:20261228")), ["12/28..12/29 X"]);
    for (s, d) in [("PT15M", Some(900)), ("P1DT2H", Some(93_600)), ("P2W", Some(1_209_600)), ("+PT0S", Some(0)), ("-P1D", Some(-86_400)), ("P", Some(0)), ("PT5", None), ("15M", None), ("P1H", None), ("PTM", None), ("P99999999999999999999D", None), ("PT9223372036854775807H", None)] {
        assert_eq!(duration(s), d, "{s}");
    }
}
#[test]
fn reglas_raras_no_inventan() {
    let ics = event("DTSTART:20261228T080000Z\nRRULE:FREQ=HOURLY;INTERVAL=2");
    assert_eq!(show(&ics).len(), 1);
    assert_eq!(all(&ics).1, [Warning::UnknownRule]);
}
#[test]
fn texto() {
    let ics = wrap("BEGIN:VEVENT\nDTSTART:20261228T080000Z\nSUMMARY:a\\, b\\; c\\\\d\\n  e\u{202E}f\u{7}\nEND:VEVENT\nBEGIN:VEVENT\nDTSTART:20261228T090000Z\nEND:VEVENT");
    assert_eq!(show(&ics), ["12/28 09:00-09:00 a, b; c\\d ef", "12/28 10:00-10:00 Sin título"]);
    // Pliegue a mitad de una letra, y un archivo en Latin-1.
    let mut b = b"BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART:20261228T080000Z\nSUMMARY:Ma\xC3\n \xB1ana\nEND:VEVENT\nBEGIN:VEVENT\nDTSTART:20261228T090000Z\nSUMMARY:Ma\xF1ana\nEND:VEVENT\nEND:VCALENDAR".to_vec();
    b.splice(0..0, *b"\xEF\xBB\xBF");
    let v = Calendar::parse(&b, day0()).unwrap().expand(0, &madrid(), day0(), day0() + DAY).0;
    assert_eq!((&*v[0].title, &*v[1].title), ("Mañana", "Mañana"));
    assert_eq!(clean(&"á".repeat(1000), 300).chars().count(), 301);
    let long = event(&format!("DTSTART:20261228T080000Z\nDESCRIPTION:{}", "x".repeat(5_000_000)));
    assert_eq!(show(&long).len(), 1);
}
#[test]
fn no_es_un_calendario() {
    for s in ["", "<!DOCTYPE html><html><body>Inicia sesión</body></html>", "BEGIN:VEVENT\nDTSTART:20261228T080000Z\nEND:VEVENT", "BEGIN:VCARD\nEND:VCARD", "\0\0\0"] {
        assert!(Calendar::parse(s.as_bytes(), day0()).is_none(), "{s}");
    }
    assert!(all("BEGIN:VCALENDAR").0.is_empty());
    // Cortado a la mitad: lo completo vale.
    let ics = event("DTSTART:20261228T080000Z");
    let half = ics.replace("END:VCALENDAR\r\n", "BEGIN:VEVENT\nDTSTART:20261229T080000Z\nSUMM");
    assert_eq!(show(&half).len(), 1);
}

#[test]
fn hostiles() {
    let t = std::time::Instant::now();
    let many = |n: usize, body: &str| wrap(&(0..n).map(|i| format!("BEGIN:VEVENT\nUID:{i}\n{body}\nEND:VEVENT\n")).collect::<String>());
    // Cientos de miles de repeticiones y reglas carísimas.
    for body in [
        "DTSTART:16010101T000000Z\nRRULE:FREQ=DAILY;COUNT=4000000000",
        "DTSTART:16010101T000000Z\nRRULE:FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=30;COUNT=9",
        "DTSTART:16010101T000000Z\nRRULE:FREQ=DAILY",
        "DTSTART:16010101\nDTEND:90000101\nRRULE:FREQ=DAILY",
    ] {
        let (v, w) = all(&many(20_000, body));
        assert!(v.len() <= MAX_EVENTS && w.contains(&Warning::TooBig), "{body}");
    }
    let days: String = (1..=53).flat_map(|n| ["MO", "TU", "WE", "TH", "FR", "SA", "SU"].map(|d| format!("{n}{d},-{n}{d},"))).collect();
    let positions: String = (1..=366).map(|n| format!("{n},-{n},")).collect();
    let rule = format!("DTSTART:16010101T000000Z\nRRULE:FREQ=YEARLY;COUNT=4000000000;BYDAY={};BYSETPOS={}", days.trim_end_matches(','), positions.trim_end_matches(','));
    assert!(all(&many(1000, &rule)).1.contains(&Warning::TooBig));
    // Más eventos de los que se aceptan, fechas sueltas sin fin, anidado sin fin, zonas sin fin.
    let (v, w) = all(&many(120_000, "DTSTART:20261228T080000Z"));
    assert_eq!((v.len(), w), (MAX_EVENTS, vec![Warning::TooBig]));
    let dates = (0..500_000).map(|i| format!("20270101T{:02}{:02}{:02}Z", i / 3600 % 24, i / 60 % 60, i % 60)).collect::<Vec<_>>();
    for chunk in [50, 500_000] {
        let lines: String = dates.chunks(chunk).map(|c| format!("RDATE:{}\n", c.join(","))).collect();
        assert!(all(&event(&format!("DTSTART:20261228T080000Z\n{lines}"))).0.len() <= MAX_EVENTS);
    }
    all(&("BEGIN:VCALENDAR\n".to_owned() + &"BEGIN:X\n".repeat(500_000)));
    all(&("BEGIN:VCALENDAR\n".to_owned() + &"END:VEVENT\n".repeat(500_000)));
    let zones: String = (0..5000).map(|i| format!("BEGIN:VTIMEZONE\nTZID:Z{i}\n{}END:VTIMEZONE\nBEGIN:VEVENT\nUID:{i}\nDTSTART;TZID=Z{i}:20261228T080000\nEND:VEVENT\n", "BEGIN:STANDARD\nDTSTART:16010101T000000\nTZOFFSETFROM:+0000\nTZOFFSETTO:+0100\nRRULE:FREQ=DAILY;COUNT=999999\nEND:STANDARD\n".repeat(20))).collect();
    all(&wrap(&zones));
    let secs = t.elapsed().as_secs_f32();
    assert!(secs < if cfg!(debug_assertions) { 90.0 } else { 9.0 }, "{secs}");
}
/// Un calendario de muchos años, como los reales: 20 000 citas viejas y unas pocas por venir.
#[test]
fn calendario_grande_y_normal() {
    let old: String = (0..20_000).map(|i| format!("BEGIN:VEVENT\nUID:v{i}\nDTSTART:20{:02}0{}10T100000Z\nDTEND:20200101T110000Z\nSUMMARY:Vieja\nDESCRIPTION:{}\nEND:VEVENT\n", i % 26, i % 9 + 1, "bla ".repeat(20))).collect();
    let ics = wrap(&(old + "BEGIN:VEVENT\nUID:n\nDTSTART:20261228T080000Z\nSUMMARY:Nueva\nEND:VEVENT\n"));
    let c = Calendar::parse(ics.as_bytes(), day0()).unwrap();
    assert_eq!(c.events.len(), 1, "lo pasado no ocupa memoria");
    assert_eq!(show(&ics), ["12/28 09:00-09:00 Nueva"]);
}

/// Generador sin dependencias (xorshift): mismas entradas en cada corrida.
struct Dice(u64);
impl Dice {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
    fn pick<'a>(&mut self, v: &[&'a str]) -> &'a str {
        v[self.next(v.len())]
    }
}
fn check(b: &[u8]) {
    let Some(c) = Calendar::parse(b, day0()) else { return };
    let (v, _) = c.expand(1, &madrid(), day0(), day0() + 60 * DAY);
    for e in &v {
        assert!(e.end >= e.start && (e.start as i64) < day0() + 60 * DAY && e.end as i64 >= day0(), "{e:?}");
        assert!(e.join.as_ref().is_none_or(|j| j.url.starts_with("https://")) && !e.title.contains('\n'));
    }
    assert!(v.windows(2).all(|w| w[0].start <= w[1].start));
}
#[test]
fn basura_al_azar() {
    let mut d = Dice(0x5EED_1234_ABCD);
    // Bytes sin sentido.
    for _ in 0..3000 {
        let mut b = b"BEGIN:VCALENDAR\nBEGIN:VEVENT\n".to_vec();
        b.extend((0..d.next(300)).map(|_| d.next(256) as u8).collect::<Vec<_>>());
        check(&b);
    }
    // Un calendario válido con golpes: bytes cambiados, trozos quitados o repetidos.
    let good = event("DTSTART;TZID=Europe/Madrid:20260105T090000\nDTEND;TZID=Europe/Madrid:20260105T100000\nRRULE:FREQ=MONTHLY;BYDAY=-1FR,2MO;BYSETPOS=1;UNTIL=20280101T000000Z\nEXDATE:20261228T080000Z\nRDATE:20270101T080000Z\nDESCRIPTION:https://meet.google.com/abc-defg-hij\nLOCATION:Aquí").into_bytes();
    for _ in 0..20_000 {
        let mut b = good.clone();
        for _ in 0..1 + d.next(6) {
            let i = d.next(b.len());
            match d.next(4) {
                0 => b[i] = d.next(256) as u8,
                1 => drop(b.drain(i..(i + 1 + d.next(20)).min(b.len()))),
                2 => {
                    let part = b[i..(i + 30).min(b.len())].to_vec();
                    b.splice(i..i, part);
                }
                _ => b[i] = *b";:,=\n\r\t \"\\-09TZ".get(d.next(16)).unwrap_or(&b'P'),
            }
            if b.is_empty() {
                break;
            }
        }
        check(&b);
    }
    // Líneas con pinta de válidas, revueltas.
    let names = ["BEGIN", "END", "DTSTART", "DTEND", "DURATION", "RRULE", "EXDATE", "RDATE", "RECURRENCE-ID", "UID", "SEQUENCE", "STATUS", "SUMMARY", "TZID", "TZOFFSETFROM", "TZOFFSETTO", "METHOD"];
    let params = ["", "", ";VALUE=DATE", ";TZID=Z", ";TZID=Europe/Madrid", ";TZID=\"a:b;c\"", ";;=", ";TZID="];
    let values = [
        "VEVENT", "VEVENT", "VTIMEZONE", "STANDARD", "DAYLIGHT", "VCALENDAR", "20261228", "20261230T090000", "20270102T230000Z", "16010101T000000", "90000101", "FREQ=DAILY", "FREQ=WEEKLY;BYDAY=MO,-3TU;INTERVAL=3", "FREQ=YEARLY;BYDAY=-53SU;COUNT=99999",
        "FREQ=MONTHLY;BYMONTHDAY=-31,31;BYSETPOS=-1", "PT1H", "-P9999999D", "P1W", "Z", "a", "+0100", "-2359", "+9999", "CANCELLED", "20261229/PT1H,20261230,x,,", "",
    ];
    for _ in 0..20_000 {
        let mut s = String::from("BEGIN:VCALENDAR\n");
        for _ in 0..d.next(40) {
            s += &format!("{}{}:{}\n", d.pick(&names), d.pick(&params), d.pick(&values));
        }
        check(s.as_bytes());
    }
}
#[test]
fn tabla_de_zonas() {
    assert!(IANA.windows(2).all(|w| w[0].0.to_ascii_lowercase() < w[1].0.to_ascii_lowercase()));
    let missing: Vec<_> = WINDOWS.iter().filter(|w| Zone::windows(w, (2026, 2027)).is_none()).collect();
    assert!(missing.is_empty(), "{missing:?}");
    for (i, w) in [("America/Mexico_City", "Central Standard Time (Mexico)"), ("Europe/Kiev", "FLE Standard Time"), ("America/Ciudad_Juarez", "Mountain Standard Time"), ("Etc/UTC", "UTC"), ("Zulu", "UTC")] {
        assert_eq!(windows_name(i), Some(w));
    }
    assert_eq!(windows_name("Berlin"), None);
}
