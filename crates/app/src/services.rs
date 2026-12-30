//! Servicios de la fase 2: se encienden solo cuando hacen falta y sus avisos llegan a la misma cola que los demás.
//! Ninguna llamada de aquí bloquea a la interfaz; lo que tarda en cerrarse se suelta en otro hilo.
use crate::{hub::{services::HubServices, HubNews}, state};
use islet_convert::{ConvertEvent, Converter, JobId, Settings, Target};
use islet_core::{Config, Event, Pixels, Place, Theme};
use islet_live::{fps::{start_fps, Fps, FpsEvent}, gpu::{GpuReading, GpuSensors}, notifications::{self, NotificationEvent, Notifications}};
use islet_weather::{Weather, WeatherEvent};
use islet_web::{Browser, ScreenRect, SearchEngine, WebEvent};
use std::{path::PathBuf, sync::Arc, thread::JoinHandle};

/// Todo lo que llega de otros hilos.
#[derive(Clone, Debug)]
pub enum News {
    Core(Event),
    Convert(ConvertEvent),
    Weather(WeatherEvent),
    Web(WebEvent),
    Notes(NotificationEvent),
    Fps(FpsEvent),
    /// None: no hay GPU de la que leer.
    Gpu(Option<GpuReading>),
    /// Iconos de los programas favoritos.
    Icons(Vec<(PathBuf, Option<Arc<Pixels>>)>),
    Extra(crate::services_b::NewsB),
    Hub(HubNews),
    /// Lo que piden los widgets del escritorio.
    Desk(islet_widgets::Action),
}
pub type Post = Arc<dyn Fn(News) + Send + Sync>;

pub struct Services {
    post: Post,
    convert: Option<Converter>,
    weather: Option<Weather>,
    web: Option<Browser>,
    notes: Option<Notifications>,
    fps: Option<Fps>,
    gpu: Option<GpuSensors>,
    pub desk: crate::desk::Service,
    /// Colores de un tema propio, para el navegador.
    skin: Option<islet_web::Style>,
    /// Lo último aplicado a los servicios encendidos.
    offline: bool,
    place: Option<Place>,
    theme: Theme,
    engine: SearchEngine,
    leaving: Vec<JoinHandle<()>>,
    pub extra: crate::services_b::Extra,
    pub hub: HubServices,
}

impl Services {
    pub fn new(post: Post) -> Self {
        Self {
            extra: crate::services_b::Extra::new(post.clone()), hub: HubServices::new(post.clone()), post, convert: None, weather: None, web: None, notes: None, fps: None, gpu: None, desk: Default::default(), skin: None,
            offline: false, place: None, theme: Theme::default(), engine: SearchEngine::default(), leaving: Vec::new(),
        }
    }
    /// Suelta algo fuera del hilo de la interfaz. Se espera al salir.
    fn discard<T: Send + 'static>(&mut self, t: Option<T>) {
        let Some(t) = t else { return };
        self.leaving.retain(|h| !h.is_finished());
        self.leaving.extend(std::thread::Builder::new().name("islet-cierre".into()).spawn(move || drop(t)).ok());
    }

    /// Deja los servicios como dice la configuración. Se puede llamar cuantas veces haga falta.
    pub fn sync(&mut self, c: &Config) {
        islet_net::set_offline(c.offline);
        self.extra.sync(c);
        let place = c.place.clone();
        self.offline = c.offline;
        match &self.weather {
            Some(w) => {
                w.set_offline(c.offline);
                if self.place != place {
                    w.set_place(place.clone());
                }
            }
            None if place.is_some() => {
                self.place = place.clone();
                self.start_weather();
            }
            None => {}
        }
        self.place = place;
        let (theme, engine) = (c.theme, SearchEngine::from_id(&c.search_engine));
        if let Some(w) = &self.web {
            w.set_offline(c.offline);
            if self.theme != theme {
                w.set_theme(theme);
            }
            if self.engine != engine {
                w.set_engine(engine);
            }
        }
        (self.theme, self.engine) = (theme, engine);
        if c.notifications && self.notes.is_none() {
            let post = self.post.clone();
            self.notes = Some(Notifications::start(Arc::new(move |e| post(News::Notes(e)))));
        } else if !c.notifications {
            let old = self.notes.take();
            self.discard(old);
        }
        self.hub.sync(c);
    }

    // --- Convertidor ---

    /// Lo arranca si no lo estaba: buscar códecs, Office y ffmpeg tarda, y así va avanzando mientras se arrastra.
    pub fn warm(&mut self) -> bool {
        if self.convert.is_none() {
            let post = self.post.clone();
            self.convert = Converter::start(Settings::default(), Arc::new(move |e| post(News::Convert(e)))).ok();
        }
        self.convert.is_some()
    }
    /// None mientras no se sepa.
    pub fn targets(&self, files: &[PathBuf]) -> Option<Vec<Target>> {
        let c = self.convert.as_ref().filter(|c| c.ready())?;
        Some(state::by_use(files, c.targets_for(files)))
    }
    pub fn enqueue(&mut self, files: Vec<PathBuf>, target: Target) -> Option<JobId> {
        self.warm();
        // Las fotos que ya venían con pérdida no ganan nada guardadas sin ella, y el PDF pesaría diez veces más.
        let lossy = files.iter().any(|f| matches!(state::ext(f).as_str(), "heic" | "heif" | "avif" | "webp"));
        let o = islet_convert::Options { pdf_photos_as_jpeg: lossy, ..Default::default() };
        self.convert.as_ref().map(|c| c.enqueue(files, target, o))
    }
    pub fn cancel(&self, id: JobId) {
        if let Some(c) = &self.convert {
            c.cancel(id);
        }
    }

    // --- Clima ---

    fn start_weather(&mut self) {
        let post = self.post.clone();
        self.weather = Weather::start(self.place.clone(), self.offline, Arc::new(move |e| post(News::Weather(e)))).ok();
    }
    pub fn search_city(&mut self, name: &str) -> Option<u64> {
        if self.weather.is_none() {
            self.start_weather();
        }
        self.weather.as_ref().map(|w| w.search_city(name))
    }
    pub fn refresh_weather(&self) {
        if let Some(w) = &self.weather {
            w.refresh();
        }
    }

    // --- Navegador ---

    /// `island`: en píxeles físicos. `what`: dirección o búsqueda; None lo muestra u oculta.
    pub fn browse(&mut self, island: ScreenRect, what: Option<String>) -> bool {
        if self.offline {
            return false;
        }
        if self.web.is_none() {
            let post = self.post.clone();
            let o = islet_web::Options { engine: self.engine, theme: self.theme, offline: self.offline, ..Default::default() };
            self.web = Browser::start(o, Arc::new(move |e| post(News::Web(e)))).ok();
            if let (Some(w), Some(s)) = (&self.web, self.skin) {
                w.set_style(Some(s));
            }
        }
        let Some(w) = &self.web else { return false };
        match what {
            Some(s) => w.open(island, s),
            None => w.toggle(island),
        }
        true
    }

    /// Colores de un tema propio, o de vuelta a los de siempre.
    pub fn dress_web(&mut self, s: Option<islet_web::Style>) {
        self.skin = s;
        self.extra.dress(s);
        if let Some(w) = &self.web {
            w.set_style(s);
        }
    }

    // --- Notificaciones ---

    pub fn notes(&self) -> Option<&Notifications> {
        self.notes.as_ref()
    }
    pub fn open_notification_settings() {
        notifications::open_settings();
    }

    // --- Medidas ---

    /// Muestra el aviso de administrador: solo tras un clic del usuario.
    pub fn start_fps(&mut self, owner: isize) -> Result<(), u32> {
        let old = self.fps.take();
        self.discard(old);
        let post = self.post.clone();
        self.fps = Some(start_fps(owner, Arc::new(move |e| post(News::Fps(e)))).map_err(|e| e.code().0 as u32)?);
        Ok(())
    }
    pub fn stop_fps(&mut self) {
        let old = self.fps.take();
        self.discard(old);
    }
    /// Solo mientras se ve: consultarla impide que la GPU de una portátil descanse. true si acaba de apagarse.
    pub fn gpu(&mut self, on: bool) -> bool {
        if on && self.gpu.is_none() {
            let post = self.post.clone();
            self.gpu = Some(GpuSensors::start(Arc::new(move |g| post(News::Gpu(g)))));
        } else if !on && self.gpu.is_some() {
            let old = self.gpu.take();
            self.discard(old);
            return true;
        }
        false
    }

    /// Suelta todo a la vez y devuelve los hilos que hay que esperar antes de terminar el proceso: si no, podrían
    /// quedar vivos ffmpeg, Office o WebView2.
    pub fn close(mut self) -> Vec<JoinHandle<()>> {
        let (a, b, c, d, e, f) = (self.convert.take(), self.weather.take(), self.web.take(), self.notes.take(), self.fps.take(), self.gpu.take());
        self.discard(a);
        self.discard(b);
        self.discard(c);
        self.discard(d);
        self.discard(e);
        self.discard(f);
        self.leaving.extend(self.extra.close());
        self.leaving.extend(self.hub.close());
        self.leaving.extend(self.desk.close());
        std::mem::take(&mut self.leaving)
    }
}
