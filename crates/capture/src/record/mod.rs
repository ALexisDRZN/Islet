//! Grabación de pantalla. Un solo hilo marca el paso: en cada cuadro toma la imagen más nueva, la convierte y la escribe, y
//! de paso vacía el sonido. Todo se fecha con el mismo reloj (QPC), así que imagen y sonido no se separan.
mod mp4;
pub(crate) use mp4::has_encoder;
pub(crate) mod sound;
mod video;

use crate::{files, os::{Com, Hide}, Zone};
use mp4::{Format, Mp4};
use sound::{Device, Mixer};
pub(crate) use sound::Kind;
use std::{path::{Path, PathBuf}, sync::{atomic::{AtomicBool, Ordering::SeqCst}, mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError}, Arc}, thread::JoinHandle, time::{Duration, Instant}};
use video::{Convert, Feed};
pub(crate) use video::Source;
use windows::{core::{Error, Result}, Win32::{Foundation::*, Media::MediaFoundation::*, System::{Performance::*, Threading::*}}};

/// Espacio que siempre se deja libre: alcanza para escribir el índice de una grabación larga y no ahoga a Windows.
const RESERVE: u64 = 300 << 20;
/// El sonido se escribe con este retraso para dar tiempo a que llegue.
const LATE: i64 = 2_000_000;
const HNS: i64 = 10_000_000;
/// Entre dos cuadros pasan milisegundos. Si pasa más que esto, la PC durmió: cuenta como pausa.
const JUMP: i64 = 2 * HNS;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fps {
    #[default]
    Thirty,
    Sixty,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoOptions {
    pub fps: Fps,
    /// Lo que suena en la PC. Apagado salvo que el usuario lo pida.
    pub system_sound: bool,
    /// Apagado salvo que el usuario lo pida.
    pub microphone: bool,
    pub cursor: bool,
    /// Que las ventanas de `Options::own_windows` no salgan en el video.
    pub hide_islet: bool,
}
impl Default for VideoOptions {
    fn default() -> Self {
        Self { fps: Fps::Thirty, system_sound: false, microphone: false, cursor: true, hide_islet: true }
    }
}

/// Cómo va la grabación. Llega al empezar, cada segundo, al pausar o seguir y al cerrarse el sonido.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    /// Sin contar las pausas.
    pub elapsed: Duration,
    pub bytes: u64,
    pub paused: bool,
    /// Lo que de verdad está abierto en este momento.
    pub system_sound: bool,
    pub microphone: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// La detuvo el usuario (o se cerró Islet).
    Asked,
    /// Queda poco espacio en el disco: se cerró antes de llenarlo.
    DiskFull,
    /// Se cerró la ventana o se desconectó el monitor.
    SourceGone,
    /// La PC se iba a suspender: se cerró antes.
    Suspended,
    /// El codificador falló a medias; lo grabado hasta ahí está completo.
    Broken,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Recorded {
    pub path: PathBuf,
    pub duration: Duration,
    pub bytes: u64,
    pub size: (u32, u32),
    /// Codificó la tarjeta de video.
    pub hardware: bool,
    pub end: End,
}
#[derive(Clone, Debug)]
pub(crate) enum News {
    Progress(Progress),
    Done(Recorded),
    /// Se detuvo antes de empezar: no hay archivo ni nada que explicar.
    Cancelled,
    Failed(String),
}

pub(crate) struct Spec {
    pub source: Source,
    /// Relativo al origen.
    pub crop: Option<Zone>,
    pub folder: PathBuf,
    pub video: VideoOptions,
    pub own_windows: Vec<isize>,
}
enum Order {
    Pause(bool),
    /// Cerrar ese dispositivo por lo que queda de grabación.
    Mute(Kind),
    Stop(End),
}
/// Por qué no hubo video.
enum No {
    Cancelled,
    Because(String),
}
impl From<String> for No {
    fn from(e: String) -> Self {
        No::Because(e)
    }
}
impl From<&str> for No {
    fn from(e: &str) -> Self {
        No::Because(e.into())
    }
}
/// Lo que se pide mientras se prepara: vale al arrancar.
#[derive(Default)]
struct Early {
    paused: bool,
    mute: Vec<Kind>,
    stop: bool,
}
impl Early {
    fn take(&mut self, o: Order) {
        match o {
            Order::Pause(on) => self.paused = on,
            Order::Mute(k) => self.mute.push(k),
            Order::Stop(_) => self.stop = true,
        }
    }
}
/// Al soltarlo, la grabación se cierra bien y se espera a que el archivo quede completo.
pub(crate) struct Recorder {
    orders: Sender<Order>,
    thread: Option<JoinHandle<()>>,
    /// El archivo ya quedó cerrado.
    done: Arc<AtomicBool>,
}
impl Recorder {
    pub fn start(spec: Spec, news: Arc<dyn Fn(News) + Send + Sync>) -> Self {
        Self::spawn(spec, news, Box::new(files::free_space), Vec::new)
    }
    fn spawn(spec: Spec, news: Arc<dyn Fn(News) + Send + Sync>, free: Free, extra: impl FnOnce() -> Vec<(Kind, Box<dyn sound::Source>)> + Send + 'static) -> Self {
        let (orders, rx) = channel();
        let done = Arc::new(AtomicBool::new(false));
        let d = done.clone();
        let thread = std::thread::Builder::new().name("islet-grabacion".into()).spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(spec, &rx, &*news, &free, extra())));
            d.store(true, SeqCst);
            news(match r {
                Ok(Ok(done)) => News::Done(done),
                Ok(Err(No::Cancelled)) => News::Cancelled,
                Ok(Err(No::Because(e))) => News::Failed(e),
                Err(_) => News::Failed("La grabación falló por dentro.".into()),
            });
        });
        Self { orders, thread: thread.ok(), done }
    }
    pub fn pause(&self, on: bool) {
        let _ = self.orders.send(Order::Pause(on));
    }
    pub fn mute(&self, k: Kind) {
        let _ = self.orders.send(Order::Mute(k));
    }
    pub fn stop(&self, why: End) {
        let _ = self.orders.send(Order::Stop(why));
    }
    pub fn done(&self) -> Arc<AtomicBool> {
        self.done.clone()
    }
    pub fn is_finished(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }
}
impl Drop for Recorder {
    fn drop(&mut self) {
        self.stop(End::Asked);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
type Free = Box<dyn Fn(&Path) -> u64 + Send>;

/// Reloj de Windows en unidades de 100 ns: el mismo con el que fecha WASAPI.
pub(crate) fn now() -> i64 {
    let (mut t, mut f) = (0, 1);
    // SAFETY: punteros a variables locales.
    unsafe {
        let _ = QueryPerformanceCounter(&mut t);
        let _ = QueryPerformanceFrequency(&mut f);
    }
    (t as i128 * HNS as i128 / f.max(1) as i128) as i64
}
fn explain(what: &str) -> impl Fn(Error) -> String + '_ {
    move |e| format!("{what} (0x{:08X}).", e.code().0)
}
fn full(e: &Error) -> bool {
    [ERROR_DISK_FULL, ERROR_HANDLE_DISK_FULL].iter().any(|d| e.code() == d.to_hresult())
}

struct Mf;
impl Mf {
    fn new() -> Result<Self> {
        // SAFETY: se empareja con MFShutdown en Drop.
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE).map(|()| Mf) }
    }
}
impl Drop for Mf {
    fn drop(&mut self) {
        let _ = unsafe { MFShutdown() };
    }
}

fn run(spec: Spec, orders: &Receiver<Order>, news: &dyn Fn(News), free: &Free, extra: Vec<(Kind, Box<dyn sound::Source>)>) -> std::result::Result<Recorded, No> {
    let _com = Com::new();
    let _mf = Mf::new().map_err(explain("A Windows le faltan los componentes multimedia"))?;
    // Que un programa que ocupe todo el procesador no deje huecos en el video.
    // SAFETY: el seudoidentificador del hilo actual siempre vale.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) };
    std::fs::create_dir_all(&spec.folder).map_err(|_| "No se puede escribir en la carpeta de videos.".to_string())?;
    if free(&spec.folder) < RESERVE {
        return Err("No hay espacio suficiente en el disco para grabar.".into());
    }
    let fps = if spec.video.fps == Fps::Sixty { 60 } else { 30 };
    let d3d = video::device().map_err(explain("La tarjeta de video no permite grabar"))?;
    let _hidden = spec.video.hide_islet.then(|| Hide::new(&spec.own_windows));
    let mut feed = Feed::open(&d3d, spec.source, spec.video.cursor, fps).map_err(explain("Windows no permite grabar eso"))?;

    let mut early = Early::default();
    orders.try_iter().for_each(|o| early.take(o));
    if early.stop {
        return Err(No::Cancelled);
    }
    let mut sources = extra;
    for (on, kind, what) in [(spec.video.system_sound, Kind::System, "el sonido de la PC"), (spec.video.microphone, Kind::Microphone, "el micrófono")] {
        if on && !early.mute.contains(&kind) {
            match Device::new(kind) {
                Ok(d) => sources.push((kind, Box::new(d))),
                // Pedir sonido y descubrir al final que no lo hay sería peor que no empezar.
                Err(e) if sound::no_device(e.code()) => return Err(format!("No hay dispositivo para grabar {what}.").into()),
                Err(e) => return Err(explain(&format!("No se pudo abrir {what}"))(e).into()),
            }
        }
    }
    let mut mixer = Mixer::new(sources);

    // El primer cuadro tarda unas decenas de milisegundos; una ventana minimizada nunca lo da.
    let until = Instant::now() + Duration::from_secs(3);
    while feed.last.is_none() {
        feed.refresh().map_err(explain("No se pudo leer la pantalla"))?;
        match orders.recv_timeout(if feed.last.is_none() { Duration::from_millis(5) } else { Duration::ZERO }) {
            Ok(o) => early.take(o),
            Err(RecvTimeoutError::Disconnected) => early.stop = true,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if early.stop {
            return Err(No::Cancelled);
        }
        early.mute.drain(..).for_each(|k| _ = mixer.shut(k));
        if feed.last.is_none() && (feed.is_closed() || Instant::now() > until) {
            return Err("La ventana no se está mostrando: no hay nada que grabar.".into());
        }
    }

    let whole = Zone::new(0, 0, feed.size.0 as i32, feed.size.1 as i32);
    let crop = spec.crop.map(|c| video::roomy(c, &whole));
    let part = crop.unwrap_or(whole);
    let (w, h) = video::output_size(part.w as u32, part.h as u32);
    let format = Format { w, h, fps };
    let path = files::free_name(&spec.folder, "Grabación", "mp4");
    let partial = path.with_extension("parcial.mp4");
    let fresh = |hardware| Mp4::create(&partial, &d3d, format, !mixer.is_empty(), hardware);
    // Muchas tarjetas no aceptan video muy chico. Y si el codificador está ocupado o roto, queda el de Windows.
    let mp4 = if w.min(h) < 160 { fresh(false) } else { fresh(true).or_else(|_| fresh(false)) }.map_err(|e| {
        let _ = std::fs::remove_file(&partial);
        explain("No se pudo iniciar el codificador de video")(e)
    })?;
    let mut convert = Convert::new(&d3d, feed.size, format).map_err(explain("La tarjeta de video no pudo convertir la imagen"))?;
    let hardware = mp4.hardware;

    // Lo que sonó mientras se preparaba todo no es de la grabación.
    mixer.skip();
    let mut tape = Tape { mp4, mixer, step: HNS / fps as i64, fps, clock: Clock::new(now()), next: 0, paused: early.paused };
    let result = tape.roll(&mut feed, &mut convert, crop, orders, news, || free(&spec.folder) >= RESERVE);
    let (end, error) = match result {
        Ok(e) => (e, None),
        Err(e) if full(&e) => (End::DiskFull, None),
        Err(e) => (End::Broken, Some(e)),
    };
    let duration = Duration::from_nanos((tape.time(tape.next) * 100) as u64);
    let closed = if tape.next == 0 { Err(error.unwrap_or_else(|| E_FAIL.into())) } else { tape.mp4.finish() };
    drop(tape.mixer);
    if let Err(e) = closed {
        let _ = std::fs::remove_file(&partial);
        return Err(explain("No se pudo terminar el archivo de video")(e).into());
    }
    // Si algo lo tiene abierto un instante, se queda con el nombre provisional: el video vale igual.
    let path = if files::rename(&partial, &path) { path } else { partial };
    let bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
    Ok(Recorded { path, duration, bytes, size: (w, h), hardware, end })
}

/// Lo que lleva la grabación, sin contar las pausas ni lo que la PC pasó dormida: el reloj de Windows no se para.
struct Clock {
    /// Instante cero, ya corrido.
    start: i64,
    last: i64,
}
impl Clock {
    fn new(now: i64) -> Self {
        Self { start: now, last: now }
    }
    /// Una vuelta más. true si desde la anterior pasó tanto que no cuenta.
    fn step(&mut self, now: i64) -> bool {
        let gap = now - std::mem::replace(&mut self.last, now);
        let slept = gap > JUMP;
        if slept {
            self.start += gap;
        }
        slept
    }
    fn skip(&mut self, since: i64, now: i64) {
        self.start += now - since;
        self.last = now;
    }
}

struct Tape {
    mp4: Mp4,
    mixer: Mixer,
    step: i64,
    fps: u32,
    clock: Clock,
    /// Próximo cuadro de video.
    next: i64,
    /// Se pidió pausar antes de empezar.
    paused: bool,
}
impl Tape {
    /// Instante del cuadro `n`, sin acumular redondeos.
    fn time(&self, n: i64) -> i64 {
        n * HNS / self.fps as i64
    }
    fn roll(&mut self, feed: &mut Feed, convert: &mut Convert, crop: Option<Zone>, orders: &Receiver<Order>, news: &dyn Fn(News), room: impl Fn() -> bool) -> Result<End> {
        convert.set_input(feed.last.as_ref().ok_or(E_FAIL)?, crop)?;
        self.clock = Clock::new(now());
        let mut second = 0;
        news(News::Progress(self.progress(now(), false)));
        let end = loop {
            if self.clock.step(now()) {
                // Lo que quedó en los dispositivos es de antes de dormir o de mientras.
                self.mixer.skip();
            }
            match if std::mem::take(&mut self.paused) { Ok(Order::Pause(true)) } else { orders.try_recv() } {
                Ok(Order::Pause(true)) => {
                    let since = now();
                    self.mixer.pause();
                    news(News::Progress(self.progress(since, true)));
                    // Dormido de verdad hasta que llegue otra orden.
                    let stopped = loop {
                        match orders.recv() {
                            Ok(Order::Pause(true)) => {}
                            Ok(Order::Mute(k)) => {
                                if self.mixer.shut(k) {
                                    news(News::Progress(self.progress(since, true)));
                                }
                            }
                            Ok(Order::Pause(false)) => break None,
                            Ok(Order::Stop(why)) => break Some(why),
                            Err(_) => break Some(End::Asked),
                        }
                    };
                    self.clock.skip(since, now());
                    if let Some(why) = stopped {
                        break why;
                    }
                    self.mixer.resume();
                    news(News::Progress(self.progress(now(), false)));
                }
                Ok(Order::Pause(false)) => {}
                Ok(Order::Mute(k)) => {
                    if self.mixer.shut(k) {
                        news(News::Progress(self.progress(now(), false)));
                    }
                }
                Ok(Order::Stop(why)) => break why,
                Err(TryRecvError::Disconnected) => break End::Asked,
                Err(TryRecvError::Empty) => {}
            }
            if feed.is_closed() {
                break End::SourceGone;
            }
            if feed.refresh()? {
                convert.set_input(feed.last.as_ref().ok_or(E_FAIL)?, crop)?;
            }
            let t = now() - self.clock.start;
            self.picture(convert, t)?;
            self.listen(t, t - LATE)?;
            if t / HNS > second {
                second = t / HNS;
                news(News::Progress(self.progress(now(), false)));
                self.mixer.follow();
                if !room() {
                    break End::DiskFull;
                }
            }
            let wait = self.time(self.next) - (now() - self.clock.start);
            // Nunca cero: con el codificador ocupado, esperar a que suelte un cuadro no debe gastar procesador.
            std::thread::sleep(Duration::from_nanos(wait.clamp(HNS / 1000, self.step) as u64 * 100));
        };
        // Video y sonido acaban a la vez.
        self.clock.step(now());
        let t = self.clock.last - self.clock.start;
        self.picture(convert, t)?;
        self.listen(t, self.time(self.next))?;
        Ok(end)
    }
    /// Escribe el cuadro que toca en `t`. Con ritmo fijo: una imagen quieta se repite, y el video se abre en cualquier editor.
    fn picture(&mut self, convert: &Convert, t: i64) -> Result<()> {
        let n = t * self.fps as i64 / HNS;
        if n < self.next {
            return Ok(());
        }
        // Si la PC se atrasó, los cuadros perdidos se saltan y el tiempo sigue siendo el real.
        if let Some(s) = convert.sample()? {
            self.mp4.frame(&s, self.time(n), self.time(n + 1) - self.time(n))?;
            self.next = n + 1;
        }
        Ok(())
    }
    fn listen(&mut self, t: i64, until: i64) -> Result<()> {
        self.mixer.listen(self.clock.start, t);
        let time = |f: i64| (f as i128 * HNS as i128 / sound::RATE as i128) as i64;
        while let Some((at, pcm)) = self.mixer.next(sound::frames(until)) {
            self.mp4.sound(&pcm, time(at), time(at + pcm.len() as i64 / 2) - time(at))?;
        }
        Ok(())
    }
    fn progress(&self, now: i64, paused: bool) -> Progress {
        Progress {
            elapsed: Duration::from_nanos((now - self.clock.start).max(0) as u64 * 100),
            bytes: self.mp4.bytes(),
            paused,
            system_sound: self.mixer.is_open(Kind::System),
            microphone: self.mixer.is_open(Kind::Microphone),
        }
    }
}
#[cfg(test)]
mod tests;
