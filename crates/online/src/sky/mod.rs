//! Lo que `islet-weather` no trae: sol, luna, aire, presión, visibilidad, lluvia cada 15 minutos y una frase de consejo.
//! La temperatura, la sensación térmica, la humedad y el pronóstico por horas y días siguen en `islet-weather`.
//!
//! ```no_run
//! use islet_online::sky::{Watcher, SkyEvent};
//! let w = Watcher::start(std::sync::Arc::new(|e: SkyEvent| { let _ = e; }))?;
//! w.set_place(Some(islet_core::Place { name: "Oslo".into(), region: String::new(), country: String::new(), lat: 59.9, lon: 10.7 }));
//! # Ok::<(), std::io::Error>(())
//! ```
mod advice;
mod moon;
mod parse;

use crate::{
    problem::{guarded, https, Problem, Transport},
    worker::{Turn, Worker},
};
use islet_core::Place;
use islet_net::{Fail, NetError};
pub use moon::{moon, Moon, Phase};
use std::{sync::Arc, time::Duration};

pub const PRIVACY: &str = "El clima ampliado pide a open-meteo.com los datos de la zona de la ciudad que escribiste, con las coordenadas redondeadas a unos 11 km y sin el nombre. \
Como en toda conexión, ese sitio ve tu dirección IP. La fase de la luna se calcula en esta PC.";

const API: &str = "api.open-meteo.com";
const AIR: &str = "air-quality-api.open-meteo.com";
const REFRESH: Duration = Duration::from_secs(20 * 60);

/// Horas en segundos desde 1970 (UTC); lluvia en milímetros; viento en km/h.
#[derive(Clone, Debug, PartialEq)]
pub struct Sky {
    pub place: Place,
    /// Segundos que hay que sumar a UTC para la hora local de la ciudad.
    pub utc_offset: i32,
    pub observed_at: i64,
    pub uv: Option<f32>,
    pub uv_max: Option<f32>,
    /// hPa a nivel del mar.
    pub pressure: Option<f32>,
    /// Cuánto cambiará la presión en las próximas 3 horas.
    pub pressure_change: Option<f32>,
    pub visibility_km: Option<f32>,
    pub gusts: Option<f32>,
    /// Hoy y mañana. Vacío donde el sol no sale o no se pone.
    pub suns: Vec<Sun>,
    /// Las próximas 6 horas, cada 15 minutos.
    pub quarters: Vec<Quarter>,
    /// Las próximas 12 horas.
    pub hours: Vec<Hour>,
    /// `None` si el servicio del aire no contestó.
    pub air: Option<Air>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sun {
    pub rise: i64,
    pub set: i64,
}
/// Lluvia o nieve caída entre `time` y 15 minutos después.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quarter {
    pub time: i64,
    pub rain: f32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hour {
    pub time: i64,
    pub rain: f32,
    pub chance: Option<u8>,
    /// Código WMO.
    pub code: u8,
    pub uv: Option<f32>,
    pub gusts: Option<f32>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Air {
    /// Índice europeo.
    pub aqi: u16,
    /// µg/m³.
    pub pm2_5: Option<f32>,
    pub pm10: Option<f32>,
}
impl Air {
    pub fn text(self) -> &'static str {
        match self.aqi {
            0..=20 => "Aire bueno",
            21..=40 => "Aire aceptable",
            41..=60 => "Aire regular",
            61..=80 => "Aire malo",
            81..=100 => "Aire muy malo",
            _ => "Aire peligroso",
        }
    }
}
/// Para dibujar el arco del sol.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunArc {
    pub is_day: bool,
    /// 0 al salir (o ponerse) y 1 al ponerse (o salir).
    pub progress: f32,
    pub from: i64,
    pub to: i64,
}
impl Sky {
    /// Dónde va el sol, o la noche, en `now`. `None` en los días sin amanecer.
    pub fn sun_arc(&self, now: i64) -> Option<SunArc> {
        let arc = |is_day, from: i64, to: i64| (from <= now && now < to).then(|| SunArc { is_day, progress: (now - from) as f32 / (to - from) as f32, from, to });
        let first = self.suns.first()?;
        self.suns
            .iter()
            .find_map(|s| arc(true, s.rise, s.set))
            .or_else(|| self.suns.windows(2).find_map(|w| arc(false, w[0].set, w[1].rise)))
            // La madrugada empezó con la puesta de ayer, casi a la misma hora que la de hoy.
            .or_else(|| arc(false, first.set - 86_400, first.rise))
    }
    /// Una frase sobre lo que viene. Se puede llamar con cada minuto: no necesita datos nuevos.
    pub fn advice(&self, now: i64, h24: bool) -> String {
        advice::build(self, now, h24)
    }
    /// "18:40" o "6:40 p. m.", en la hora de la ciudad.
    pub fn clock(&self, unix: i64, h24: bool) -> String {
        advice::clock(unix + self.utc_offset as i64, h24)
    }
    pub fn is_stale(&self, now: i64) -> bool {
        now - self.observed_at > 90 * 60
    }
}
pub fn uv_text(uv: f32) -> &'static str {
    match uv.round() as i32 {
        ..=2 => "bajo",
        3..=5 => "moderado",
        6..=7 => "alto",
        8..=10 => "muy alto",
        _ => "extremo",
    }
}

#[derive(Clone, Debug)]
pub enum SkyEvent {
    Updated(Arc<Sky>),
    /// Se reintenta solo, salvo con "Sin internet": al volver, llamar a `refresh`.
    Failed(Problem),
}
/// Actualiza cada 20 minutos mientras tenga ciudad. Sin ciudad no abre ninguna conexión.
pub struct Watcher {
    worker: Worker<Place>,
}
impl Watcher {
    pub fn start(callback: Arc<dyn Fn(SkyEvent) + Send + Sync>) -> std::io::Result<Self> {
        Self::start_with(callback, https(256 << 10))
    }
    fn start_with(callback: Arc<dyn Fn(SkyEvent) + Send + Sync>, net: Transport) -> std::io::Result<Self> {
        let mut failures = 0u32;
        let worker = Worker::spawn("islet-cielo", move |place: &Place, turn| match guarded(|| fetch(&net, place, turn)).unwrap_or(Err(NetError::BadResponse.into())) {
            Ok(s) => {
                failures = 0;
                callback(SkyEvent::Updated(Arc::new(s)));
                Some(REFRESH)
            }
            Err(Fail::Cancelled) => None,
            Err(Fail::Error(e)) => {
                callback(SkyEvent::Failed(e.into()));
                failures += 1;
                match e {
                    NetError::Offline => None,
                    NetError::RateLimited => Some(REFRESH * 2),
                    _ => Some(Duration::from_secs(15 << failures.min(6)).min(REFRESH)),
                }
            }
        })?;
        Ok(Self { worker })
    }
    pub fn set_place(&self, place: Option<Place>) {
        self.worker.set(place.filter(Place::is_valid));
    }
    /// Al quitar "Sin internet" o al volver de la suspensión.
    pub fn refresh(&self) {
        self.worker.again();
    }
}
fn fetch(net: &Transport, place: &Place, turn: &Turn) -> Result<Sky, Fail> {
    let cancelled = || turn.cancelled();
    let mut sky = parse::forecast(&net(API, &parse::forecast_path(place), &cancelled)?, place).ok_or(NetError::BadResponse)?;
    // El aire es otro servicio: si falla, lo demás se enseña igual.
    match net(AIR, &parse::air_path(place), &cancelled) {
        Ok(b) => sky.air = parse::air(&b),
        Err(Fail::Cancelled) => return Err(Fail::Cancelled),
        Err(_) => {}
    }
    Ok(sky)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    pub fn place() -> Place {
        Place { name: "Pruebas".into(), region: String::new(), country: String::new(), lat: 59.94, lon: -10.0 }
    }
    #[test]
    fn arco_del_sol() {
        let day = |d: i64| Sun { rise: d * 86_400 + 6 * 3600, set: d * 86_400 + 18 * 3600 };
        let s = Sky { suns: vec![day(100), day(101)], ..parse::tests::sample() };
        let at = |h: f64| s.sun_arc(100 * 86_400 + (h * 3600.0) as i64).map(|a| (a.is_day, a.progress));
        assert_eq!(at(12.0), Some((true, 0.5)));
        assert_eq!(at(6.0), Some((true, 0.0)));
        assert_eq!(at(18.0), Some((false, 0.0)));
        assert_eq!(at(24.0), Some((false, 0.5)));
        assert_eq!(at(3.0), Some((false, 0.75)));
        assert_eq!(at(60.0), None);
        assert_eq!(Sky { suns: vec![], ..s }.sun_arc(0), None);
    }
    #[test]
    fn solo_viajan_coordenadas_redondeadas() {
        let ((tx, rx), (ptx, prx)) = (channel(), channel());
        let net: Transport = Arc::new(move |h, p, _| {
            let _ = ptx.send(format!("{h}{p}"));
            if h == AIR { Err(NetError::Timeout.into()) } else { Ok(parse::tests::BODY.into()) }
        });
        let w = Watcher::start_with(Arc::new(move |e| drop(tx.send(e))), net).unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
        w.set_place(Some(place()));
        let SkyEvent::Updated(s) = rx.recv_timeout(Duration::from_secs(5)).unwrap() else { panic!() };
        assert_eq!(s.air, None);
        for p in prx.try_iter() {
            assert!(p.contains("latitude=59.9&longitude=-10.0&") && !p.contains("Pruebas"), "{p}");
        }
        w.set_place(None);
        assert!(prx.recv_timeout(Duration::from_millis(100)).is_err());
    }
    /// Red real, con ciudades cualesquiera.
    #[test]
    #[ignore]
    fn cielo_real() {
        islet_net::set_offline(false);
        let (tx, rx) = channel();
        let w = Watcher::start(Arc::new(move |e| drop(tx.send(e)))).unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        for (name, lat, lon) in [("Bergen", 60.4, 5.3), ("Singapur", 1.3, 103.8), ("Tromsø", 69.6, 19.0)] {
            w.set_place(Some(Place { name: name.into(), lat, lon, ..place() }));
            match rx.recv_timeout(Duration::from_secs(60)).unwrap() {
                SkyEvent::Updated(s) => {
                    println!("{name}: {} | uv {:?}/{:?} presión {:?} ({:?}) vis {:?} km, {} cuartos, {} horas, soles {}, aire {:?}, arco {:?}", s.advice(now, true), s.uv, s.uv_max, s.pressure, s.pressure_change, s.visibility_km, s.quarters.len(), s.hours.len(), s.suns.len(), s.air, s.sun_arc(now));
                }
                SkyEvent::Failed(p) => panic!("{p:?}"),
            }
        }
        println!("{:?}", moon(now));
    }
}
