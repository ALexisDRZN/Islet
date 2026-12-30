//! Rutas de las consultas y lectura de las respuestas. Todo lo que llega se trata como no confiable.
use crate::model::*;
use serde::Deserialize;

pub(crate) const GEO_HOST: &str = "geocoding-api.open-meteo.com";
pub(crate) const API_HOST: &str = "api.open-meteo.com";
const MAX_QUERY: usize = 80;

/// Lo escrito, separado: solo `name` se envía; lo que va tras la coma filtra aquí.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Query {
    pub name: String,
    pub hint: String,
}
impl Query {
    pub fn new(text: &str) -> Result<Self, WeatherError> {
        let clean: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(MAX_QUERY).collect();
        let (name, hint) = clean.split_once(',').unwrap_or((&clean, ""));
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.chars().filter(|c| c.is_alphanumeric()).count() < 2 {
            return Err(WeatherError::InvalidQuery);
        }
        Ok(Self { name, hint: fold(hint.trim()) })
    }
    pub fn path(&self) -> String {
        format!("/v1/search?name={}&count=10&language=es&format=json", encode(&self.name))
    }
}
/// Minúsculas y sin acentos, para comparar.
fn fold(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        })
        .collect()
}
fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub(crate) fn forecast_path(p: &Place) -> String {
    format!(
        "/v1/forecast?latitude={:.1}&longitude={:.1}\
         &current=temperature_2m,relative_humidity_2m,apparent_temperature,is_day,weather_code,wind_speed_10m\
         &hourly=temperature_2m,precipitation_probability,weather_code,is_day\
         &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max\
         &timezone=auto&timeformat=unixtime&forecast_days=7&forecast_hours=24",
        round_coord(p.lat),
        round_coord(p.lon)
    )
}

#[derive(Deserialize)]
struct RawSearch {
    #[serde(default)]
    results: Option<Vec<RawPlace>>,
    #[serde(default)]
    error: bool,
}
#[derive(Deserialize)]
struct RawPlace {
    name: Option<String>,
    admin1: Option<String>,
    country: Option<String>,
    latitude: Option<f64>,
    longitude: Option<f64>,
}
fn clean(s: Option<String>) -> String {
    s.unwrap_or_default().chars().filter(|c| !c.is_control()).take(80).collect::<String>().trim().to_owned()
}

pub(crate) fn parse_search(body: &[u8], q: &Query) -> Result<Vec<Place>, WeatherError> {
    let raw: RawSearch = serde_json::from_slice(body).map_err(|_| WeatherError::BadResponse)?;
    if raw.error {
        return Err(WeatherError::BadResponse);
    }
    let mut out: Vec<Place> = Vec::new();
    for r in raw.results.unwrap_or_default().into_iter().take(20) {
        let (Some(lat), Some(lon)) = (r.latitude, r.longitude) else { continue };
        // Se redondea aquí: la app nunca llega a guardar algo más fino.
        let p = Place { name: clean(r.name), region: clean(r.admin1), country: clean(r.country), lat: round_coord(lat), lon: round_coord(lon) };
        if !p.name.is_empty() && p.is_valid() && !out.contains(&p) {
            out.push(p);
        }
    }
    if !q.hint.is_empty() {
        let words: Vec<_> = q.hint.split([' ', ',']).filter(|w| !w.is_empty()).collect();
        let fits = |p: &Place| {
            let t = fold(&format!("{} {}", p.region, p.country));
            words.iter().all(|w| t.contains(w))
        };
        // Si el filtro no deja nada (p. ej. "EE. UU."), mejor mostrar todo que nada.
        if out.iter().any(fits) {
            out.retain(fits);
        }
    }
    Ok(out)
}

#[derive(Deserialize)]
struct RawForecast {
    utc_offset_seconds: i32,
    current: RawCurrent,
    #[serde(default)]
    hourly: RawHourly,
    #[serde(default)]
    daily: RawDaily,
}
#[derive(Deserialize)]
struct RawCurrent {
    time: i64,
    temperature_2m: Option<f64>,
    relative_humidity_2m: Option<f64>,
    apparent_temperature: Option<f64>,
    is_day: Option<f64>,
    weather_code: Option<f64>,
    wind_speed_10m: Option<f64>,
}
type Col = Vec<Option<f64>>;
#[derive(Deserialize, Default)]
#[serde(default)]
struct RawHourly {
    time: Vec<i64>,
    temperature_2m: Col,
    precipitation_probability: Col,
    weather_code: Col,
    is_day: Col,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct RawDaily {
    time: Vec<i64>,
    weather_code: Col,
    temperature_2m_max: Col,
    temperature_2m_min: Col,
    precipitation_probability_max: Col,
}

fn at(c: &Col, i: usize) -> Option<f64> {
    c.get(i).copied().flatten()
}
fn temp(v: Option<f64>) -> Option<f32> {
    v.filter(|t| (-120.0..=80.0).contains(t)).map(|t| t as f32)
}
fn percent(v: Option<f64>) -> Option<u8> {
    v.filter(|p| p.is_finite()).map(|p| p.clamp(0.0, 100.0).round() as u8)
}
fn sky(v: Option<f64>) -> Condition {
    v.map_or(Condition::Unknown, |c| Condition::from_wmo(c as i64))
}
/// Entre 2000 y 2200: descarta relojes absurdos antes de hacer cuentas.
fn sane_time(t: i64) -> bool {
    (946_684_800..7_258_118_400).contains(&t)
}
fn increasing<T, K: PartialOrd>(v: &[T], key: impl Fn(&T) -> K) -> bool {
    v.windows(2).all(|w| key(&w[0]) < key(&w[1]))
}

pub(crate) fn parse_forecast(body: &[u8], place: &Place) -> Result<Forecast, WeatherError> {
    let bad = WeatherError::BadResponse;
    let raw: RawForecast = serde_json::from_slice(body).map_err(|_| bad)?;
    let c = raw.current;
    let offset = raw.utc_offset_seconds;
    if !(-15 * 3600..=15 * 3600).contains(&offset) || !sane_time(c.time) {
        return Err(bad);
    }
    let h = &raw.hourly;
    let hours: Vec<Hour> = h
        .time
        .iter()
        .enumerate()
        .take(24)
        .filter(|(_, t)| sane_time(**t))
        .filter_map(|(i, &time)| {
            Some(Hour {
                time,
                temp: temp(at(&h.temperature_2m, i))?,
                condition: sky(at(&h.weather_code, i)),
                is_day: at(&h.is_day, i).unwrap_or(1.0) != 0.0,
                rain_chance: percent(at(&h.precipitation_probability, i)),
            })
        })
        .collect();
    let d = &raw.daily;
    let days: Vec<Day> = d
        .time
        .iter()
        .enumerate()
        .take(7)
        .filter(|(_, t)| sane_time(**t))
        .filter_map(|(i, &t)| {
            Some(Day {
                // `t` es la medianoche local; con 12 h de margen, un cambio de horario no mueve la fecha.
                date: Date::from_days((t + offset as i64 + 43_200).div_euclid(86_400)),
                condition: sky(at(&d.weather_code, i)),
                high: temp(at(&d.temperature_2m_max, i))?,
                low: temp(at(&d.temperature_2m_min, i))?,
                rain_chance: percent(at(&d.precipitation_probability_max, i)),
            })
        })
        .collect();
    // Las búsquedas por hora y fecha dependen de que vengan en orden.
    if !increasing(&hours, |h| h.time) || !increasing(&days, |d| d.date) {
        return Err(bad);
    }
    let rain_chance = hours.iter().rev().find(|h| h.time <= c.time && c.time < h.time + 3600).and_then(|h| h.rain_chance);
    Ok(Forecast {
        place: place.clone(),
        current: Current {
            temp: temp(c.temperature_2m).ok_or(bad)?,
            feels_like: temp(c.apparent_temperature),
            condition: sky(c.weather_code),
            is_day: c.is_day.unwrap_or(1.0) != 0.0,
            humidity: percent(c.relative_humidity_2m),
            wind: c.wind_speed_10m.filter(|w| (0.0..=600.0).contains(w)).map(|w| w as f32),
            rain_chance,
        },
        observed_at: c.time,
        utc_offset: offset,
        hours,
        days,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const TOKYO: &[u8] = include_bytes!("../tests/data/tokio.json");
    const MADRID: &[u8] = include_bytes!("../tests/data/buscar_madrid.json");
    fn tokyo() -> Place {
        Place { name: "Tokio".into(), region: "Tokio".into(), country: "Japón".into(), lat: 35.6895, lon: 139.69171 }
    }
    fn q(s: &str) -> Query {
        Query::new(s).unwrap()
    }

    #[test]
    fn consulta_limpia_y_codificada() {
        assert_eq!(Query::new("  a "), Err(WeatherError::InvalidQuery));
        assert_eq!(Query::new("\r\n\0"), Err(WeatherError::InvalidQuery));
        assert_eq!(Query::new(", España"), Err(WeatherError::InvalidQuery));
        assert_eq!(q("São  Paulo&count=99#\r\nX: y").path(), "/v1/search?name=S%C3%A3o%20Paulo%26count%3D99%23%20X%3A%20y&count=10&language=es&format=json");
        assert_eq!(q("Madrid, España").path(), q("Madrid").path());
        assert!(q(&"ñ".repeat(5000)).name.chars().count() <= MAX_QUERY);
        assert_eq!(q("東京").name, "東京");
    }
    #[test]
    fn solo_salen_coordenadas_redondeadas() {
        let p = forecast_path(&tokyo());
        assert!(p.contains("latitude=35.7&longitude=139.7&"), "{p}");
        assert!(!p.to_lowercase().contains("toki"));
        assert!(p.is_ascii() && !p.contains(' '));
        assert!(forecast_path(&Place { lat: -0.04, lon: 0.0, ..tokyo() }).contains("latitude=0.0&longitude=0.0&"));
    }
    #[test]
    fn ciudades() {
        let all = parse_search(MADRID, &q("Madrid")).unwrap();
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].label(), "Madrid, Comunidad Autónoma de Madrid, España");
        assert_eq!((all[0].lat, all[0].lon), (40.4, -3.7));
        let co = parse_search(MADRID, &q("madrid, colombia")).unwrap();
        assert_eq!(co.len(), 1);
        assert_eq!(co[0].region, "Cundinamarca");
        assert_eq!(parse_search(MADRID, &q("Madrid, España")).unwrap().len(), 1);
        assert_eq!(parse_search(MADRID, &q("Madrid, xyz")).unwrap().len(), 3);
    }
    #[test]
    fn ciudades_vacias_o_danadas() {
        let s = |b: &str| parse_search(b.as_bytes(), &q("xx"));
        assert_eq!(s(r#"{"generationtime_ms":0.1}"#), Ok(vec![]));
        assert_eq!(s(r#"{"results":null}"#), Ok(vec![]));
        assert_eq!(s(r#"{"results":[{"name":"A"},{"latitude":1,"longitude":2},{"name":"B","latitude":999,"longitude":2}]}"#), Ok(vec![]));
        for b in ["", "<html>", "[]x", r#"{"results":5}"#, r#"{"error":true,"reason":"x"}"#] {
            assert_eq!(s(b), Err(WeatherError::BadResponse), "{b}");
        }
        assert_eq!(s("{\"results\":[{\"name\":\"A\\u0000\\nB\",\"latitude\":1,\"longitude\":2}]}").unwrap()[0].name, "AB");
    }
    #[test]
    fn pronostico_en_hora_de_la_ciudad() {
        let f = parse_forecast(TOKYO, &tokyo()).unwrap();
        assert_eq!(f.utc_offset, 32_400);
        assert_eq!((f.hours.len(), f.days.len()), (24, 7));
        let now = f.observed_at;
        let next = f.next_hours(now);
        assert_eq!(next.len(), 12);
        assert!(next[0].time > now && next[0].time - now <= 3600);
        assert_eq!(f.local(next[0].time).minute, 0);
        assert_eq!(f.today(now).unwrap().date, f.local(now).date);
        assert_eq!(f.next_days(now).len(), 5);
        assert!(f.next_days(now)[0].date > f.local(now).date);
        assert_eq!(f.current.rain_chance, f.hours[0].rain_chance);
        assert!(!f.is_stale(now) && f.is_stale(now + 5401));
        // Con datos viejos la ventana avanza, y al final queda vacía sin fallar.
        assert_eq!(f.next_hours(now + 3600)[0], next[1]);
        assert!(f.next_hours(now + 9_000_000).is_empty() && f.next_days(now + 9_000_000).is_empty() && f.today(i64::MAX).is_none());
    }
    #[test]
    fn el_dia_no_se_mueve_con_el_horario_de_verano() {
        // Madrid 2026-03-29 pasa de UTC+1 a UTC+2: la medianoche del 30 cae una hora antes.
        for (offset, t) in [(3600, 1_774_821_600i64), (3600, 1_774_825_200), (7200, 1_774_821_600)] {
            let b = format!(r#"{{"utc_offset_seconds":{offset},"current":{{"time":1774700000,"temperature_2m":1}},"daily":{{"time":[{t}],"temperature_2m_max":[2],"temperature_2m_min":[1]}}}}"#);
            let f = parse_forecast(b.as_bytes(), &tokyo()).unwrap();
            assert_eq!(f.days[0].date, Date { year: 2026, month: 3, day: 30 });
        }
    }
    #[test]
    fn pronostico_incompleto() {
        let b = br#"{"utc_offset_seconds":-12600,"current":{"time":1798572600,"temperature_2m":-3.5,"relative_humidity_2m":140,"weather_code":null,"wind_speed_10m":-9},
            "hourly":{"time":[1798570800,1798574400,1798578000],"temperature_2m":[1,null],"weather_code":[7777]}}"#;
        let f = parse_forecast(b, &tokyo()).unwrap();
        assert_eq!((f.current.humidity, f.current.wind, f.current.feels_like, f.current.condition), (Some(100), None, None, Condition::Unknown));
        assert_eq!(f.hours.len(), 1);
        assert!(f.days.is_empty() && f.today(f.observed_at).is_none());
    }
    #[test]
    fn pronostico_danado() {
        let cur = r#""current":{"time":1798572600,"temperature_2m":1}"#;
        let cases = [
            String::new(),
            "null".into(),
            "{}".into(),
            r#"{"reason":"x","error":true}"#.into(),
            r#"{"utc_offset_seconds":0,"current":{"time":1798572600,"temperature_2m":null}}"#.into(),
            r#"{"utc_offset_seconds":0,"current":{"time":1798572600,"temperature_2m":9999}}"#.into(),
            r#"{"utc_offset_seconds":0,"current":{"time":9223372036854775807,"temperature_2m":1}}"#.into(),
            format!(r#"{{"utc_offset_seconds":2000000000,{cur}}}"#),
            format!(r#"{{"utc_offset_seconds":0,{cur},"hourly":{{"time":[1798578000,1798570800],"temperature_2m":[1,2]}}}}"#),
            format!(r#"{{"utc_offset_seconds":0,{cur},"hourly":{{"time":"no"}}}}"#),
            "[".repeat(100_000),
        ];
        for c in cases {
            assert_eq!(parse_forecast(c.as_bytes(), &tokyo()), Err(WeatherError::BadResponse), "{:.80}", c);
        }
        // Cortado en cualquier punto: error, nunca pánico.
        for n in (0..TOKYO.len() - 2).step_by(7) {
            assert!(parse_forecast(&TOKYO[..n], &tokyo()).is_err());
        }
    }
}
