//! Entiende lo que se escribe en Tiempo: "25", "10 min té", "17:30 llamar a Ana", "el viernes a las 5 de la tarde junta".
//!
//! Regla de fondo: ante una fecha o repetición que no se sabe interpretar se devuelve None (la vista pregunta
//! "¿Cuándo?"), nunca una hora inventada.
use crate::clock::{to_local, to_unix, Local};

#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    Timer { secs: u64, text: String },
    Reminder { due: u64, text: String },
}

const MAX_SECS: u64 = 99 * 3600;

/// Tramo de palabras: [desde, hasta).
type Span = (usize, usize);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Dawn,
    Morning,
    Noon,
    Afternoon,
    Night,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Day {
    /// Días a partir de hoy.
    Offset(u64),
    /// 0 = domingo.
    Weekday(u16),
    Date { day: u16, month: u16, year: Option<u16> },
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct Moment {
    span: Span,
    /// 24 = la medianoche con la que termina el día.
    hour: u16,
    minute: u16,
    /// "a las 5": puede ser de la mañana o de la tarde.
    vague: bool,
}

fn unit(s: &str) -> Option<u64> {
    Some(match s {
        "s" | "seg" | "segs" | "segundo" | "segundos" => 1,
        "m" | "min" | "mins" | "minuto" | "minutos" => 60,
        "h" | "hr" | "hrs" | "hora" | "horas" => 3600,
        _ => return None,
    })
}
fn number_word(s: &str) -> Option<u16> {
    Some(match s {
        "un" | "una" | "uno" => 1,
        "dos" => 2,
        "tres" => 3,
        "cuatro" => 4,
        "cinco" => 5,
        "seis" => 6,
        "siete" => 7,
        "ocho" => 8,
        "nueve" => 9,
        "diez" => 10,
        "once" => 11,
        "doce" => 12,
        "quince" => 15,
        "veinte" => 20,
        "treinta" => 30,
        "cuarenta" => 40,
        "cincuenta" => 50,
        _ => return None,
    })
}
fn weekday(s: &str) -> Option<u16> {
    Some(match s {
        "domingo" => 0,
        "lunes" => 1,
        "martes" => 2,
        "miércoles" | "miercoles" => 3,
        "jueves" => 4,
        "viernes" => 5,
        "sábado" | "sabado" => 6,
        _ => return None,
    })
}
fn month(s: &str) -> Option<u16> {
    const M: [&str; 12] = ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];
    M.iter().position(|m| *m == s).or((s == "setiembre").then_some(8)).map(|i| i as u16 + 1)
}
fn is_next(s: &str) -> bool {
    matches!(s, "próximo" | "proximo" | "próxima" | "proxima")
}
fn is_day(s: &str) -> bool {
    matches!(s, "día" | "dia" | "días" | "dias")
}
/// "10min" -> (10, "min"); "1.5h" -> (1.5, "h")
fn split_number(s: &str) -> Option<(f64, &str)> {
    let end = s.find(|c: char| !c.is_ascii_digit() && c != '.' && c != ',').unwrap_or(s.len());
    let n: f64 = s[..end].replace(',', ".").parse().ok()?;
    Some((n, &s[end..]))
}
/// "10min", "1h30", "1h30m" en segundos.
fn compact(mut s: &str) -> Option<f64> {
    let (mut total, mut last) = (0.0, 0);
    while !s.is_empty() {
        let (n, rest) = split_number(s)?;
        let end = rest.find(|c: char| c.is_ascii_digit()).unwrap_or(rest.len());
        last = match (&rest[..end], last) {
            ("", 3600) => 60,
            (u, _) => unit(u)?,
        };
        total += n * last as f64;
        s = &rest[end..];
    }
    (total > 0.0).then_some(total)
}

/// Palabras en minúsculas y sin la puntuación de los extremos.
struct Words(Vec<String>);
impl Words {
    fn get(&self, i: usize) -> &str {
        self.0.get(i).map_or("", String::as_str)
    }
    fn before(&self, i: usize) -> &str {
        i.checked_sub(1).map_or("", |i| self.get(i))
    }
    fn small(&self, i: usize) -> Option<u16> {
        self.get(i).parse().ok().or_else(|| number_word(self.get(i)))
    }
    /// "am", "p.m.", "p. m."
    fn half(&self, i: usize) -> Option<(bool, usize)> {
        match (self.get(i).replace('.', "").as_str(), self.get(i + 1)) {
            ("am", _) => Some((false, 1)),
            ("pm", _) => Some((true, 1)),
            ("a", "m") => Some((false, 2)),
            ("p", "m") => Some((true, 2)),
            _ => None,
        }
    }

    /// "en 10 min", "1 hora y media", "media hora". El tramo incluye el "en".
    fn duration(&self, i: usize) -> Option<(f64, Span)> {
        let (mut j, mut total, mut last) = (i, 0.0, 0u64);
        loop {
            let at = if total > 0.0 && self.get(j) == "y" { j + 1 } else { j };
            let (a, b) = (self.get(at), self.get(at + 1));
            let number = split_number(a).filter(|n| n.1.is_empty()).map(|n| n.0).or_else(|| number_word(a).map(f64::from));
            let (secs, used, u) = match (a, b) {
                ("media", "hora") => (1800.0, 2, 60),
                ("cuarto", "de") if self.get(at + 2) == "hora" => (900.0, 3, 60),
                ("un", "cuarto") if self.get(at + 2) == "de" && self.get(at + 3) == "hora" => (900.0, 4, 60),
                ("hora", "y") if total == 0.0 && matches!(self.get(at + 2), "media" | "cuarto") => (3600.0, 1, 3600),
                ("media", _) if at > j && last > 1 => (last as f64 / 2.0, 1, 1),
                ("cuarto", _) if at > j && last == 3600 => (900.0, 1, 1),
                _ => match (number, unit(b), compact(a)) {
                    (Some(n), Some(u), _) => (n * u as f64, 2, u),
                    // "1 h 30": los minutos que siguen a las horas.
                    (Some(n), None, _) if last == 3600 && n < 60.0 => (n * 60.0, 1, 60),
                    (_, _, Some(s)) => (s, 1, if a.ends_with('h') { 3600 } else { 60 }),
                    _ => break,
                },
            };
            total += secs;
            last = u;
            j = at + used;
        }
        let from = match (self.before(i), i.checked_sub(2).map(|k| self.get(k))) {
            ("en", _) => i - 1,
            ("de", Some("dentro")) => i - 2,
            _ => i,
        };
        (total >= 1.0).then_some((total, (from, j)))
    }

    /// "de la tarde", "en la noche", "esta noche". (parte, hasta, dice que es hoy)
    fn part(&self, i: usize) -> Option<(Part, usize, bool)> {
        let name = |s: &str| {
            Some(match s {
                "madrugada" => Part::Dawn,
                "mañana" => Part::Morning,
                "mediodía" | "mediodia" => Part::Noon,
                "tarde" => Part::Afternoon,
                "noche" => Part::Night,
                _ => return None,
            })
        };
        match (self.get(i), self.get(i + 1)) {
            ("de" | "por" | "en", "la") => name(self.get(i + 2)).map(|p| (p, i + 3, false)),
            ("del", m) if name(m) == Some(Part::Noon) => Some((Part::Noon, i + 2, false)),
            ("esta", m) => name(m).filter(|p| *p != Part::Noon).map(|p| (p, i + 2, true)),
            _ => None,
        }
    }

    /// Una hora del día que empieza justo en `i`.
    fn moment(&self, i: usize) -> Option<Moment> {
        let fixed = |hour, to| Some(Moment { span: (i, to), hour, minute: 0, vague: false });
        match (self.get(i), self.get(i + 1), self.get(i + 2)) {
            ("a" | "al", "mediodía" | "mediodia", _) => return fixed(12, i + 2),
            ("al", "medio", "día" | "dia") => return fixed(12, i + 3),
            ("a", "medianoche", _) => return fixed(24, i + 2),
            ("a", "la", "medianoche") => return fixed(24, i + 3),
            _ => {}
        }
        let (at, asked) = match (self.get(i), self.get(i + 1)) {
            ("a", "las" | "la") => (i + 2, true),
            ("las" | "la", _) if !matches!(self.before(i), "a" | "de") => (i + 1, false),
            _ => (i, false),
        };
        let word = self.get(at);
        let digits = word.find(|c: char| !c.is_ascii_digit() && c != ':' && !(c == '.' && asked)).unwrap_or(word.len());
        let (n, suffix) = word.split_at(digits);
        let n = n.trim_end_matches('.').replace('.', ":");
        let colon = n.contains(':');
        let (mut hour, mut minute) = match n.split_once(':') {
            Some((h, m)) if m.len() == 2 => (h.parse::<u16>().ok()?, m.parse::<u16>().ok()?),
            Some(_) => return None,
            None => (n.parse().ok().or_else(|| number_word(word))?, 0),
        };
        let mut to = at + 1;
        let mut half = match suffix.replace('.', "").as_str() {
            "am" => Some(false),
            "pm" => Some(true),
            "h" | "hrs" if colon || asked => None,
            "" => None,
            _ if number_word(word).is_some() => None,
            _ => return None,
        };
        if asked && !colon {
            let extra = |k: usize| match self.get(k) {
                "media" => Some(30),
                "cuarto" => Some(15),
                _ => self.small(k).filter(|m| *m < 60 && unit(self.get(k + 1)).is_none()),
            };
            match (self.get(to), extra(to + 1)) {
                ("y", Some(m)) => (minute, to) = (m, to + 2),
                ("menos", Some(m)) if m > 0 && hour > 0 => (hour, minute, to) = (if hour == 1 { 12 } else { hour - 1 }, 60 - m, to + 2),
                _ => {}
            }
        }
        if half.is_none() {
            if let Some((pm, used)) = self.half(to) {
                (half, to) = (Some(pm), to + used);
            }
        }
        if (colon || asked) && matches!(self.get(to), "h" | "hs" | "hrs" | "horas") {
            to += 1;
        }
        if self.get(to) == "en" && self.get(to + 1) == "punto" {
            to += 2;
        }
        if hour > 23 || minute > 59 || (half.is_some() && !(1..=12).contains(&hour)) {
            return None;
        }
        if !(colon || asked || half.is_some() || self.part(to).is_some_and(|p| !p.2)) {
            return None;
        }
        match half {
            Some(true) if hour < 12 => hour += 12,
            Some(false) if hour == 12 => hour = 0,
            _ => {}
        }
        // "9:00" es la hora de 24; "a las 9:00", como se dice hablando.
        let vague = half.is_none() && (asked || !colon) && (1..=12).contains(&hour) && !n.starts_with('0');
        Some(Moment { span: (i, to), hour, minute, vague })
    }

    /// Un día que empieza justo en `i`. `Err(())`: habla de fechas de un modo que no se sabe interpretar.
    fn day(&self, i: usize) -> Result<Option<(Day, Span)>, ()> {
        let w = |k: usize| self.get(i + k);
        let some = |d, n: usize| Ok(Some((d, (i, i + n))));
        // Repeticiones: no existen aquí, y crear solo la primera sería engañar.
        if w(0) == "cada" && (weekday(w(1)).is_some() || is_day(w(1)) || unit(w(1)).is_some() || matches!(w(1), "semana" | "mes" | "año" | "mañana" | "tarde" | "noche") || self.small(i + 1).is_some()) {
            return Err(());
        }
        if (w(0) == "todos" && w(1) == "los" && (weekday(w(2)).is_some() || is_day(w(2)))) || (w(0) == "todas" && w(1) == "las" && matches!(w(2), "mañanas" | "tardes" | "noches")) {
            return Err(());
        }
        if w(0) == "los" && weekday(w(1)).is_some() && !matches!(self.before(i), "de" | "a") {
            return Err(());
        }
        let own = !matches!(self.before(i), "de" | "del" | "al");
        let period = |s: &str| matches!(s, "semana" | "mes" | "año");
        if own && ((w(0) == "la" || w(0) == "el") && (is_next(w(1)) && period(w(2)) || period(w(1)) && (is_next(w(2)) || (w(2), w(3)) == ("que", "viene")))) {
            return Err(());
        }
        if own && matches!(w(0), "el" | "este") && (w(1), w(2), w(3)) == ("fin", "de", "semana") {
            return Err(());
        }
        match w(0) {
            "hoy" => return some(Day::Offset(0), 1),
            "pasado" if w(1) == "mañana" => return some(Day::Offset(2), 2),
            "mañana" if !matches!(self.before(i), "la" | "esta" | "pasado") => return some(Day::Offset(1), 1),
            _ => {}
        }
        let count = match (w(0), w(1)) {
            ("en", _) => 1,
            ("dentro", "de") => 2,
            _ => 0,
        };
        if count > 0 {
            if let Some(n) = self.small(i + count).filter(|n| *n < 1000) {
                match w(count + 1) {
                    d if is_day(d) => return some(Day::Offset(n as u64), count + 2),
                    "semana" | "semanas" => return some(Day::Offset(n as u64 * 7), count + 2),
                    "mes" | "meses" | "año" | "años" => return Err(()),
                    _ => {}
                }
            }
            return Ok(None);
        }
        // [el] [próximo] viernes [próximo] [2 [de enero]] · [el] [día] 2 de enero · el 2/1
        let mut k = 0;
        let article = matches!(w(0), "el" | "este");
        k += article as usize;
        k += is_next(w(k)) as usize;
        let named = weekday(w(k)).filter(|_| if k == 0 { !matches!(self.before(i), "a" | "de" | "del" | "al" | "los" | "el" | "este") } else { self.before(i) != "de" });
        if let Some(d) = named {
            k += 1;
            if is_next(w(k)) {
                k += 1;
            } else if (w(k), w(k + 1)) == ("que", "viene") {
                k += 2;
            }
            if self.date(i + k).is_none() {
                return some(Day::Weekday(d), k);
            }
        } else if k == 0 && matches!(self.before(i), "el" | "este" | "día" | "dia") {
            // Ya se probó desde el artículo.
            return Ok(None);
        }
        let marked = article || is_day(w(k));
        k += is_day(w(k)) as usize;
        if let Some((d, to)) = self.date(i + k) {
            return Ok(Some((d, (i, to))));
        }
        // "el 2/1": sin el artículo podría ser una fracción.
        if let Some((d, m)) = w(k).split_once('/').filter(|_| marked) {
            let (m, y) = m.split_once('/').map_or((m, None), |(m, y)| (m, y.parse::<u16>().ok()));
            if let (Ok(day), Ok(month)) = (d.parse(), m.parse()) {
                return some(Day::Date { day, month, year: y.map(|y| if y < 100 { y + 2000 } else { y }) }, k + 1);
            }
        }
        // "el 5 a las 9": falta el mes.
        if marked && self.small(i + k).is_some() && !self.get(i + k).contains(':') && self.moment(i + k).is_none() && unit(self.get(i + k + 1)).is_none() {
            return Err(());
        }
        Ok(None)
    }
    /// "2 de enero [de 2027]"
    fn date(&self, i: usize) -> Option<(Day, usize)> {
        let day = if self.get(i) == "primero" { 1 } else { self.small(i)? };
        let month = month(self.get(i + 2)).filter(|_| self.get(i + 1) == "de")?;
        let year = self.get(i + 4).parse::<u16>().ok().filter(|y| self.get(i + 3) == "de" && *y > 2000);
        Some((Day::Date { day, month, year }, i + if year.is_some() { 5 } else { 3 }))
    }
}

/// Horas posibles contadas desde el comienzo del día; de 24 en adelante ya es la madrugada siguiente.
fn hours(m: &Moment, part: Option<Part>) -> Vec<u16> {
    let h = m.hour;
    match part {
        Some(Part::Dawn) => vec![h % 12],
        Some(Part::Morning) => vec![h],
        Some(Part::Noon) => vec![if h < 5 { h + 12 } else { h }],
        Some(Part::Afternoon) => vec![if h < 12 { h + 12 } else { h }],
        Some(Part::Night) => vec![match h {
            12 => 24,
            0..=4 => h + 24,
            5..=11 => h + 12,
            _ => h,
        }],
        None if m.vague => vec![h, h + 12],
        None => vec![h],
    }
}

/// `offset` días después de hoy, a mediodía: lejos de los cambios de horario.
fn date_after(today: &Local, offset: u64) -> Option<Local> {
    to_unix(&Local { hour: 12, minute: 0, second: 0, ..*today }).map(|t| to_local(t + offset * 86_400))
}

fn due(day: Option<Day>, m: &Moment, part: Option<Part>, now: u64) -> Option<u64> {
    let today = to_local(now);
    let list = hours(m, part);
    let at = |offset: u64, h: u16| {
        let d = date_after(&today, offset + (h / 24) as u64)?;
        to_unix(&Local { hour: h % 24, minute: m.minute, second: 0, ..d })
    };
    let first = |offset: u64| list.iter().filter_map(|h| at(offset, *h)).filter(|t| *t > now).min();
    // Otro día, "a las 5" suele ser de la tarde y "a las 9" de la mañana.
    let usual = if m.vague && part.is_none() && m.hour < 7 { m.hour + 12 } else { list[0] };
    match day {
        // Lo próximo que ocurra.
        None => list.iter().flat_map(|h| [at(0, h % 24), at(1, h % 24)]).flatten().filter(|t| *t > now).min(),
        Some(Day::Offset(0)) => first(0),
        Some(Day::Offset(n)) => at(n, usual),
        Some(Day::Weekday(w)) => match (7 + w - today.weekday % 7) % 7 {
            0 => first(0).or_else(|| at(7, usual)),
            n => at(n as u64, usual),
        },
        Some(Day::Date { day, month, year }) => {
            if (day, month) == (today.day, today.month) && year.is_none_or(|y| y == today.year) {
                return first(0);
            }
            let on = |year: u16| {
                let d = to_unix(&Local { year, month, day, hour: 12, minute: 0, second: 0, weekday: 0 })?;
                let d = to_local(d + (usual / 24) as u64 * 86_400);
                to_unix(&Local { hour: usual % 24, minute: m.minute, second: 0, ..d }).filter(|t| *t > now)
            };
            match year {
                Some(y) => on(y),
                None => on(today.year).or_else(|| on(today.year + 1)),
            }
        }
    }
}

/// Lo que queda al quitar los tramos ya entendidos, sin las preposiciones que quedan colgando.
fn rest(raw: &[&str], spans: &[Span]) -> String {
    let mut v: Vec<&str> = raw.iter().enumerate().filter(|(i, _)| !spans.iter().any(|s| (s.0..s.1).contains(i))).map(|(_, w)| *w).collect();
    let is = |w: &str, list: &[&str]| list.contains(&w.to_lowercase().trim_matches([',', '.', ';', ':']));
    if v.first().is_some_and(|w| is(w, &["recuérdame", "recuerdame"])) {
        v.remove(0);
    }
    // "en 10 min para sacar el pan" -> "sacar el pan"
    while v.first().is_some_and(|w| is(w, &["para", "de", "que", "a", "y", ""])) {
        v.remove(0);
    }
    while v.last().is_some_and(|w| is(w, &["para", "de", "que", "a", "y", "en", "por", ""])) {
        v.pop();
    }
    v.join(" ").trim_matches([',', ';', ' ']).to_owned()
}

pub fn parse(input: &str, now: u64) -> Option<Entry> {
    let raw: Vec<&str> = input.split_whitespace().collect();
    let words = Words(raw.iter().map(|w| w.to_lowercase().trim_matches(|c: char| !c.is_alphanumeric()).to_owned()).collect());
    let n = raw.len();
    let timer = |(secs, span): (f64, Span)| (secs <= MAX_SECS as f64).then(|| Entry::Timer { secs: secs.round() as u64, text: rest(&raw, &[span]) });

    let duration = (0..n).find_map(|i| words.duration(i));
    // "en 10 min …" al empezar no deja dudas, diga lo que diga después.
    if let Some(d) = duration.filter(|d| d.1 .0 == 0 && matches!(words.get(0), "en" | "dentro")) {
        return timer(d);
    }
    let mut days = Vec::new();
    for i in 0..n {
        days.extend(words.day(i).ok()?);
    }
    let gap = |a: Span, b: Span| if a.0 >= b.1 { a.0 - b.1 } else { b.0.saturating_sub(a.1) };
    let mut moment = (0..n).find_map(|i| words.moment(i));
    if moment.is_none() {
        // "mañana 9 dentista": el número pegado al día es la hora.
        moment = days.iter().find_map(|(_, s)| {
            let hour = words.get(s.1).parse::<u16>().ok().filter(|h| *h < 24 && unit(words.get(s.1 + 1)).is_none())?;
            Some(Moment { span: (s.1, s.1 + 1), hour, minute: 0, vague: (1..=12).contains(&hour) })
        });
    }
    if let Some(m) = moment {
        // De varios días mencionados manda el más cercano a la hora: "boletos para el viernes, mañana 9:00".
        let day = days.iter().filter(|(_, s)| s.1 <= m.span.0 || s.0 >= m.span.1).min_by_key(|(_, s)| gap(*s, m.span)).copied();
        if let Some((Day::Weekday(_), s)) = day {
            // "viernes 2 10:00": ese 2 es una fecha a medias.
            if s.1 != m.span.0 && words.get(s.1).parse::<u16>().is_ok_and(|d| d < 32) && unit(words.get(s.1 + 1)).is_none() {
                return None;
            }
        }
        let anchors = [Some(m.span), day.map(|d| d.1)];
        let part = (0..n)
            .filter_map(|i| words.part(i).map(|(p, to, today)| (p, (i, to), today)))
            .filter(|(_, s, _)| s.1 <= m.span.0 || s.0 >= m.span.1)
            .find(|(_, s, today)| *today || anchors.iter().flatten().any(|a| s.0 == a.1 || s.1 == a.0));
        let on = day.map(|d| d.0).or(part.filter(|p| p.2).map(|_| Day::Offset(0)));
        let due = due(on, &m, part.map(|p| p.0), now)?;
        let spans: Vec<Span> = [Some(m.span), day.map(|d| d.1), part.map(|p| p.1)].into_iter().flatten().collect();
        return Some(Entry::Reminder { due, text: rest(&raw, &spans) });
    }
    if let Some(d) = duration {
        // "mañana 30 min de yoga" no es una cuenta que empiece ya; "30 min estudiar para el lunes", sí.
        return if days.iter().all(|(_, s)| d.1 .0 == 0 && s.0 > d.1 .1) { timer(d) } else { None };
    }
    // Un número suelto al principio: minutos.
    let minutes: u64 = words.get(0).parse().ok().filter(|_| days.is_empty())?;
    (1..=MAX_SECS / 60).contains(&minutes).then(|| Entry::Timer { secs: minutes * 60, text: rest(&raw, &[(0, 1)]) })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn timer(s: &str) -> (u64, String) {
        match parse(s, 1_798_570_000) {
            Some(Entry::Timer { secs, text }) => (secs, text),
            o => panic!("{s}: {o:?}"),
        }
    }
    /// Martes 29 de diciembre de 2026. Devuelve (mes, día, hora, minuto, texto).
    fn from(hour: u16, s: &str) -> (u16, u16, u16, u16, String) {
        let now = to_unix(&Local { year: 2026, month: 12, day: 29, weekday: 0, hour, minute: 0, second: 0 }).unwrap();
        match parse(s, now) {
            Some(Entry::Reminder { due, text }) => {
                let l = to_local(due);
                (l.month, l.day, l.hour, l.minute, text)
            }
            o => panic!("{s}: {o:?}"),
        }
    }
    fn at(s: &str) -> (u16, u16, bool, String) {
        let (_, d, h, m, t) = from(14, s);
        (h, m, d != 29, t)
    }
    #[test]
    fn duraciones() {
        for (s, secs, text) in [
            ("25", 1500, ""),
            ("10 min té verde", 600, "té verde"),
            ("Sacar el pan en 10min", 600, "Sacar el pan"),
            ("1 h 30 estudiar", 5400, "estudiar"),
            ("1.5h", 5400, ""),
            ("1h30", 5400, ""),
            ("1h30m siesta", 5400, "siesta"),
            ("90 s plancha", 90, "plancha"),
            ("en 20 minutos para salir", 1200, "salir"),
            ("45 descanso", 2700, "descanso"),
            ("en 1 hora y 30 minutos pan", 5400, "pan"),
            ("1 hora y media pan", 5400, "pan"),
            ("hora y media", 5400, ""),
            ("hora y media lavadora", 5400, "lavadora"),
            ("en media hora salir", 1800, "salir"),
            ("una hora", 3600, ""),
            ("media hora siesta", 1800, "siesta"),
            ("dentro de un cuarto de hora horno", 900, "horno"),
            ("2 horas y cuarto", 8100, ""),
            ("diez minutos", 600, ""),
            ("30 min estudiar para el lunes", 1800, "estudiar para el lunes"),
            ("en 10 min salir a las 5", 600, "salir a las 5"),
        ] {
            assert_eq!(timer(s), (secs, text.into()), "{s}");
        }
    }
    #[test]
    fn horas() {
        assert_eq!(at("17:30 llamar a Ana"), (17, 30, false, "llamar a Ana".into()));
        assert_eq!(at("Llamar a Ana a las 5 pm"), (17, 0, false, "Llamar a Ana".into()));
        assert_eq!(at("9:00 junta"), (9, 0, true, "junta".into()));
        assert_eq!(at("mañana 18:00 cena"), (18, 0, true, "cena".into()));
        assert_eq!(at("mañana a las 9 dentista"), (9, 0, true, "dentista".into()));
        assert_eq!(at("mañana 9 dentista"), (9, 0, true, "dentista".into()));
        assert_eq!(at("cenar mañana a las 8pm"), (20, 0, true, "cenar".into()));
        assert_eq!(at("12 am dormir"), (0, 0, true, "dormir".into()));
        assert_eq!(at("a las 5 p. m. junta"), (17, 0, false, "junta".into()));
        assert_eq!(at("17:30 hrs junta"), (17, 30, false, "junta".into()));
    }
    /// La duración de lo que se va a hacer no es cuánto falta.
    #[test]
    fn la_hora_manda_sobre_la_duracion() {
        assert_eq!(at("17:30 junta de 30 min"), (17, 30, false, "junta de 30 min".into()));
        assert_eq!(at("mañana 9:00 llamar 10 min a Ana"), (9, 0, true, "llamar 10 min a Ana".into()));
        assert_eq!(at("yoga 1 hora a las 6"), (18, 0, false, "yoga 1 hora".into()));
    }
    #[test]
    fn partes_del_dia() {
        for (hour, s, day, h, m, text) in [
            (7, "a las 9 de la noche cenar", 29, 21, 0, "cenar"),
            (7, "a las 5 de la tarde junta", 29, 17, 0, "junta"),
            (7, "a las 8 de la mañana pastilla", 29, 8, 0, "pastilla"),
            (14, "a las 8 de la mañana pastilla", 30, 8, 0, "pastilla"),
            (14, "tomar pastilla a las 8 de la noche", 29, 20, 0, "tomar pastilla"),
            (14, "9 de la noche cenar", 29, 21, 0, "cenar"),
            (14, "a las 5 junta", 29, 17, 0, "junta"),
            (22, "a las 7 correr", 30, 7, 0, "correr"),
            (14, "a las 5 y media de la tarde junta", 29, 17, 30, "junta"),
            (14, "a las cinco menos cuarto té", 29, 16, 45, "té"),
            (14, "a las 7.30 cena", 29, 19, 30, "cena"),
            (14, "mañana a las 5 junta", 30, 17, 0, "junta"),
            (14, "mañana por la mañana a las 6 correr", 30, 6, 0, "correr"),
            (14, "mañana a las 7:30 de la noche cine", 30, 19, 30, "cine"),
            (14, "esta noche a las 9 película", 29, 21, 0, "película"),
            (14, "película esta noche a las 12", 30, 0, 0, "película"),
            (9, "comer al mediodía", 29, 12, 0, "comer"),
            (14, "a las 12 del mediodía comer", 30, 12, 0, "comer"),
            (14, "a la 1 de la madrugada", 30, 1, 0, ""),
        ] {
            let r = from(hour, s);
            assert_eq!((r.1, r.2, r.3, r.4.as_str()), (day, h, m, text), "{s}");
        }
    }
    #[test]
    fn dias() {
        for (s, month, day, h, text) in [
            ("pasado mañana 9:00 dentista", 12, 31, 9, "dentista"),
            ("hoy a las 6 súper", 12, 29, 18, "súper"),
            ("viernes 10:00 junta", 1, 1, 10, "junta"),
            ("el viernes a las 5 de la tarde junta", 1, 1, 17, "junta"),
            ("junta el próximo lunes a las 9", 1, 4, 9, "junta"),
            ("martes 10:00 basura", 1, 5, 10, "basura"),
            ("martes 16:00 basura", 12, 29, 16, "basura"),
            ("5 de enero 10:00 dentista", 1, 5, 10, "dentista"),
            ("dentista el martes 5 de enero a las 10", 1, 5, 10, "dentista"),
            ("el 5/1 10:00 dentista", 1, 5, 10, "dentista"),
            ("en 3 días a las 9 renovar", 1, 1, 9, "renovar"),
            ("comprar boletos para el viernes mañana 9:00", 12, 30, 9, "comprar boletos para el viernes"),
            ("17:30 el periódico del domingo", 12, 29, 17, "el periódico del domingo"),
            ("17:30 reporte de la semana", 12, 29, 17, "reporte de la semana"),
            ("17:30 comprar 1/2 kilo de pan", 12, 29, 17, "comprar 1/2 kilo de pan"),
        ] {
            let r = from(14, s);
            assert_eq!((r.0, r.1, r.2, r.4.as_str()), (month, day, h, text), "{s}");
        }
    }
    /// Lo que no se sabe interpretar se pregunta; no se agenda otra cosa.
    #[test]
    fn mejor_preguntar() {
        let now = to_unix(&Local { year: 2026, month: 12, day: 29, weekday: 0, hour: 14, minute: 0, second: 0 }).unwrap();
        for s in [
            "", "   ", "comprar pan", "0", "25:99", "999999", "a las ñ", "999999 h x", "mañana", "mañana comprar pan", "mañana 30 min yoga", "hoy 9:00 junta", "cada 8 horas pastilla",
            "todos los días 9:00 pastilla", "los lunes 10:00 junta", "la próxima semana 9:00 junta", "el fin de semana a las 9 pintar", "viernes 2 10:00 junta", "el 5 a las 9 junta", "el 31 de febrero 9:00 x",
            "en 2 meses 9:00 x",
        ] {
            assert_eq!(parse(s, now), None, "{s}");
        }
    }
    #[test]
    fn cualquier_texto_sin_panico() {
        let bits = ["a", "la", "las", "9", "24", "y", "media", "menos", "cuarto", "mañana", "pasado", "de", "el", "viernes", "5", "enero", "en", "días", "esta", "noche", "1/2/3", "::", "9:3", "😀", "h", "pm", "p.", "m.", "1h", "."];
        let mut seed = 7u32;
        for _ in 0..20_000 {
            let mut next = || {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 16) as usize
            };
            let s: Vec<&str> = (0..next() % 8).map(|_| bits[next() % bits.len()]).collect();
            if let Some(Entry::Reminder { due, .. }) = parse(&s.join(" "), 1_798_570_000) {
                assert!(due > 1_798_570_000, "{s:?}");
            }
        }
    }
}
