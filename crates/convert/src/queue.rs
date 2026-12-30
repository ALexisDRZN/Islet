//! Cola de trabajos: un carril ligero en paralelo (imágenes y PDF), uno para Office y uno para ffmpeg.
use crate::{
    err::{Ctx, Fail, Res}, ffmpeg, office::{App, Office}, out::{self, Work}, pdf, pdftext, render,
    targets::{self, Kind}, wic::{self, Wic}, Callback, ConvertEvent, Failure, JobId, Options, Outcome, Settings, Target,
};
use std::{
    collections::{HashMap, VecDeque}, path::{Path, PathBuf}, sync::{atomic::{AtomicBool, AtomicU64, Ordering}, Arc, Condvar, Mutex, MutexGuard}, thread::JoinHandle, time::{Duration, Instant},
};
use windows::Win32::{Graphics::Imaging::GUID_ContainerFormatTiff, System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL}};

const LIGHT: usize = 0;
const OFFICE: usize = 1;
const MEDIA: usize = 2;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

struct Unit { job: Arc<Job>, index: usize, files: Vec<PathBuf> }
struct Job { id: JobId, target: Target, opts: Options, cancel: AtomicBool, files: usize, start: Instant, state: Mutex<State>, emit: Mutex<()> }
#[derive(Default)]
struct State { parts: Vec<f32>, left: usize, results: Vec<Option<Vec<PathBuf>>>, failures: Vec<(usize, Failure)>, skipped: Vec<PathBuf>, notes: Vec<String>, started: bool, shown: f32, last: Option<Instant> }

struct Shared { queues: Mutex<[VecDeque<Unit>; 3]>, wake: Condvar, jobs: Mutex<HashMap<JobId, Arc<Job>>>, next: AtomicU64, stop: AtomicBool, cb: Callback }

/// Convertidor en segundo plano. Al soltarlo cancela todo, limpia los temporales y espera a sus hilos sin emitir más eventos.
pub struct Converter { shared: Arc<Shared>, threads: Vec<JoinHandle<()>>, aside: Mutex<Vec<JoinHandle<()>>> }

impl Converter {
    pub fn start(settings: Settings, callback: Callback) -> std::io::Result<Self> {
        ffmpeg::configure(settings.ffmpeg);
        let shared = Arc::new(Shared { queues: Default::default(), wake: Condvar::new(), jobs: Default::default(), next: AtomicU64::new(1), stop: AtomicBool::new(false), cb: callback });
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        let mut c = Self { shared, threads: Vec::new(), aside: Default::default() };
        for (lane, n) in [(LIGHT, (cores / 2).clamp(2, 6)), (OFFICE, 1), (MEDIA, 2)] {
            for _ in 0..n {
                let s = c.shared.clone();
                c.threads.push(std::thread::Builder::new().name("islet-convert".into()).stack_size(8 << 20).spawn(move || worker(&s, lane))?);
            }
        }
        // Adelanta la búsqueda de códecs, Office y ffmpeg para que el primer arrastre sea inmediato. Los
        // códecs no se esperan al cerrar porque en frío tardan segundos; ffmpeg sí (ver `probe`).
        std::thread::Builder::new().spawn(targets::warm)?;
        c.probe();
        Ok(c)
    }
    /// Cambia la ruta de ffmpeg sin reiniciar; se prueba en segundo plano.
    pub fn configure(&self, settings: Settings) {
        ffmpeg::configure(settings.ffmpeg);
        self.probe();
    }
    /// Se espera en `Drop`: si el proceso terminara a mitad de crear ffmpeg, este quedaría congelado para siempre.
    fn probe(&self) {
        let s = self.shared.clone();
        self.aside(move || { ffmpeg::find(&|| if s.stop.load(Ordering::Relaxed) { Err(Fail::Cancelled) } else { Ok(()) }); });
    }
    /// Tarea suelta que `Drop` también espera.
    fn aside(&self, f: impl FnOnce() + Send + 'static) {
        let mut p = lock(&self.aside);
        p.retain(|t| !t.is_finished());
        p.extend(std::thread::Builder::new().spawn(f).ok());
    }
    /// `true` cuando `targets_for`, `accepts` y `engines` ya no hacen esperar al hilo de la interfaz.
    pub fn ready(&self) -> bool { targets::ready() }
    /// Formatos posibles; igual que la función libre.
    pub fn targets_for(&self, files: &[PathBuf]) -> Vec<Target> { targets::targets_for(files) }

    /// Encola y regresa de inmediato.
    pub fn enqueue(&self, files: Vec<PathBuf>, target: Target, options: Options) -> JobId {
        let id = JobId(self.shared.next.fetch_add(1, Ordering::Relaxed));
        let count = files.len();
        let (skipped, files): (Vec<_>, Vec<_>) = files.into_iter().partition(|f| targets::is_already(f, target));
        let units: Vec<Vec<PathBuf>> = if target == Target::MergePdf && !files.is_empty() { vec![files] } else { files.into_iter().map(|f| vec![f]).collect() };
        let n = units.len();
        let job = Arc::new(Job {
            id, target, opts: options, cancel: AtomicBool::new(false), files: count, start: Instant::now(), emit: Mutex::new(()),
            state: Mutex::new(State { parts: vec![0.0; n], left: n, results: vec![None; n], skipped, ..Default::default() }),
        });
        // Se anota antes de avisar: el propio aviso ya puede cancelarlo.
        lock(&self.shared.jobs).insert(id, job.clone());
        self.shared.send(ConvertEvent::Queued { id, target, files: count });
        if n == 0 { self.shared.finish(&job); return id; }
        let mut q = lock(&self.shared.queues);
        for (index, files) in units.into_iter().enumerate() { q[lane(&files, target)].push_back(Unit { job: job.clone(), index, files }); }
        drop(q);
        self.shared.wake.notify_all();
        id
    }
    /// Cancela lo pendiente y lo que está en curso. Llegará `Finished` con `cancelled = true`.
    pub fn cancel(&self, id: JobId) {
        let Some(job) = lock(&self.shared.jobs).get(&id).cloned() else { return };
        job.cancel.store(true, Ordering::Relaxed);
        let mut waiting = Vec::new();
        for q in lock(&self.shared.queues).iter_mut() {
            for u in std::mem::take(q) { if u.job.id == id { waiting.push(u) } else { q.push_back(u) } }
        }
        if waiting.is_empty() { return; }
        // En otro hilo: así se puede cancelar desde el propio callback sin bloquearse.
        let s = self.shared.clone();
        self.aside(move || for u in waiting { s.done(&u, Err(Fail::Cancelled)); });
    }
    pub fn cancel_all(&self) { let ids: Vec<_> = lock(&self.shared.jobs).keys().copied().collect(); ids.into_iter().for_each(|i| self.cancel(i)); }
    /// Hay trabajos sin terminar.
    pub fn busy(&self) -> bool { !lock(&self.shared.jobs).is_empty() }
}
impl Drop for Converter {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        lock(&self.shared.jobs).values().for_each(|j| j.cancel.store(true, Ordering::Relaxed));
        // Tomar el candado garantiza que nadie se duerma justo después de mirar `stop`.
        lock(&self.shared.queues).iter_mut().for_each(VecDeque::clear);
        self.shared.wake.notify_all();
        for t in self.threads.drain(..).chain(std::mem::take(&mut *lock(&self.aside))) { let _ = t.join(); }
    }
}
fn lane(files: &[PathBuf], target: Target) -> usize {
    match files.first().and_then(|f| targets::kind(f)) {
        Some(Kind::Word | Kind::Excel | Kind::PowerPoint) => OFFICE,
        Some(Kind::Pdf) if target == Target::Docx => OFFICE,
        Some(Kind::Video | Kind::Audio) => MEDIA,
        Some(Kind::Image) if matches!(target, Target::Mp4 | Target::Webm) => MEDIA,
        _ => LIGHT,
    }
}

impl Shared {
    fn send(&self, e: ConvertEvent) { if !self.stop.load(Ordering::Relaxed) { (self.cb)(e); } }
    fn progress(&self, job: &Job, index: usize, f: f32) {
        let _order = lock(&job.emit);
        let (fraction, done, total) = {
            let mut s = lock(&job.state);
            s.parts[index] = s.parts[index].max(f);
            if s.last.is_some_and(|t| t.elapsed() < Duration::from_millis(50)) { return; }
            s.last = Some(Instant::now());
            // Nunca 100 % antes de `Finished`.
            s.shown = s.shown.max((s.parts.iter().sum::<f32>() / s.parts.len() as f32).min(0.99));
            (s.shown, if s.parts.len() == 1 && s.skipped.is_empty() { 0 } else { s.parts.len() - s.left + s.skipped.len() }, job.files)
        };
        self.send(ConvertEvent::Progress { id: job.id, fraction, done, total });
    }
    fn done(&self, u: &Unit, r: Res<Vec<PathBuf>>) {
        let last = {
            let mut s = lock(&u.job.state);
            s.parts[u.index] = 1.0;
            match r {
                Ok(p) => s.results[u.index] = Some(p),
                Err(Fail::Cancelled) => {}
                Err(Fail::In(file, message)) => s.failures.push((u.index, Failure { file, message })),
                Err(Fail::Msg(message)) => s.failures.push((u.index, Failure { file: u.files[0].clone(), message })),
            }
            s.left -= 1;
            s.left == 0
        };
        if last { self.finish(&u.job); } else { self.progress(&u.job, u.index, 1.0); }
    }
    fn finish(&self, job: &Job) {
        lock(&self.jobs).remove(&job.id);
        let _order = lock(&job.emit);
        let mut s = std::mem::take(&mut *lock(&job.state));
        s.failures.sort_by_key(|f| f.0);
        s.notes.sort();
        s.notes.dedup();
        let outcome = Outcome {
            outputs: s.results.into_iter().flatten().flatten().collect(), failures: s.failures.into_iter().map(|f| f.1).collect(), skipped: s.skipped, notes: s.notes,
            cancelled: job.cancel.load(Ordering::Relaxed), elapsed: job.start.elapsed(),
        };
        self.send(ConvertEvent::Finished { id: job.id, outcome });
    }
}

fn worker(s: &Shared, lane: usize) {
    // SAFETY: pseudo-identificador del hilo actual. Los juegos y la interfaz van primero.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    let mut office = Office::default();
    let mut wic = None;
    loop {
        let unit = {
            let mut q = lock(&s.queues);
            loop {
                if s.stop.load(Ordering::Relaxed) { return; }
                if let Some(u) = q[lane].pop_front() { break u; }
                if lane == OFFICE {
                    // Sin más documentos en espera, Office se cierra enseguida.
                    drop(q);
                    office.idle();
                    q = lock(&s.queues);
                    if !q[lane].is_empty() || s.stop.load(Ordering::Relaxed) { continue; }
                }
                q = s.wake.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        let job = &unit.job;
        let first = !std::mem::replace(&mut lock(&job.state).started, true);
        if first && !job.cancel.load(Ordering::Relaxed) { let _order = lock(&job.emit); s.send(ConvertEvent::Started { id: job.id }); }
        let report = |f: f32| s.progress(job, unit.index, f);
        let note = |n: String| lock(&job.state).notes.push(n);
        let ctx = Ctx { cancel: &job.cancel, opts: &job.opts, report: &report, note: &note };
        // Un códec o un PDF retorcido no debe tumbar la isla (solo protege si se compila con panic = "unwind").
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&unit, &mut office, &mut wic, &ctx)))
            .unwrap_or_else(|_| Err("El archivo tiene un contenido que Islet no pudo procesar.".into()));
        s.done(&unit, r);
    }
}

fn run(u: &Unit, office: &mut Office, wic: &mut Option<Wic>, ctx: &Ctx) -> Res<Vec<PathBuf>> {
    ctx.check()?;
    let target = u.job.target;
    let src = &std::path::absolute(&u.files[0])?;
    for f in &u.files {
        let m = f.metadata().map_err(|e| Fail::from(e).of(f))?;
        if m.is_dir() { return Err(Fail::from("Es una carpeta: arrastra los archivos que contiene.").of(f)); }
        if m.len() == 0 { return Err(Fail::from("El archivo está vacío.").of(f)); }
        if wic::cut(f) { (ctx.note)(format!("{} parece incompleta: puede faltarle una parte.", f.file_name().unwrap_or_default().to_string_lossy())); }
    }
    let kind = targets::kind(src).ok_or("Islet no sabe convertir este tipo de archivo.")?;
    let dest = match &ctx.opts.out_dir { Some(d) => std::path::absolute(d)?, None => src.parent().unwrap_or(Path::new(".")).to_owned() };
    let work = Arc::new(Work::new(&dest)?);
    let (stem, ext) = (out::stem(src), target.extension());
    let one = |name: &str| -> Res<Vec<PathBuf>> { ctx.check()?; Ok(vec![work.publish(name, &stem, ext)?]) };
    let folder = |name: &str| -> Res<Vec<PathBuf>> { ctx.check()?; Ok(vec![work.publish(name, &format!("{stem} (páginas)"), "")?]) };
    let file = format!("salida.{ext}");
    let to = work.path(&file);
    match (kind, target) {
        (Kind::Image | Kind::Pdf, Target::MergePdf) => {
            pdf::merge(&u.files, &to, &work.path(""), ctx)?;
            ctx.check()?;
            Ok(vec![work.publish(&file, &crate::imgpdf::merged_name(src), ext)?])
        }
        (Kind::Image, Target::Pdf) => { crate::imgpdf::create(std::slice::from_ref(src), &to, &work.path(""), ctx)?; one(&file) }
        (Kind::Image, Target::Mp4 | Target::Webm) | (Kind::Video | Kind::Audio, _) => { ffmpeg::convert(src, &to, target, ctx)?; one(&file) }
        (Kind::Image, _) => {
            let wic = match wic { Some(w) => w, None => wic.insert(Wic::new()?) };
            let d = wic::open_any(wic, src, &work.path("fuente.png"), ctx)?;
            let webp = targets::wic_webp();
            // Un TIFF de varias páginas da una imagen por página, salvo hacia TIFF.
            if d.container == GUID_ContainerFormatTiff && d.frames > 1 {
                std::fs::create_dir(work.path("paginas"))?;
                for i in 0..d.frames {
                    let n = d.frames as f32;
                    ctx.part(i as f32 / n, (i + 1) as f32 / n, |c| wic.save(&wic.frame(&d, i, c)?, target, &work.path("paginas").join(pdf::page_name(&stem, ext, i as usize, d.frames as usize)), webp, c))?;
                }
                return folder("paginas");
            }
            wic.save(&wic.frame(&d, 0, ctx)?, target, &to, webp, ctx)?;
            one(&file)
        }
        (Kind::Pdf, Target::Png | Target::Jpg) => {
            let (name, many) = render::images(src, &work, target, ctx)?;
            if many { folder(&name) } else { one(&name) }
        }
        (Kind::Pdf, Target::Txt) => { pdftext::extract(src, &to, ctx)?; one(&file) }
        (Kind::Pdf, Target::SplitPdf) => { pdf::split(src, &work, "paginas", ctx)?; folder("paginas") }
        (Kind::Pdf, Target::Docx) => {
            let doc = pdf::load(src, lopdf::Permissions::COPYABLE)?;
            if pdftext::scanned(&doc, ctx) { (ctx.note)("Este PDF es un escaneo: Word intenta reconocer el texto, así que conviene revisar el resultado.".into()); }
            let locked = doc.encryption_state.is_some();
            drop(doc);
            // Word no abre algunos PDF cifrados aunque no pidan contraseña.
            let open = work.path("abierto.pdf");
            if locked { pdf::plain(src, &open)?; }
            let src = if locked { &open } else { src };
            office.convert(App::Word, src, &work, true, ctx)?;
            one("documento.docx")
        }
        (k @ (Kind::Word | Kind::Excel | Kind::PowerPoint), Target::Pdf) => {
            office.convert(App::for_kind(k).ok_or("Falta Office.")?, src, &work, false, ctx)?;
            one("documento.pdf")
        }
        _ => Err("Esa conversión no es posible.".into()),
    }
}
