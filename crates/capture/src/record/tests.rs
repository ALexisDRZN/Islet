//! Grabaciones de verdad, siempre de una ventana propia. Las que abren ventana van con `--ignored`; las que revisan el
//! archivo necesitan `ISLET_FFMPEG` (carpeta con ffmpeg y ffprobe).
use super::*;
use crate::testkit::{paint_delay, temp, TestWindow, COLORS};
use std::{process::Command, sync::{atomic::{AtomicU64, Ordering::Relaxed}, Mutex}};

/// Pitido inventado, a la vez que el destello de la ventana.
struct Beeper {
    at: i64,
    paused: bool,
}
impl sound::Source for Beeper {
    fn drain(&mut self, take: &mut dyn FnMut(Option<i64>, &[f32])) {
        const PACKET: i64 = 100_000;
        let until = now() - 50_000;
        if self.at == 0 || self.paused {
            self.at = until / PACKET * PACKET;
        }
        while self.at + PACKET < until {
            // Como WASAPI: mientras nadie suena, no llega nada.
            if self.at % HNS < 2_000_000 {
                let d: Vec<f32> = (0..480).flat_map(|i| [(i as f32 * 0.13).sin() * 0.5; 2]).collect();
                take(Some(self.at), &d);
            }
            self.at += PACKET;
        }
    }
    fn pause(&mut self) {
        self.paused = true;
    }
    fn resume(&mut self) {
        self.paused = false;
        self.at = 0;
    }
}

/// Una noche dormida no son ocho horas de video.
#[test]
fn dormir_cuenta_como_pausa() {
    let mut c = Clock::new(1_000);
    assert!(!c.step(1_000 + HNS / 60) && !c.step(1_000 + HNS));
    assert!(!c.step(1_000 + 3 * HNS), "un tirón de dos segundos todavía es tiempo real");
    let wake = 1_000 + 3 * HNS + 8 * 3600 * HNS;
    assert!(c.step(wake));
    assert_eq!(wake - c.start, 3 * HNS);
    // Una pausa larga pedida por el usuario se descuenta una sola vez.
    c.skip(wake, wake + 60 * HNS);
    assert!(!c.step(wake + 61 * HNS));
    assert_eq!(c.last - c.start, 4 * HNS);
}
/// Lo pedido durante «Preparando…» no se pierde.
#[test]
fn ordenes_antes_de_empezar() {
    let mut e = Early::default();
    [Order::Pause(true), Order::Mute(Kind::Microphone)].into_iter().for_each(|o| e.take(o));
    assert!(e.paused && !e.stop && e.mute == [Kind::Microphone]);
    e.take(Order::Pause(false));
    e.take(Order::Stop(End::Asked));
    assert!(!e.paused && e.stop);
}

struct Session {
    recorder: Option<Recorder>,
    news: Arc<Mutex<Vec<News>>>,
}
impl Session {
    fn new(source: Source, crop: Option<Zone>, folder: &Path, video: VideoOptions, free: Free, beep: bool) -> Self {
        let news = Arc::new(Mutex::new(Vec::new()));
        let n = news.clone();
        let spec = Spec { source, crop, folder: folder.into(), video, own_windows: Vec::new() };
        let extra = move || if beep { vec![(Kind::System, Box::new(Beeper { at: 0, paused: false }) as Box<dyn sound::Source>)] } else { Vec::new() };
        let s = Self { recorder: Some(Recorder::spawn(spec, Arc::new(move |e| n.lock().unwrap().push(e)), free, extra)), news };
        while s.news.lock().unwrap().is_empty() {
            wait(0.01);
        }
        s
    }
    fn r(&self) -> &Recorder {
        self.recorder.as_ref().unwrap()
    }
    fn finish(mut self) -> (std::result::Result<Recorded, String>, Vec<Progress>) {
        drop(self.recorder.take());
        let mut done = None;
        let mut progress = Vec::new();
        for n in self.news.lock().unwrap().drain(..) {
            match n {
                News::Progress(p) => progress.push(p),
                News::Done(d) => done = Some(Ok(d)),
                News::Cancelled => done = Some(Err("cancelada".into())),
                News::Failed(e) => done = Some(Err(e)),
            }
        }
        (done.unwrap(), progress)
    }
}
fn plenty() -> Free {
    Box::new(|_| u64::MAX)
}
fn wait(secs: f32) {
    std::thread::sleep(Duration::from_secs_f32(secs));
}
fn tool(name: &str, args: &[&str]) -> Vec<u8> {
    let dir = std::env::var("ISLET_FFMPEG").expect("falta ISLET_FFMPEG");
    let o = Command::new(Path::new(&dir).join(name)).args(["-v", "error"]).args(args).output().unwrap();
    assert!(o.status.success() && o.stderr.is_empty(), "{name}: {}", String::from_utf8_lossy(&o.stderr));
    o.stdout
}
fn probe(path: &str, what: &str, stream: &str) -> String {
    String::from_utf8(tool("ffprobe", &["-count_frames", "-select_streams", stream, "-show_entries", what, "-of", "default=nw=1", path])).unwrap()
}
fn value(s: &str, key: &str) -> f64 {
    let v = s.lines().find_map(|l| l.strip_prefix(&format!("{key}="))).unwrap_or_else(|| panic!("sin {key} en {s}"));
    v.split_once('/').map_or_else(|| v.parse().unwrap(), |(a, b)| a.parse::<f64>().unwrap() / b.parse::<f64>().unwrap())
}

/// Con otro programa codificando video en la misma tarjeta, a esta le llegan menos cuadros y Windows pinta tarde: el
/// archivo sale bien, pero no hay con qué medir la sincronía. Entonces se repite.
#[test]
#[ignore = "abre una ventana unos segundos"]
fn graba_imagen_y_sonido_a_la_vez() {
    assert!((0..5).any(|_| {
        let measured = image_and_sound();
        if !measured {
            eprintln!("la tarjeta de video estaba ocupada: otra vez");
            wait(4.0);
        }
        measured
    }), "la tarjeta de video estuvo ocupada todo el tiempo");
}
/// Graba y revisa el archivo. False si la PC no dio abasto para medir.
fn image_and_sound() -> bool {
    let dir = temp("grabar");
    let w = TestWindow::open(481, 271);
    let video = VideoOptions { fps: Fps::Sixty, ..Default::default() };
    let s = Session::new(Source::Window(w.hwnd), None, &dir, video, plenty(), true);
    wait(3.0);
    s.r().pause(true);
    wait(1.3);
    s.r().pause(false);
    wait(2.5);
    let (done, progress) = s.finish();
    let done = done.unwrap();
    eprintln!("{done:?}\n{progress:?}");
    assert_eq!((done.size, done.end), ((480, 270), End::Asked));
    assert!((5.0..6.6).contains(&done.duration.as_secs_f64()), "sin contar la pausa");
    assert!(progress.iter().any(|p| p.paused) && progress.last().unwrap().bytes > 0);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "sin archivo provisional");

    let path = done.path.to_str().unwrap();
    let v = probe(path, "stream=codec_name,width,height,avg_frame_rate,nb_read_frames,duration,color_space,color_range,has_b_frames", "v:0");
    let a = probe(path, "stream=codec_name,sample_rate,channels,duration,start_time", "a:0");
    eprintln!("{v}{a}");
    let secs = done.duration.as_secs_f64();
    assert!(v.contains("h264") && v.contains("bt709") && a.contains("aac"));
    assert!((value(&v, "duration") - secs).abs() < 0.05 && (value(&a, "duration") - secs).abs() < 0.08);
    let frames = value(&v, "nb_read_frames");
    eprintln!("cuadros: {frames} de {}", secs * 60.0);
    if frames < secs * 60.0 * 0.97 {
        assert!(frames > secs * 10.0);
        std::fs::remove_dir_all(&dir).unwrap();
        return false;
    }

    // Colores: el centro de cada recuadro, contra lo que se dibujó.
    let rgb = tool("ffmpeg", &["-i", path, "-frames:v", "1", "-vf", "scale=in_color_matrix=bt709:in_range=tv:out_range=pc,format=rgb24", "-f", "rawvideo", "-"]);
    for (i, c) in COLORS.iter().enumerate() {
        let at = (30 * 480 + i * 60 + 30) * 3;
        let want = [(c >> 16) as u8, (c >> 8) as u8, *c as u8];
        eprintln!("color {want:?} -> {:?}", &rgb[at..at + 3]);
        assert!(rgb[at..at + 3].iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 6));
    }

    // Sincronía: cuándo empieza cada destello y cuándo cada pitido, según el archivo.
    let gray = tool("ffmpeg", &["-i", path, "-vf", "crop=100:60:40:80,scale=1:1,fps=240,format=gray", "-f", "rawvideo", "-"]);
    let pcm = tool("ffmpeg", &["-i", path, "-ac", "1", "-ar", "48000", "-f", "s16le", "-"]);
    let pcm: Vec<i16> = pcm.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
    let rises = |on: Vec<bool>, rate: f64| -> Vec<f64> { on.windows(2).enumerate().filter(|(_, w)| !w[0] && w[1]).map(|(i, _)| i as f64 / rate).collect() };
    let light = rises(gray.iter().map(|v| *v > 128).collect(), 240.0);
    let loud = rises(pcm.chunks(48).map(|c| c.iter().any(|v| v.unsigned_abs() > 3000)).collect(), 1000.0);
    let loud: Vec<f64> = loud.iter().enumerate().filter(|(i, t)| *i == 0 || **t - loud[i - 1] > 0.5).map(|(_, t)| *t).collect();
    eprintln!("destellos {light:.3?}\npitidos {loud:.3?}");
    eprintln!("la ventana tardó hasta {:.0} ms en pintar", paint_delay() * 1000.0);
    let mut seen = 0;
    for l in &light {
        let d = loud.iter().map(|p| p - l).min_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap();
        eprintln!("desfase {:.0} ms", d * 1000.0);
        // Un destello cortado por la pausa puede no tener pareja.
        if d.abs() < 0.3 {
            // El pitido sale en punto; el destello, cuando la ventana logra pintarse y Windows lo enseña (un cuadro o dos).
            assert!((-paint_delay() - 0.045..0.015).contains(&d), "imagen y sonido separados {d}, pintura {}", paint_delay());
            seen += 1;
        }
    }
    assert!(seen >= 4);
    std::fs::remove_dir_all(&dir).unwrap();
    true
}

#[test]
#[ignore = "abre una ventana unos segundos"]
fn se_cierra_bien_cuando_algo_falla() {
    let dir = temp("cierres");
    let check = |r: &Recorded, end: End| {
        assert_eq!(r.end, end);
        let v = probe(r.path.to_str().unwrap(), "stream=nb_read_frames,duration", "v:0");
        assert!(value(&v, "nb_read_frames") > 5.0, "{v}");
    };
    // El disco se va llenando.
    let mut w = TestWindow::open(400, 300);
    let calls = AtomicU64::new(0);
    let free: Free = Box::new(move |_| if calls.fetch_add(1, Relaxed) < 2 { u64::MAX } else { RESERVE - 1 });
    let s = Session::new(Source::Window(w.hwnd), Some(Zone::new(101, 33, 201, 183)), &dir, VideoOptions::default(), free, false);
    wait(3.0);
    assert!(s.r().is_finished(), "se detiene sola");
    let done = s.finish().0.unwrap();
    assert_eq!(done.size, (200, 182));
    check(&done, End::DiskFull);
    // Zona mínima: la codifica Windows.
    let s = Session::new(Source::Window(w.hwnd), Some(Zone::new(0, 0, 41, 33)), &dir, VideoOptions::default(), plenty(), false);
    wait(1.0);
    check(&s.finish().0.unwrap(), End::Asked);
    // Se cierra la ventana grabada.
    let s = Session::new(Source::Window(w.hwnd), None, &dir, VideoOptions::default(), plenty(), false);
    wait(1.0);
    w.close();
    wait(0.5);
    check(&s.finish().0.unwrap(), End::SourceGone);
    // Sin espacio, o sin ventana, no queda ningún archivo.
    let before = std::fs::read_dir(&dir).unwrap().count();
    let s = Session::new(Source::Window(w.hwnd), None, &dir, VideoOptions::default(), Box::new(|_| 5), false);
    assert!(s.finish().0.unwrap_err().contains("espacio"));
    let s = Session::new(Source::Window(w.hwnd), None, &dir, VideoOptions::default(), plenty(), false);
    assert!(s.finish().0.is_err());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), before);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Solo mira que haya pista y cuánto dura: lo que suene en la PC no se analiza ni se conserva.
#[test]
#[ignore = "abre una ventana unos segundos"]
fn sonido_de_la_pc() {
    let dir = temp("sonido");
    let w = TestWindow::open(400, 300);
    let video = VideoOptions { system_sound: true, ..Default::default() };
    let s = Session::new(Source::Window(w.hwnd), None, &dir, video, plenty(), false);
    wait(1.0);
    s.r().pause(true);
    s.r().pause(false);
    wait(1.0);
    let done = s.finish().0;
    let seen = done.as_ref().ok().map(|d| (d.duration.as_secs_f64(), probe(d.path.to_str().unwrap(), "stream=codec_name,duration", "a:0")));
    std::fs::remove_dir_all(&dir).unwrap();
    let (secs, a) = seen.unwrap_or_else(|| panic!("{done:?}"));
    assert!(a.contains("aac") && (value(&a, "duration") - secs).abs() < 0.08, "{secs} {a}");
}

/// Apagar el sonido a media grabación: esa pista calla desde ahí y el archivo sigue. Después, suspender lo cierra entero.
#[test]
#[ignore = "abre una ventana unos segundos"]
fn apagar_el_sonido_y_suspender() {
    let dir = temp("apagar");
    let w = TestWindow::open(400, 300);
    // Detener antes de que empiece no es un error ni deja archivo.
    let news = Arc::new(Mutex::new(Vec::new()));
    let n = news.clone();
    let spec = Spec { source: Source::Window(w.hwnd), crop: None, folder: dir.clone(), video: VideoOptions::default(), own_windows: Vec::new() };
    drop(Recorder::spawn(spec, Arc::new(move |e| n.lock().unwrap().push(e)), plenty(), Vec::new));
    assert!(matches!(&news.lock().unwrap()[..], [News::Cancelled]));
    assert!(std::fs::read_dir(&dir).map_or(0, |d| d.count()) == 0);

    // Una pausa pedida mientras se preparaba se cumple, y detenerla así deja un video válido.
    let news = Arc::new(Mutex::new(Vec::new()));
    let n = news.clone();
    let spec = Spec { source: Source::Window(w.hwnd), crop: None, folder: dir.clone(), video: VideoOptions::default(), own_windows: Vec::new() };
    let r = Recorder::spawn(spec, Arc::new(move |e| n.lock().unwrap().push(e)), plenty(), Vec::new);
    r.pause(true);
    wait(1.5);
    assert!(matches!(news.lock().unwrap().last(), Some(News::Progress(p)) if p.paused && p.elapsed < Duration::from_millis(300)));
    drop(r);
    assert!(matches!(news.lock().unwrap().last(), Some(News::Done(d)) if d.path.exists() && d.duration < Duration::from_millis(500)), "{:?}", news.lock().unwrap());

    let s = Session::new(Source::Window(w.hwnd), None, &dir, VideoOptions::default(), plenty(), true);
    let done = s.r().done();
    wait(2.2);
    s.r().mute(Kind::System);
    wait(2.2);
    s.r().stop(End::Suspended);
    let start = Instant::now();
    while !done.load(SeqCst) {
        assert!(start.elapsed() < Duration::from_millis(1800), "Windows no espera más");
        wait(0.005);
    }
    eprintln!("cerrado en {} ms", start.elapsed().as_millis());
    let (r, progress) = s.finish();
    let r = r.unwrap();
    assert_eq!(r.end, End::Suspended);
    assert!(progress[0].system_sound && !progress[0].microphone && !progress.last().unwrap().system_sound);
    let path = r.path.to_str().unwrap();
    let a = probe(path, "stream=duration", "a:0");
    assert!((value(&a, "duration") - r.duration.as_secs_f64()).abs() < 0.08, "la pista llega hasta el final");
    let pcm = tool("ffmpeg", &["-i", path, "-ac", "1", "-ar", "48000", "-f", "s16le", "-"]);
    let loud = |from: f64, to: f64| pcm.as_chunks::<2>().0[(from * 48000.0) as usize..(to * 48000.0) as usize].iter().any(|b| i16::from_le_bytes(*b).unsigned_abs() > 500);
    assert!(loud(0.0, 2.0) && !loud(2.5, 4.0), "nada después de apagarlo");
    std::fs::remove_dir_all(&dir).unwrap();
}
