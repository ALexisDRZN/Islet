//! Dos hilos dormidos casi siempre: uno mantiene el pronóstico y otro atiende búsquedas, para que
//! buscar no espere a una actualización lenta.
use crate::{
    http::{self, Fail},
    model::*,
    parse::{self, Query},
    power,
};
use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub(crate) type Callback = Arc<dyn Fn(WeatherEvent) + Send + Sync>;
/// (servidor, ruta, ¿cancelado?) -> cuerpo. Se sustituye en las pruebas.
type Transport = Arc<dyn Fn(&str, &str, &dyn Fn() -> bool) -> Result<Vec<u8>, Fail> + Send + Sync>;

#[derive(Clone)]
struct Timing {
    refresh: Duration,
    backoff: Duration,
    backoff_max: Duration,
    rate_limited: Duration,
    /// Al volver de la suspensión la red tarda un poco.
    resume_delay: Duration,
    /// Separación mínima de `refresh` tras un éxito y tras un fallo.
    min_ok: Duration,
    min_failed: Duration,
    /// Las esperas de Windows no cuentan el tiempo suspendido: tope por si no llega el aviso.
    slice: Duration,
}
impl Default for Timing {
    fn default() -> Self {
        let s = Duration::from_secs;
        Self { refresh: s(1200), backoff: s(15), backoff_max: s(600), rate_limited: s(1800), resume_delay: s(3), min_ok: s(60), min_failed: s(5), slice: s(300) }
    }
}
impl Timing {
    fn retry(&self, failures: u32, e: WeatherError) -> Duration {
        match e {
            WeatherError::RateLimited => self.rate_limited,
            _ => self.backoff.saturating_mul(1 << failures.saturating_sub(1).min(16)).min(self.backoff_max),
        }
    }
}

#[derive(Default)]
struct State {
    stop: bool,
    offline: bool,
    place: Option<Place>,
    /// Cambia con la ciudad, aunque se vuelva a la misma: la interfaz espera datos tras cada cambio.
    place_change: u64,
    /// Cambia con la ciudad o "Sin internet": cancela lo que esté en curso.
    epoch: u64,
    refresh: bool,
    resumed: bool,
    search: Option<(u64, Result<Query, WeatherError>)>,
    last_id: u64,
}
pub(crate) struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}
impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn change<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        let r = f(&mut self.lock());
        self.wake.notify_all();
        r
    }
    pub(crate) fn resumed(&self) {
        self.change(|s| s.resumed = true);
    }
    fn wait<'a>(&self, g: MutexGuard<'a, State>, max: Option<Duration>) -> MutexGuard<'a, State> {
        match max {
            None => self.wake.wait(g).unwrap_or_else(PoisonError::into_inner),
            Some(d) => self.wake.wait_timeout(g, d).unwrap_or_else(PoisonError::into_inner).0,
        }
    }
}

/// Servicio de clima. Ningún método bloquea; soltarlo cancela lo pendiente y detiene los hilos.
///
/// El callback se llama desde los hilos del servicio: debe encolar y volver. Si esperara al hilo que
/// suelta `Weather` (p. ej. con SendMessage), ambos se bloquearían, porque `Drop` espera al callback.
pub struct Weather {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}
impl Weather {
    /// Con `place: None` u `offline: true` no abre ninguna conexión.
    pub fn start(place: Option<Place>, offline: bool, callback: Arc<dyn Fn(WeatherEvent) + Send + Sync>) -> std::io::Result<Self> {
        Self::start_with(place, offline, callback, Arc::new(http::get), Timing::default())
    }
    fn start_with(place: Option<Place>, offline: bool, callback: Callback, net: Transport, timing: Timing) -> std::io::Result<Self> {
        let state = State { offline, place: place.and_then(normalize), ..Default::default() };
        let shared = Arc::new(Shared { state: Mutex::new(state), wake: Condvar::new() });
        // Se arma antes de lanzar hilos: si falla el segundo, Drop detiene el primero.
        let mut me = Self { shared: shared.clone(), threads: Vec::new() };
        let (s, c, n) = (shared.clone(), callback.clone(), net.clone());
        me.threads.push(thread::Builder::new().name("islet-clima".into()).spawn(move || forecast_loop(&s, &c, &n, &timing))?);
        let s = shared.clone();
        me.threads.push(thread::Builder::new().name("islet-clima-buscar".into()).spawn(move || search_loop(&s, &callback, &net))?);
        power::watch(Arc::downgrade(&shared));
        Ok(me)
    }
    /// Cambia de ciudad y la consulta enseguida; `None` apaga el clima.
    pub fn set_place(&self, place: Option<Place>) {
        let place = place.and_then(normalize);
        self.shared.change(|s| {
            if s.place != place {
                s.place = place;
                s.place_change += 1;
                s.epoch += 1;
            }
        });
    }
    /// "Sin internet": corta lo que esté en curso y no abre nada más hasta desactivarlo.
    pub fn set_offline(&self, offline: bool) {
        self.shared.change(|s| {
            if s.offline != offline {
                s.offline = offline;
                s.epoch += 1;
            }
        });
    }
    /// Actualiza ya. Se ignora si hubo un éxito hace menos de 1 min o si el servicio pidió esperar;
    /// tras un fallo, reintenta en cuanto pasen 5 s desde él.
    pub fn refresh(&self) {
        self.shared.change(|s| s.refresh = true);
    }
    /// Busca ciudades; responde `WeatherEvent::Search` con el mismo id. Solo la búsqueda más
    /// reciente tiene respuesta garantizada: una nueva reemplaza a la anterior.
    pub fn search_city(&self, name: &str) -> u64 {
        let query = Query::new(name);
        self.shared.change(|s| {
            s.last_id += 1;
            s.search = Some((s.last_id, query));
            s.last_id
        })
    }
}
impl Drop for Weather {
    fn drop(&mut self) {
        self.shared.change(|s| s.stop = true);
        for t in self.threads.drain(..) {
            // Si se suelta desde el propio callback, ese hilo termina solo al volver.
            if t.thread().id() != thread::current().id() {
                let _ = t.join();
            }
        }
    }
}
fn normalize(p: Place) -> Option<Place> {
    p.is_valid().then(|| Place { lat: round_coord(p.lat), lon: round_coord(p.lon), ..p })
}

fn forecast_loop(shared: &Shared, callback: &Callback, net: &Transport, t: &Timing) {
    let mut known = 0;
    let mut last: Option<Arc<Forecast>> = None;
    let mut failure: Option<WeatherError> = None;
    let mut reported: Option<WeatherError> = None;
    let mut failures = 0u32;
    let mut due = Instant::now();
    let mut attempt: Option<Instant> = None;
    loop {
        let (place, epoch) = {
            let mut s = shared.lock();
            loop {
                if s.stop {
                    return;
                }
                let now = Instant::now();
                if s.place_change != known {
                    known = s.place_change;
                    (last, reported, failure, failures, attempt, due) = (None, None, None, 0, None, now);
                }
                let limited = failure == Some(WeatherError::RateLimited);
                if std::mem::take(&mut s.resumed) && !limited {
                    let soon = now + t.resume_delay;
                    if failure.is_some() || due < soon {
                        (failures, due) = (0, soon);
                    }
                }
                if std::mem::take(&mut s.refresh) && !limited {
                    let ready = |gap| attempt.map_or(now, |a| a + gap);
                    if failure.is_some() {
                        due = due.min(ready(t.min_failed));
                    } else if now >= ready(t.min_ok) {
                        due = due.min(now);
                    }
                }
                match &s.place {
                    Some(p) if !s.offline => {
                        if now >= due {
                            break (p.clone(), s.epoch);
                        }
                        s = shared.wait(s, Some((due - now).min(t.slice)));
                    }
                    _ => s = shared.wait(s, None),
                }
            }
        };
        let cancelled = || {
            let s = shared.lock();
            s.stop || s.epoch != epoch
        };
        let result = net(parse::API_HOST, &parse::forecast_path(&place), &cancelled).and_then(|b| Ok(parse::parse_forecast(&b, &place)?));
        if cancelled() {
            continue;
        }
        let now = Instant::now();
        attempt = Some(now);
        match result {
            Ok(f) => {
                (failure, failures, due) = (None, 0, now + t.refresh);
                // Tras un fallo avisado se repite aunque sea igual: así se quita el aviso.
                if reported.take().is_some() || last.as_deref() != Some(&f) {
                    let f = Arc::new(f);
                    last = Some(f.clone());
                    callback(WeatherEvent::Updated(f));
                }
            }
            Err(Fail::Cancelled) => {}
            Err(Fail::Error(e)) => {
                failures = failures.saturating_add(1);
                failure = Some(e);
                due = now + t.retry(failures, e);
                // Un tropiezo suelto con datos ya en pantalla no merece aviso.
                if reported != Some(e) && (last.is_none() || failures > 1) {
                    reported = Some(e);
                    callback(WeatherEvent::Failed(e));
                }
            }
        }
    }
}

fn search_loop(shared: &Shared, callback: &Callback, net: &Transport) {
    loop {
        let (id, query, offline) = {
            let mut s = shared.lock();
            loop {
                if s.stop {
                    return;
                }
                if let Some((id, q)) = s.search.take() {
                    break (id, q, s.offline);
                }
                s = shared.wait(s, None);
            }
        };
        let cancelled = || {
            let s = shared.lock();
            s.stop || s.offline || s.search.is_some()
        };
        let result = match query {
            _ if offline => Err(WeatherError::Offline),
            Err(e) => Err(e),
            Ok(q) => match net(parse::GEO_HOST, &q.path(), &cancelled) {
                Ok(b) => parse::parse_search(&b, &q),
                Err(Fail::Error(e)) => Err(e),
                Err(Fail::Cancelled) => Err(WeatherError::Offline),
            },
        };
        let superseded = {
            let s = shared.lock();
            s.stop || s.search.is_some()
        };
        if !superseded {
            callback(WeatherEvent::Search { id, result });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, Receiver};
    const TOKYO: &[u8] = include_bytes!("../tests/data/tokio.json");
    const MADRID: &[u8] = include_bytes!("../tests/data/buscar_madrid.json");
    const SHORT: Duration = Duration::from_millis(250);
    const LONG: Duration = Duration::from_secs(5);

    fn place(name: &str) -> Place {
        Place { name: name.into(), region: String::new(), country: String::new(), lat: 35.6895, lon: 139.69 }
    }
    fn quick() -> Timing {
        let ms = Duration::from_millis;
        Timing { refresh: ms(40), backoff: ms(30), backoff_max: ms(120), rate_limited: ms(60_000), resume_delay: ms(20), min_ok: ms(10), min_failed: ms(10), slice: ms(60_000) }
    }
    /// Horas de espera: solo avanza si algo lo despierta.
    fn slow() -> Timing {
        Timing { refresh: Duration::from_secs(9999), backoff: Duration::from_secs(9999), backoff_max: Duration::from_secs(9999), ..quick() }
    }
    type Reply = Box<dyn Fn(usize, &dyn Fn() -> bool) -> Result<Vec<u8>, Fail> + Send + Sync>;
    fn run(p: Option<Place>, offline: bool, t: Timing, reply: Reply) -> (Weather, Receiver<WeatherEvent>, Receiver<(String, String)>) {
        let (tx, rx) = channel();
        let (ctx, crx) = channel();
        let n = std::sync::atomic::AtomicUsize::new(0);
        let net: Transport = Arc::new(move |h, path, c| {
            let _ = ctx.send((h.to_owned(), path.to_owned()));
            reply(n.fetch_add(1, std::sync::atomic::Ordering::SeqCst), c)
        });
        let cb: Callback = Arc::new(move |e| {
            let _ = tx.send(e);
        });
        (Weather::start_with(p, offline, cb, net, t).unwrap(), rx, crx)
    }
    fn hang(cancelled: &dyn Fn() -> bool) -> Result<Vec<u8>, Fail> {
        while !cancelled() {
            thread::sleep(Duration::from_millis(5));
        }
        Err(Fail::Cancelled)
    }

    #[test]
    fn sin_ciudad_o_sin_internet_no_hay_conexion() {
        for (p, off) in [(None, false), (Some(place("Tokio")), true), (Some(Place { lat: f64::NAN, ..place("x") }), false)] {
            let (w, ev, net) = run(p, off, quick(), Box::new(|_, _| Ok(TOKYO.to_vec())));
            w.refresh();
            w.shared.resumed();
            assert!(net.recv_timeout(SHORT).is_err());
            assert!(ev.try_recv().is_err());
        }
    }
    #[test]
    fn sin_internet_tampoco_busca() {
        let (w, ev, net) = run(None, true, quick(), Box::new(|_, _| Ok(MADRID.to_vec())));
        let id = w.search_city("Madrid");
        assert!(matches!(ev.recv_timeout(LONG), Ok(WeatherEvent::Search { id: i, result: Err(WeatherError::Offline) }) if i == id));
        assert!(net.try_recv().is_err());
        w.set_offline(false);
        w.search_city("M");
        assert!(matches!(ev.recv_timeout(LONG), Ok(WeatherEvent::Search { result: Err(WeatherError::InvalidQuery), .. })));
        assert!(net.try_recv().is_err());
        w.search_city("Madrid");
        assert!(matches!(ev.recv_timeout(LONG), Ok(WeatherEvent::Search { result: Ok(v), .. }) if v.len() == 3));
        assert_eq!(net.recv().unwrap().0, "geocoding-api.open-meteo.com");
    }
    #[test]
    fn refresca_sin_repetir_eventos() {
        let (_w, ev, net) = run(Some(place("Tokio")), false, quick(), Box::new(|_, _| Ok(TOKYO.to_vec())));
        for _ in 0..4 {
            let (host, path) = net.recv_timeout(LONG).unwrap();
            assert_eq!(host, "api.open-meteo.com");
            assert!(path.contains("latitude=35.7&longitude=139.7&") && !path.contains("Tokio"));
        }
        assert!(matches!(ev.recv_timeout(LONG), Ok(WeatherEvent::Updated(f)) if f.place.name == "Tokio" && f.place.lat == 35.7));
        assert!(ev.try_recv().is_err());
    }
    #[test]
    fn falla_una_vez_y_se_recupera() {
        let bad = |n: usize| (1..5).contains(&n);
        let (_w, ev, _net) = run(
            Some(place("Tokio")),
            false,
            quick(),
            Box::new(move |n, _| if bad(n) { Err(WeatherError::NoConnection.into()) } else { Ok(TOKYO.to_vec()) }),
        );
        assert!(matches!(ev.recv_timeout(LONG), Ok(WeatherEvent::Updated(_))));
        assert!(matches!(ev.recv_timeout(LONG), Ok(WeatherEvent::Failed(WeatherError::NoConnection))));
        assert!(matches!(ev.recv_timeout(LONG), Ok(WeatherEvent::Updated(_))));
        assert!(ev.recv_timeout(SHORT).is_err());
    }
    #[test]
    fn espera_creciente() {
        let t = Timing::default();
        let r = |n| t.retry(n, WeatherError::Timeout).as_secs();
        assert_eq!([r(1), r(2), r(3), r(6), r(7), r(u32::MAX)], [15, 30, 60, 480, 600, 600]);
        assert_eq!(t.retry(1, WeatherError::RateLimited).as_secs(), 1800);
    }
    #[test]
    fn cambiar_ciudad_cancela_la_anterior() {
        let (w, ev, net) = run(Some(place("A")), false, slow(), Box::new(|n, c| if n == 0 { hang(c) } else { Ok(TOKYO.to_vec()) }));
        net.recv_timeout(LONG).unwrap();
        w.set_place(Some(place("B")));
        assert!(matches!(ev.recv_timeout(LONG), Ok(WeatherEvent::Updated(f)) if f.place.name == "B"));
        w.set_place(Some(place("B")));
        w.set_place(None);
        net.recv_timeout(LONG).unwrap();
        assert!(net.recv_timeout(SHORT).is_err() && ev.try_recv().is_err());
    }
    #[test]
    fn sin_internet_corta_y_al_volver_continua() {
        let (w, ev, net) = run(Some(place("A")), false, slow(), Box::new(|n, c| if n < 2 { hang(c) } else { Ok(TOKYO.to_vec()) }));
        net.recv_timeout(LONG).unwrap();
        let id = w.search_city("Madrid");
        net.recv_timeout(LONG).unwrap();
        w.set_offline(true);
        assert!(matches!(ev.recv_timeout(LONG), Ok(WeatherEvent::Search { id: i, result: Err(WeatherError::Offline) }) if i == id));
        assert!(net.recv_timeout(SHORT).is_err() && ev.try_recv().is_err());
        w.set_offline(false);
        assert!(matches!(ev.recv_timeout(LONG), Ok(WeatherEvent::Updated(_))));
    }
    #[test]
    fn despertar_reintenta_y_respeta_el_limite() {
        let (w, ev, net) = run(Some(place("A")), false, slow(), Box::new(|n, _| if n == 0 { Err(WeatherError::NoConnection.into()) } else { Err(WeatherError::RateLimited.into()) }));
        assert!(matches!(ev.recv_timeout(LONG), Ok(WeatherEvent::Failed(WeatherError::NoConnection))));
        net.recv_timeout(LONG).unwrap();
        w.shared.resumed();
        assert!(matches!(ev.recv_timeout(LONG), Ok(WeatherEvent::Failed(WeatherError::RateLimited))));
        net.recv_timeout(LONG).unwrap();
        w.shared.resumed();
        w.refresh();
        assert!(net.recv_timeout(SHORT).is_err());
        // Cambiar de ciudad sí hace un intento: si no, la nueva quedaría sin respuesta.
        w.set_place(Some(place("B")));
        assert!(matches!(ev.recv_timeout(LONG), Ok(WeatherEvent::Failed(WeatherError::RateLimited))));
    }
    #[test]
    fn la_busqueda_nueva_reemplaza() {
        let (w, ev, net) = run(None, false, slow(), Box::new(|n, c| if n == 0 { hang(c) } else { Ok(MADRID.to_vec()) }));
        w.search_city("Mad");
        net.recv_timeout(LONG).unwrap();
        let id = w.search_city("Madrid");
        assert!(matches!(ev.recv_timeout(LONG), Ok(WeatherEvent::Search { id: i, result: Ok(_) }) if i == id));
        assert!(ev.recv_timeout(SHORT).is_err());
    }
    /// Ir a otra ciudad y volver antes de que el hilo lo note: la interfaz ya borró los datos y los espera.
    #[test]
    fn volver_a_la_misma_ciudad_avisa_de_nuevo() {
        let (w, ev, net) = run(Some(place("A")), false, slow(), Box::new(|_, _| Ok(TOKYO.to_vec())));
        assert!(matches!(ev.recv_timeout(LONG), Ok(WeatherEvent::Updated(_))));
        net.recv_timeout(LONG).unwrap();
        for _ in 0..50 {
            w.set_place(Some(place("B")));
            w.set_place(Some(place("A")));
            loop {
                match ev.recv_timeout(LONG) {
                    Ok(WeatherEvent::Updated(f)) if f.place.name == "A" => break,
                    Ok(WeatherEvent::Updated(_)) => {}
                    e => panic!("{e:?}"),
                }
            }
        }
    }
    #[test]
    fn refresh_tras_un_exito_se_ignora() {
        let t = Timing { min_ok: Duration::from_millis(150), ..slow() };
        let (w, ev, net) = run(Some(place("A")), false, t, Box::new(|_, _| Ok(TOKYO.to_vec())));
        assert!(matches!(ev.recv_timeout(LONG), Ok(WeatherEvent::Updated(_))));
        net.recv_timeout(LONG).unwrap();
        w.refresh();
        assert!(net.recv_timeout(Duration::from_millis(500)).is_err());
        w.refresh();
        net.recv_timeout(LONG).unwrap();
    }
    #[test]
    fn soltar_detiene_los_hilos() {
        let (w, _ev, net) = run(Some(place("A")), false, slow(), Box::new(|_, c| hang(c)));
        net.recv_timeout(LONG).unwrap();
        let weak = Arc::downgrade(&w.shared);
        let t = Instant::now();
        drop(w);
        assert!(t.elapsed() < Duration::from_secs(1));
        assert!(weak.upgrade().is_none());
    }
}
