//! Lector de iCalendar (RFC 5545) para archivos ajenos: todo lo que entra tiene tope y lo que no se entiende se
//! salta y se anota, sin inventar fechas.
use crate::{
    iana::{IANA, WINDOWS},
    link::{self, Join},
    rule::{parse_stamp, Budget, Rule},
    time::{civil, Zone, DAY},
};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::Arc,
};

pub const MAX_BYTES: usize = 10 * 1024 * 1024;
const MAX_LINE: usize = 64 * 1024;
const MAX_RAW: usize = 50_000;
const MAX_DATES: usize = 5_000;
const MAX_ZONES: usize = 200;
const MAX_CHANGES: usize = 64;
const MAX_DEPTH: usize = 32;
const MAX_FOUND: usize = 200_000;
/// Lo que se entrega por calendario.
pub const MAX_EVENTS: usize = 2_000;
const MAX_DAYS: u64 = 20_000_000;
const MAX_SPAN: i64 = 400 * DAY;

/// Un evento ya situado en el tiempo. Segundos UTC desde 1970; los de todo el día van de medianoche a medianoche local.
#[derive(Clone, Debug, PartialEq)]
pub struct CalEvent {
    /// Estable entre actualizaciones; distinto en cada repetición.
    pub id: u64,
    /// `CalendarSource::id`.
    pub source: u64,
    pub title: Arc<str>,
    pub place: Arc<str>,
    pub start: u64,
    pub end: u64,
    pub all_day: bool,
    pub join: Option<Join>,
}

/// Por qué lo que se muestra podría no ser todo o no ser exacto.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Warning {
    TooBig,
    UnknownZone,
    UnknownRule,
}
impl std::fmt::Display for Warning {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Warning::TooBig => "El calendario es muy grande: faltan eventos.",
            Warning::UnknownZone => "Un evento usa una zona horaria desconocida: se muestra con la hora de esta PC.",
            Warning::UnknownRule => "Un evento se repite de una forma que Islet no entiende: solo se muestra la primera vez.",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Date,
    Utc,
    Floating,
    Zone(u16),
}
/// Hora tal como la escribe el archivo, en segundos de su propia zona.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stamp {
    at: i64,
    kind: Kind,
}
#[derive(Clone, Copy, Debug)]
enum End {
    At(Stamp),
    After(i64),
}
#[derive(Debug)]
struct Raw {
    uid: u64,
    sequence: i64,
    start: Stamp,
    end: Option<End>,
    rule: Option<Rule>,
    skipped: Vec<Stamp>,
    extra: Vec<Stamp>,
    replaces: Option<Stamp>,
    cancelled: bool,
    title: Arc<str>,
    place: Arc<str>,
    join: Option<Join>,
}
#[derive(Default)]
struct Draft {
    uid: String,
    sequence: i64,
    start: Option<Stamp>,
    end: Option<End>,
    rule: Option<String>,
    skipped: Vec<Stamp>,
    extra: Vec<Stamp>,
    replaces: Option<Stamp>,
    cancelled: bool,
    title: String,
    place: String,
    /// (prioridad del campo, enlace)
    join: Option<(u8, Join)>,
}
/// STANDARD o DAYLIGHT de un VTIMEZONE.
#[derive(Clone, Debug, Default)]
struct Change {
    start: Option<i64>,
    from: Option<i64>,
    to: Option<i64>,
    rule: Option<String>,
    extra: Vec<i64>,
}
#[derive(Debug, Default)]
pub struct Calendar {
    pub name: Option<String>,
    events: Vec<Raw>,
    /// TZID en el orden en que aparecen; `Kind::Zone` apunta aquí.
    names: Vec<String>,
    zones: HashMap<String, Vec<Change>>,
    warnings: BTreeSet<Warning>,
}
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Calendar,
    Event,
    Zone,
    Change,
    Other(u64),
}

/// FNV-1a: la misma huella en cada arranque, porque los avisos ya dados se guardan.
pub fn hash(parts: &[&[u8]]) -> u64 {
    parts.iter().flat_map(|p| p.iter().chain(&[0xFF])).fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3))
}

/// Une las líneas plegadas. Se hace sobre bytes porque el pliegue puede caer a mitad de una letra.
fn each_line(data: &[u8], mut f: impl FnMut(&str) -> bool) {
    let mut line: Vec<u8> = Vec::new();
    let mut flush = |line: &mut Vec<u8>| {
        let go = line.is_empty()
            || match std::str::from_utf8(line) {
                Ok(s) => f(s),
                // Programas viejos exportan en Latin-1; si es UTF-8 cortado por el tope, se ve igual de mal pero no falla.
                Err(_) => f(&line.iter().map(|b| *b as char).collect::<String>()),
            };
        line.clear();
        go
    };
    for l in data.split(|b| *b == b'\n') {
        let l = l.strip_suffix(b"\r").unwrap_or(l);
        let more = match l.split_first() {
            Some((b' ' | b'\t', rest)) => rest,
            _ => {
                if !flush(&mut line) {
                    return;
                }
                l
            }
        };
        let room = MAX_LINE - line.len();
        line.extend_from_slice(&more[..more.len().min(room)]);
    }
    flush(&mut line);
}
/// NOMBRE;PARAM="a:b":valor
fn split_line(l: &str) -> Option<(&str, &str, &str)> {
    let mut quoted = false;
    let colon = l.bytes().position(|b| {
        quoted ^= b == b'"';
        b == b':' && !quoted
    })?;
    let (head, value) = (&l[..colon], &l[colon + 1..]);
    let (name, params) = head.split_once(';').unwrap_or((head, ""));
    Some((name.trim(), params, value))
}
fn param<'a>(params: &'a str, name: &str) -> Option<&'a str> {
    let mut quoted = false;
    params
        .split(|c| {
            quoted ^= c == '"';
            c == ';' && !quoted
        })
        .filter_map(|p| p.split_once('='))
        .find(|p| p.0.trim().eq_ignore_ascii_case(name))
        .map(|p| p.1.trim().trim_matches('"'))
}
fn unescape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match c {
            '\\' => match it.next() {
                Some('n' | 'N') => o.push('\n'),
                Some(c) => o.push(c),
                None => {}
            },
            c => o.push(c),
        }
    }
    o
}
/// Una sola línea, sin caracteres de control ni marcas que inviertan el texto.
pub fn clean(s: &str, max: usize) -> String {
    let mut o = String::new();
    for w in s.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()) {
        if !o.is_empty() {
            o.push(' ');
        }
        o.extend(w.chars().filter(|c| !matches!(*c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{FEFF}')));
        if o.len() > max * 4 {
            break;
        }
    }
    match o.char_indices().nth(max) {
        Some((i, _)) => o[..i].trim_end().to_owned() + "…",
        None => o.trim_end().to_owned(),
    }
}
/// "-PT15M", "P1DT2H", "P2W" en segundos.
fn duration(s: &str) -> Option<i64> {
    let s = s.trim();
    let (sign, s) = match s.strip_prefix('-') {
        Some(r) => (-1, r),
        None => (1, s.strip_prefix('+').unwrap_or(s)),
    };
    let (mut total, mut n, mut digits, mut time) = (0i64, 0i64, false, false);
    for c in s.strip_prefix(['P', 'p'])?.chars() {
        let unit = match c.to_ascii_uppercase() {
            'T' if !time && !digits => {
                time = true;
                continue;
            }
            c @ '0'..='9' => {
                n = n.checked_mul(10)?.checked_add(c as i64 - '0' as i64)?;
                digits = true;
                continue;
            }
            'W' => 7 * DAY,
            'D' => DAY,
            'H' if time => 3600,
            'M' if time => 60,
            'S' if time => 1,
            _ => return None,
        };
        if !digits {
            return None;
        }
        total = total.checked_add(n.checked_mul(unit)?)?;
        (n, digits) = (0, false);
    }
    (!digits).then_some(sign * total)
}
/// "+0200", "-033000"
fn offset(s: &str) -> Option<i64> {
    let s = s.trim();
    let (sign, d) = match s.as_bytes().first()? {
        b'-' => (-1, &s[1..]),
        b'+' => (1, &s[1..]),
        _ => (1, s),
    };
    if !matches!(d.len(), 4 | 6) || !d.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n = |i: usize| d[i..i + 2].parse::<i64>().unwrap_or(0);
    let t = n(0) * 3600 + n(2) * 60 + if d.len() == 6 { n(4) } else { 0 };
    (t < DAY).then_some(sign * t)
}

impl Calendar {
    /// `None`: no es un calendario. Lo que terminó antes de `since` (UTC) no se guarda.
    pub fn parse(data: &[u8], since: i64) -> Option<Self> {
        let data = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
        let mut c = Self::default();
        if data.len() > MAX_BYTES {
            c.warnings.insert(Warning::TooBig);
        }
        let mut stack: Vec<Part> = Vec::new();
        let (mut found, mut cancel_all) = (false, false);
        let mut draft = Draft::default();
        let (mut zone, mut changes, mut change) = (String::new(), Vec::new(), Change::default());
        each_line(&data[..data.len().min(MAX_BYTES)], |line| {
            let Some((name, params, value)) = split_line(line) else { return true };
            let name = name.to_ascii_uppercase();
            match name.as_str() {
                "BEGIN" | "END" => {
                    let what = value.trim().to_ascii_uppercase();
                    let part = match (what.as_str(), stack.last()) {
                        ("VCALENDAR", _) => Part::Calendar,
                        ("VEVENT", _) => Part::Event,
                        ("VTIMEZONE", _) => Part::Zone,
                        ("STANDARD" | "DAYLIGHT", _) => Part::Change,
                        _ => Part::Other(hash(&[what.as_bytes()])),
                    };
                    if name == "BEGIN" {
                        if stack.len() >= MAX_DEPTH {
                            return false;
                        }
                        match part {
                            Part::Calendar => found = true,
                            Part::Event => draft = Draft::default(),
                            Part::Zone => (zone, changes) = (String::new(), Vec::new()),
                            Part::Change => change = Change::default(),
                            Part::Other(_) => {}
                        }
                        stack.push(part);
                        return true;
                    }
                    let Some(at) = stack.iter().rposition(|p| *p == part) else { return true };
                    stack.truncate(at);
                    match part {
                        Part::Event => {
                            if let Some(e) = c.finish(std::mem::take(&mut draft), since) {
                                if c.events.len() >= MAX_RAW {
                                    c.warnings.insert(Warning::TooBig);
                                    return false;
                                }
                                c.events.push(e);
                            }
                        }
                        Part::Change if changes.len() < MAX_CHANGES => changes.push(std::mem::take(&mut change)),
                        Part::Zone if c.zones.len() < MAX_ZONES && !zone.is_empty() => {
                            c.zones.insert(std::mem::take(&mut zone), std::mem::take(&mut changes));
                        }
                        _ => {}
                    }
                    return true;
                }
                _ => {}
            }
            match stack.last() {
                Some(Part::Calendar) => match name.as_str() {
                    "X-WR-CALNAME" => c.name = Some(clean(&unescape(value), 80)).filter(|n| !n.is_empty()),
                    // Una invitación anulada que se guardó como archivo.
                    "METHOD" => cancel_all = value.trim().eq_ignore_ascii_case("CANCEL"),
                    _ => {}
                },
                Some(Part::Event) => c.property(&mut draft, &name, params, value),
                Some(Part::Zone) if name == "TZID" => zone = value.trim().trim_matches('"').to_owned(),
                Some(Part::Change) => match name.as_str() {
                    "DTSTART" => change.start = parse_stamp(value).map(|s| s.0),
                    "TZOFFSETFROM" => change.from = offset(value),
                    "TZOFFSETTO" => change.to = offset(value),
                    "RRULE" => change.rule = Some(value.to_owned()),
                    "RDATE" => change.extra.extend(value.split(',').take(MAX_CHANGES.saturating_sub(change.extra.len())).filter_map(parse_stamp).map(|s| s.0)),
                    _ => {}
                },
                _ => {}
            }
            true
        });
        if !found {
            return None;
        }
        if cancel_all {
            c.events.clear();
        }
        c.newest();
        Some(c)
    }

    fn stamp(&mut self, params: &str, value: &str) -> Option<Stamp> {
        let (at, date, utc) = parse_stamp(value)?;
        let kind = match param(params, "TZID") {
            _ if date => Kind::Date,
            _ if utc => Kind::Utc,
            None | Some("") => Kind::Floating,
            Some(z) => match self.names.iter().position(|n| n == z) {
                Some(i) => Kind::Zone(i as u16),
                None if self.names.len() < MAX_ZONES => {
                    self.names.push(z.to_owned());
                    Kind::Zone(self.names.len() as u16 - 1)
                }
                None => {
                    self.warnings.insert(Warning::UnknownZone);
                    Kind::Floating
                }
            },
        };
        Some(Stamp { at, kind })
    }
    fn dates(&mut self, list: &mut Vec<Stamp>, params: &str, value: &str) {
        for v in value.split(',') {
            if list.len() >= MAX_DATES {
                self.warnings.insert(Warning::TooBig);
                return;
            }
            // Un PERIOD trae "inicio/fin": basta el inicio.
            list.extend(self.stamp(params, v.split('/').next().unwrap_or(v)));
        }
    }
    fn property(&mut self, d: &mut Draft, name: &str, params: &str, value: &str) {
        let rank = match name {
            "X-GOOGLE-CONFERENCE" => 0,
            "X-MICROSOFT-SKYPETEAMSMEETINGURL" | "X-MICROSOFT-ONLINEMEETINGEXTERNALLINK" => 1,
            "CONFERENCE" => 2,
            "URL" => 3,
            "LOCATION" => 4,
            "DESCRIPTION" => 5,
            _ => u8::MAX,
        };
        if rank < d.join.as_ref().map_or(u8::MAX, |j| j.0) {
            if let Some(j) = link::join(&unescape(value)) {
                d.join = Some((rank, j));
            }
        }
        match name {
            "UID" => d.uid = value.trim().to_owned(),
            "SEQUENCE" => d.sequence = value.trim().parse().unwrap_or(0),
            "DTSTART" => d.start = self.stamp(params, value),
            "DTEND" => d.end = self.stamp(params, value).map(End::At),
            "DURATION" => d.end = duration(value).map(End::After),
            "RRULE" => d.rule = Some(value.to_owned()),
            "EXDATE" => self.dates(&mut d.skipped, params, value),
            "RDATE" => self.dates(&mut d.extra, params, value),
            "RECURRENCE-ID" => d.replaces = self.stamp(params, value),
            "STATUS" => d.cancelled = value.trim().eq_ignore_ascii_case("CANCELLED"),
            "SUMMARY" => d.title = clean(&unescape(value), 300),
            "LOCATION" => d.place = clean(&unescape(value), 300),
            _ => {}
        }
    }
    fn finish(&mut self, d: Draft, since: i64) -> Option<Raw> {
        let start = d.start?;
        let rule = d.rule.as_deref().and_then(|r| {
            let r = Rule::parse(r, start.at);
            if r.is_none() {
                self.warnings.insert(Warning::UnknownRule);
            }
            r
        });
        if d.replaces.is_none() && d.extra.is_empty() {
            let last = match &rule {
                None => Some(start.at),
                Some(r) => r.until_utc(),
            };
            let long = match d.end {
                Some(End::At(e)) => e.at - start.at,
                Some(End::After(s)) => s,
                None => DAY,
            };
            // Dos días de margen: aquí aún no se conoce la zona.
            if last.is_some_and(|l| l + long.clamp(0, MAX_SPAN) + 2 * DAY < since) {
                return None;
            }
        }
        let uid = if d.uid.is_empty() { hash(&[d.title.as_bytes(), &start.at.to_le_bytes()]) } else { hash(&[d.uid.as_bytes()]) };
        let title = if d.title.is_empty() { "Sin título" } else { &d.title };
        Some(Raw {
            uid,
            sequence: d.sequence,
            start,
            end: d.end,
            rule,
            skipped: d.skipped,
            extra: d.extra,
            replaces: d.replaces,
            cancelled: d.cancelled,
            title: title.into(),
            place: d.place.as_str().into(),
            join: d.join.map(|j| j.1),
        })
    }
    /// El mismo evento repetido en el archivo: vale la revisión más alta y, a igualdad, la última.
    fn newest(&mut self) {
        let mut best: HashMap<(u64, Option<(i64, bool)>), usize> = HashMap::new();
        for (i, e) in self.events.iter().enumerate() {
            let key = (e.uid, e.replaces.map(|r| (r.at, r.kind == Kind::Date)));
            let b = best.entry(key).or_insert(i);
            if e.sequence >= self.events[*b].sequence {
                *b = i;
            }
        }
        let keep: HashSet<usize> = best.into_values().collect();
        let mut i = 0;
        self.events.retain(|_| {
            i += 1;
            keep.contains(&(i - 1))
        });
    }

    /// Todo lo que toca el intervalo [from, to) en UTC, por orden de inicio.
    pub fn expand(&self, source: u64, local: &Zone, from: i64, to: i64) -> (Vec<CalEvent>, Vec<Warning>) {
        let mut budget = Budget(MAX_DAYS);
        let mut warnings = self.warnings.clone();
        let zones: Vec<Option<Zone>> = self.names.iter().map(|n| self.resolve(n, from, to, &mut budget)).collect();
        let mut unknown = false;
        let mut to_utc = |s: Stamp| match s.kind {
            Kind::Utc => s.at,
            Kind::Date | Kind::Floating => local.to_utc(s.at),
            Kind::Zone(i) => match &zones[i as usize] {
                Some(z) => z.to_utc(s.at),
                None => {
                    unknown = true;
                    local.to_utc(s.at)
                }
            },
        };
        let mut replaced: HashMap<u64, Vec<Stamp>> = HashMap::new();
        let mut dropped = HashSet::new();
        for e in &self.events {
            match e.replaces {
                Some(r) => replaced.entry(e.uid).or_default().push(r),
                None if e.cancelled => {
                    dropped.insert(e.uid);
                }
                None => {}
            }
        }
        let mut found: Vec<(i64, i64, usize)> = Vec::new();
        for (i, e) in self.events.iter().enumerate() {
            if e.cancelled || dropped.contains(&e.uid) {
                continue;
            }
            let all_day = e.start.kind == Kind::Date;
            let start = to_utc(e.start);
            let long = match e.end {
                Some(End::At(s)) if all_day => (s.at.div_euclid(DAY) * DAY - e.start.at).max(DAY),
                Some(End::After(s)) if all_day => (s.div_euclid(DAY) * DAY).max(DAY),
                None if all_day => DAY,
                Some(End::At(s)) => to_utc(s) - start,
                Some(End::After(s)) => s,
                None => 0,
            }
            .clamp(0, MAX_SPAN);
            // (inicio UTC, día según el propio evento)
            let mut starts = BTreeSet::from([(start, e.start.at.div_euclid(DAY))]);
            if e.replaces.is_none() {
                if let Some(r) = &e.rule {
                    let days = ((from - long).div_euclid(DAY) - 2, to.div_euclid(DAY) + 2);
                    let zone = match e.start.kind {
                        Kind::Utc => None,
                        Kind::Zone(z) => Some(zones[z as usize].as_ref().unwrap_or(local)),
                        _ => Some(local),
                    };
                    let conv = |t| zone.map_or(t, |z| z.to_utc(t));
                    let add = |t: i64| {
                        starts.insert((conv(t), t.div_euclid(DAY)));
                    };
                    if !r.expand(e.start.at, days, conv, &mut budget, add) {
                        warnings.insert(Warning::TooBig);
                    }
                }
                starts.extend(e.extra.iter().map(|s| (to_utc(*s), s.at.div_euclid(DAY))));
                let (mut times, mut dates) = (HashSet::new(), HashSet::new());
                for s in e.skipped.iter().chain(replaced.get(&e.uid).into_iter().flatten()) {
                    if all_day || s.kind == Kind::Date {
                        dates.insert(s.at.div_euclid(DAY));
                    } else {
                        times.insert(to_utc(*s));
                    }
                }
                starts.retain(|(t, d)| !times.contains(t) && !dates.contains(d));
            }
            for (s, day) in starts {
                let (s, end) = if all_day { (local.to_utc(day * DAY), local.to_utc(day * DAY + long)) } else { (s, s + long) };
                if s < to && (end > from || s >= from) {
                    found.push((s, end, i));
                }
            }
            if found.len() > MAX_FOUND {
                warnings.insert(Warning::TooBig);
                break;
            }
        }
        if unknown {
            warnings.insert(Warning::UnknownZone);
        }
        found.sort_unstable();
        if found.len() > MAX_EVENTS {
            warnings.insert(Warning::TooBig);
            found.truncate(MAX_EVENTS);
        }
        let events = found.into_iter().map(|(start, end, i)| {
            let e = &self.events[i];
            CalEvent {
                id: hash(&[&e.uid.to_le_bytes(), &start.to_le_bytes()]),
                source,
                title: e.title.clone(),
                place: e.place.clone(),
                start: start.max(0) as u64,
                end: end.max(0) as u64,
                all_day: e.start.kind == Kind::Date,
                join: e.join.clone(),
            }
        });
        (events.collect(), warnings.into_iter().collect())
    }

    /// Primero lo que sabe Windows, que se actualiza cuando un país cambia de horario; si no, el VTIMEZONE del archivo.
    fn resolve(&self, name: &str, from: i64, to: i64, budget: &mut Budget) -> Option<Zone> {
        let years = (civil(from.div_euclid(DAY)).0 - 1, civil(to.div_euclid(DAY)).0 + 1);
        // "/mozilla.org/20050126_1/Europe/Berlin"
        let tails = std::iter::once(name).chain(name.match_indices('/').map(|(i, _)| &name[i + 1..]));
        let known = tails.take(8).find_map(windows_name).unwrap_or(name);
        Zone::windows(known, years).or_else(|| from_changes(self.zones.get(name)?, from - 400 * DAY, to + 400 * DAY, budget))
    }
}
fn windows_name(iana: &str) -> Option<&'static str> {
    let key = |s: &str| s.to_ascii_lowercase();
    let wanted = key(iana);
    IANA.binary_search_by(|e| key(e.0).cmp(&wanted)).ok().map(|i| WINDOWS[IANA[i].1 as usize])
}
fn from_changes(list: &[Change], from: i64, to: i64, budget: &mut Budget) -> Option<Zone> {
    let mut all: Vec<(i64, i64, i64)> = Vec::new();
    for c in list {
        let (Some(start), Some(before), Some(after)) = (c.start, c.from, c.to) else { continue };
        let mut add = |local: i64| all.push((local - before, after, before));
        add(start);
        c.extra.iter().for_each(|t| add(*t));
        if let Some(r) = c.rule.as_deref().and_then(|r| Rule::parse(r, start)) {
            // Si la regla ya terminó, importa su último cambio.
            let since = r.until_utc().map_or(from, |u| from.min(u - 400 * DAY));
            r.expand(start, (since.div_euclid(DAY), to.div_euclid(DAY)), |t| t - before, budget, add);
        }
    }
    all.sort_unstable();
    let base = all.first()?.2;
    Some(Zone { base, changes: all.into_iter().map(|(t, after, _)| (t, after)).collect() })
}

#[cfg(test)]
#[path = "ics_tests.rs"]
mod tests;
