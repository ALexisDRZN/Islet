//! Rutas y lectura de Open-Meteo. Todo lo que llega se trata como no confiable.
use super::*;
use serde::Deserialize;

fn at(p: &Place) -> String {
    let r = |v: f64| (v * 10.0).round() / 10.0 + 0.0;
    format!("latitude={:.1}&longitude={:.1}", r(p.lat), r(p.lon))
}
pub fn forecast_path(p: &Place) -> String {
    format!(
        "/v1/forecast?{}&current=uv_index,pressure_msl,visibility,wind_gusts_10m&minutely_15=precipitation\
         &hourly=precipitation,precipitation_probability,weather_code,uv_index,wind_gusts_10m,pressure_msl&daily=sunrise,sunset,uv_index_max\
         &timezone=auto&timeformat=unixtime&forecast_days=2&forecast_hours=13&forecast_minutely_15=25",
        at(p)
    )
}
pub fn air_path(p: &Place) -> String {
    format!("/v1/air-quality?{}&current=european_aqi,pm2_5,pm10&timeformat=unixtime", at(p))
}

type Col = Vec<Option<f64>>;
#[derive(Deserialize)]
struct Raw {
    utc_offset_seconds: i32,
    current: RawNow,
    #[serde(default)]
    minutely_15: RawQuarters,
    #[serde(default)]
    hourly: RawHours,
    #[serde(default)]
    daily: RawDays,
}
#[derive(Deserialize)]
struct RawNow {
    time: i64,
    uv_index: Option<f64>,
    pressure_msl: Option<f64>,
    visibility: Option<f64>,
    wind_gusts_10m: Option<f64>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct RawQuarters {
    time: Vec<i64>,
    precipitation: Col,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct RawHours {
    time: Vec<i64>,
    precipitation: Col,
    precipitation_probability: Col,
    weather_code: Col,
    uv_index: Col,
    wind_gusts_10m: Col,
    pressure_msl: Col,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct RawDays {
    sunrise: Vec<Option<i64>>,
    sunset: Vec<Option<i64>>,
    uv_index_max: Col,
}
fn within(v: Option<f64>, min: f64, max: f64) -> Option<f32> {
    v.filter(|v| (min..=max).contains(v)).map(|v| v as f32)
}
fn get(c: &Col, i: usize) -> Option<f64> {
    c.get(i).copied().flatten()
}
/// Entre 2000 y 2200: descarta relojes absurdos antes de hacer cuentas.
fn sane(t: i64) -> bool {
    (946_684_800..7_258_118_400).contains(&t)
}

pub fn forecast(body: &[u8], place: &Place) -> Option<Sky> {
    let raw: Raw = serde_json::from_slice(body).ok()?;
    if !(-15 * 3600..=15 * 3600).contains(&raw.utc_offset_seconds) || !sane(raw.current.time) {
        return None;
    }
    let (now, q, h) = (raw.current, raw.minutely_15, raw.hourly);
    let rain = |v| within(v, 0.0, 500.0).unwrap_or(0.0);
    // El servicio fecha cada lluvia al final del cuarto (o de la hora) en que cayó; aquí se guarda el comienzo.
    let quarters: Vec<_> = q.time.iter().enumerate().take(48).filter(|(_, t)| sane(**t)).map(|(i, t)| Quarter { time: t - 900, rain: rain(get(&q.precipitation, i)) }).collect();
    let hours: Vec<_> = h
        .time
        .iter()
        .enumerate()
        .take(24)
        .filter(|(_, t)| sane(**t))
        .map(|(i, &time)| Hour {
            time,
            // La lluvia y su probabilidad son de la hora que termina en la marca siguiente.
            rain: rain(get(&h.precipitation, i + 1)),
            chance: within(get(&h.precipitation_probability, i + 1), 0.0, 100.0).map(|p| p.round() as u8),
            code: within(get(&h.weather_code, i), 0.0, 99.0).map_or(0, |c| c as u8),
            uv: within(get(&h.uv_index, i), 0.0, 30.0),
            gusts: within(get(&h.wind_gusts_10m, i), 0.0, 500.0),
        })
        .collect();
    if !quarters.windows(2).all(|w| w[0].time < w[1].time) || !hours.windows(2).all(|w| w[0].time < w[1].time) {
        return None;
    }
    let pressure = within(now.pressure_msl, 800.0, 1100.0);
    let suns = raw.daily.sunrise.iter().zip(&raw.daily.sunset).filter_map(|(r, s)| Some(Sun { rise: (*r)?, set: (*s)? })).filter(|s| sane(s.rise) && s.rise < s.set && s.set - s.rise < 86_400).take(2).collect();
    Some(Sky {
        place: place.clone(),
        utc_offset: raw.utc_offset_seconds,
        observed_at: now.time,
        uv: within(now.uv_index, 0.0, 30.0),
        uv_max: within(get(&raw.daily.uv_index_max, 0), 0.0, 30.0),
        pressure,
        pressure_change: pressure.zip(within(get(&h.pressure_msl, 3), 800.0, 1100.0)).map(|(a, b)| b - a),
        visibility_km: within(now.visibility, 0.0, 500_000.0).map(|m| m / 1000.0),
        gusts: within(now.wind_gusts_10m, 0.0, 500.0),
        suns,
        quarters,
        hours,
        air: None,
    })
}
#[derive(Deserialize)]
struct RawAir {
    current: RawAirNow,
}
#[derive(Deserialize)]
struct RawAirNow {
    european_aqi: Option<f64>,
    pm2_5: Option<f64>,
    pm10: Option<f64>,
}
pub fn air(body: &[u8]) -> Option<Air> {
    let c = serde_json::from_slice::<RawAir>(body).ok()?.current;
    Some(Air { aqi: within(c.european_aqi, 0.0, 2000.0)?.round() as u16, pm2_5: within(c.pm2_5, 0.0, 10_000.0), pm10: within(c.pm10, 0.0, 10_000.0) })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    /// 2025-03-01 12:00 UTC.
    pub const NOW: i64 = 1_740_830_400;
    pub const BODY: &str = r#"{"utc_offset_seconds":3600,"current":{"time":1740830400,"interval":900,"uv_index":2.4,"pressure_msl":1012.0,"visibility":24140.0,"wind_gusts_10m":20.0},
        "minutely_15":{"time":[1740830400,1740831300,1740832200],"precipitation":[0.0,0.3,null]},
        "hourly":{"time":[1740830400,1740834000,1740837600,1740841200],"precipitation":[0.0,0.4,0.0,0.0],"precipitation_probability":[5,70,null,10],"weather_code":[3,61,3,3],"uv_index":[2.4,2.0,1.0,0.5],"wind_gusts_10m":[20,22,24,26],"pressure_msl":[1012,1011,1010,1009]},
        "daily":{"time":[1740783600,1740870000],"sunrise":[1740808800,1740895100],"sunset":[1740848400,1740934900],"uv_index_max":[3.1,2.0]}}"#;
    pub fn sample() -> Sky {
        forecast(BODY.as_bytes(), &super::super::tests::place()).unwrap()
    }
    #[test]
    fn lee_y_corrige_las_marcas_de_lluvia() {
        let s = sample();
        assert_eq!((s.observed_at, s.uv, s.uv_max, s.pressure, s.pressure_change, s.visibility_km), (NOW, Some(2.4), Some(3.1), Some(1012.0), Some(-3.0), Some(24.14)));
        assert_eq!(s.quarters[1], Quarter { time: NOW, rain: 0.3 });
        assert_eq!((s.hours[0].time, s.hours[0].rain, s.hours[0].chance, s.hours[1].code), (NOW, 0.4, Some(70), 61));
        assert_eq!(s.suns.len(), 2);
    }
    #[test]
    fn respuestas_raras() {
        let p = super::super::tests::place();
        for b in ["", "{}", "[]", r#"{"utc_offset_seconds":999999,"current":{"time":1740830400}}"#, r#"{"utc_offset_seconds":0,"current":{"time":5}}"#, r#"{"utc_offset_seconds":0,"current":{"time":1740830400},"hourly":{"time":[1740834000,1740830400]}}"#] {
            assert_eq!(forecast(b.as_bytes(), &p), None, "{b}");
        }
        // Sin sol y con casi todo vacío sigue sirviendo.
        let s = forecast(br#"{"utc_offset_seconds":0,"current":{"time":1740830400,"uv_index":-5},"daily":{"sunrise":[0,null],"sunset":[0,null]}}"#, &p).unwrap();
        assert!(s.suns.is_empty() && s.uv.is_none() && !s.advice(NOW, true).is_empty());
        assert_eq!(air(br#"{"current":{"european_aqi":null}}"#), None);
        assert_eq!(air(br#"{"current":{"european_aqi":61.6,"pm2_5":12.5,"pm10":-1}}"#).map(|a| (a.aqi, a.text(), a.pm2_5, a.pm10)), Some((62, "Aire malo", Some(12.5), None)));
    }
}
