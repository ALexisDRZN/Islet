//! Audio y video con un ffmpeg.exe local: sin consola, sin red, con progreso y cancelación.
use crate::{err::{Ctx, Fail, Res}, wic::Fmt, Target};
use std::{
    collections::HashSet, ffi::OsString, io::{BufRead, BufReader, Read, Write}, os::windows::process::CommandExt, path::{Path, PathBuf},
    process::{Child, Command, Stdio}, sync::{mpsc, Arc, Mutex, RwLock}, time::{Duration, Instant},
};
use std::os::windows::io::AsRawHandle;
use windows::Win32::{Foundation::{FILETIME, HANDLE}, System::Threading::{GetProcessIoCounters, GetProcessTimes, BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, IO_COUNTERS}};

/// Sin noticias de ffmpeg durante este tiempo se da por colgado.
const STALL: Duration = Duration::from_secs(120);
/// Lo mismo para las consultas rápidas (códecs y ficha de un archivo).
const QUERY: Duration = Duration::from_secs(20);
/// Solo archivos locales y formatos que contienen su propio audio, video o imagen. Una lista de reproducción (DASH, HLS, concat…)
/// disfrazada de .mp4 podría hacer que ffmpeg abriera otros archivos o un servidor de red (`//equipo/recurso`).
const SAFE: [&str; 4] = ["-protocol_whitelist", "file", "-format_whitelist",
    "mov,matroska,webm,avi,asf,mpeg,mpegts,mpegvideo,m4v,h264,hevc,flv,live_flv,mp3,wav,w64,aiff,flac,aac,ac3,eac3,dts,ogg,gif,webp_pipe,webp_anim,webp,png_pipe,jpeg_pipe,jpeg_mpf,mjpeg,bmp_pipe,tiff_pipe"];

pub(crate) struct Tool { pub exe: PathBuf, encoders: HashSet<String> }
impl Tool {
    fn has(&self, name: &str) -> bool { self.encoders.contains(name) }
    fn first(&self, names: &[&'static str]) -> Res<&'static str> {
        names.iter().copied().find(|n| self.has(n)).ok_or_else(|| "Este ffmpeg no incluye el códec necesario para ese formato.".into())
    }
}
/// Ruta fija de quien compila (`construir.ps1`). Lo que se publica no lleva ninguna: buscaría en una carpeta ajena.
const BUILT_IN: Option<&str> = option_env!("ISLET_FFMPEG_EXE");
static CUSTOM: RwLock<Option<PathBuf>> = RwLock::new(None);
#[allow(clippy::type_complexity)]
static FOUND: Mutex<Option<(Option<PathBuf>, Option<Arc<Tool>>)>> = Mutex::new(None);

pub(crate) fn configure(path: Option<PathBuf>) { *CUSTOM.write().unwrap_or_else(|e| e.into_inner()) = path; }

/// ¿`tool` puede responder sin arrancar ffmpeg ni esperar?
pub(crate) fn known() -> bool {
    let custom = CUSTOM.read().unwrap_or_else(|e| e.into_inner()).clone();
    FOUND.try_lock().is_ok_and(|f| f.as_ref().is_some_and(|(key, _)| *key == custom))
}
pub(crate) fn tool() -> Option<Arc<Tool>> { find(&|| Ok(())) }
/// Como `tool`, pero se puede interrumpir: entonces devuelve `None` y no recuerda nada.
pub(crate) fn find(check: &dyn Fn() -> Res<()>) -> Option<Arc<Tool>> {
    let custom = CUSTOM.read().unwrap_or_else(|e| e.into_inner()).clone();
    let mut found = FOUND.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((key, tool)) = &*found { if *key == custom && tool.as_ref().is_none_or(|t| t.exe.is_file()) { return tool.clone(); } }
    let beside = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("ffmpeg.exe")));
    let path = std::env::var_os("PATH").unwrap_or_default();
    let tool = custom.clone().into_iter().chain(beside).chain(BUILT_IN.map(PathBuf::from))
        .chain(std::env::split_paths(&path).map(|d| d.join("ffmpeg.exe")))
        .filter(|p| p.is_absolute() && p.is_file())
        .find_map(|exe| {
            let (ok, out) = ask(command(&exe).args(["-hide_banner", "-encoders"]), false, check).ok()?;
            let encoders: HashSet<String> = String::from_utf8_lossy(&out).lines().filter_map(|l| {
                let mut w = l.split_whitespace();
                (w.next()?.len() == 6).then(|| w.next().map(str::to_owned))?
            }).collect();
            (ok && encoders.len() > 5).then(|| Arc::new(Tool { exe, encoders }))
        });
    if check().is_err() { return None; }
    *found = Some((custom, tool.clone()));
    tool
}
pub(crate) fn can_webp() -> bool { tool().is_some_and(|t| t.has("libwebp")) }

fn command(exe: &Path) -> Command {
    let mut c = Command::new(exe);
    c.creation_flags(CREATE_NO_WINDOW.0 | BELOW_NORMAL_PRIORITY_CLASS.0).stdin(Stdio::null());
    c
}
/// Mata y espera a ffmpeg pase lo que pase.
struct Kill(Child);
impl Drop for Kill { fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); } }
impl Kill {
    /// Cambia mientras el proceso trabaje: suma su CPU y lo que lee y escribe. Al final de un MP4 grande ffmpeg pasa minutos
    /// recolocando el archivo sin informar de nada.
    fn pulse(&self) -> u64 {
        let h = HANDLE(self.0.as_raw_handle());
        let (mut t, mut io) = ([FILETIME::default(); 4], IO_COUNTERS::default());
        let [a, b, k, u] = &mut t;
        // SAFETY: identificador vivo del hijo y salidas locales.
        let _ = unsafe { (GetProcessTimes(h, a, b, k, u), GetProcessIoCounters(h, &mut io)) };
        t[2..].iter().map(|f| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64).sum::<u64>().wrapping_add(io.ReadTransferCount).wrapping_add(io.WriteTransferCount)
    }
}
/// Detecta un proceso que ya no hace nada.
struct Watch { last: u64, seen: Instant }
impl Watch {
    fn new() -> Self { Self { last: 0, seen: Instant::now() } }
    fn check(&mut self, child: &Kill) -> Res<()> {
        let now = child.pulse();
        if now != self.last { *self = Self { last: now, seen: Instant::now() }; }
        if self.seen.elapsed() > STALL { Err("ffmpeg dejó de responder.".into()) } else { Ok(()) }
    }
}
/// Ejecuta una consulta corta y devuelve si acabó bien y lo que escribió. Se puede cancelar y tiene límite de tiempo.
fn ask(c: &mut Command, errors: bool, check: &dyn Fn() -> Res<()>) -> Res<(bool, Vec<u8>)> {
    let pipe = |on: bool| if on { Stdio::piped() } else { Stdio::null() };
    let mut child = Kill(c.stdout(pipe(!errors)).stderr(pipe(errors)).spawn()?);
    let from: Option<Box<dyn Read + Send>> = if errors { child.0.stderr.take().map(|s| Box::new(s) as _) } else { child.0.stdout.take().map(|s| Box::new(s) as _) };
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new().spawn(move || {
        let mut v = Vec::new();
        if let Some(s) = from { let _ = s.take(1 << 20).read_to_end(&mut v); }
        let _ = tx.send(v);
    })?;
    let start = Instant::now();
    let text = loop {
        check()?;
        if start.elapsed() > QUERY { return Err("ffmpeg dejó de responder.".into()); }
        if let Ok(v) = rx.recv_timeout(Duration::from_millis(20)) { break v; }
    };
    // Cerró su salida: si no termina enseguida, `Kill` lo termina.
    loop {
        if let Some(s) = child.0.try_wait()? { return Ok((s.success(), text)); }
        check()?;
        if start.elapsed() > QUERY { return Ok((false, text)); }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Probe { pub secs: Option<f64>, pub video: Option<Stream>, /** La primera pista de sonido. */ pub audio: Option<Stream>, /** Códecs de todas las pistas de sonido. */ pub tracks: Vec<String>, /** Carátula incrustada. */ pub cover: Option<Stream>, pub subs: bool, pub raw: String }
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Stream { /** Número de pista dentro del archivo. */ pub at: u32, pub codec: String, pub detail: String }

pub(crate) fn clock(s: &str) -> Option<f64> {
    s.trim().split(':').try_fold(0.0, |acc, p| Some(acc * 60.0 + p.parse::<f64>().ok()?))
}
pub(crate) fn parse_probe(text: &str) -> Probe {
    let mut p = Probe { raw: text.to_owned(), ..Default::default() };
    for l in text.lines().map(str::trim) {
        if let Some(r) = l.strip_prefix("Duration: ") { p.secs = r.split(',').next().and_then(clock).filter(|s| *s > 0.0); }
        let Some(at) = l.strip_prefix("Stream #0:") else { continue };
        let at = at.split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse().ok()).unwrap_or(0);
        let stream = |kind: &str| l.split_once(kind).map(|(_, r)| Stream { at, codec: r.split([' ', ',', '(']).next().unwrap_or_default().to_owned(), detail: r.to_owned() });
        if let Some(s) = stream(": Video: ") {
            if l.contains("(attached pic)") { p.cover.get_or_insert(s); } else { p.video.get_or_insert(s); }
        } else if let Some(s) = stream(": Audio: ") { p.tracks.push(s.codec.clone()); p.audio.get_or_insert(s); }
        else if l.contains(": Subtitle: ") { p.subs = true; }
    }
    p
}
fn probe(t: &Tool, file: &Path, ctx: &Ctx) -> Res<Probe> {
    let raw = ask(command(&t.exe).args(["-hide_banner", "-nostdin"]).args(SAFE).arg("-i").arg(file), true, &|| ctx.check())?.1;
    Ok(parse_probe(&String::from_utf8_lossy(&raw)))
}

/// Argumentos de salida para cada formato. Copia las pistas compatibles en vez de recodificar: es casi instantáneo y sin pérdida.
fn plan(t: &Tool, p: &Probe, target: Target, h264: bool) -> Res<Vec<String>> {
    let mut a: Vec<String> = Vec::new();
    let mut add = |s: &str| a.extend(s.split_whitespace().map(str::to_owned));
    let codec = |s: &Option<Stream>| s.as_ref().map(|s| s.codec.clone()).unwrap_or_default();
    let (vc, ac) = (codec(&p.video), codec(&p.audio));
    let detail = p.video.as_ref().map(|v| v.detail.as_str()).unwrap_or_default();
    match target {
        Target::Mp4 | Target::Mov | Target::Mkv | Target::Webm => {
            let Some(v) = &p.video else { return Err("El archivo no tiene video.".into()) };
            // Por número: `0:v:0` puede ser la carátula.
            add(&format!("-map 0:{} -map 0:a? -dn -map_metadata 0", v.at));
            let web = target == Target::Webm;
            let copy = match target {
                Target::Mkv => vc != "gif" && vc != "rawvideo",
                Target::Webm => ["vp8", "vp9", "av1"].contains(&vc.as_str()),
                // Solo 4:2:0 de 8 bits: es lo que abre cualquier reproductor.
                _ => (vc == "hevc" && !h264) || (vc == "h264" && detail.contains("yuv420p") && !detail.contains("yuv420p10")),
            };
            if copy {
                add("-c:v copy");
                if vc == "hevc" && target != Target::Mkv { add("-tag:v hvc1"); }
            } else {
                add("-vf scale=trunc(iw/2)*2:trunc(ih/2)*2 -pix_fmt yuv420p");
                if web { add(&format!("-c:v {} -deadline good -cpu-used 5 -row-mt 1 -b:v 0 -crf 32", t.first(&["libvpx-vp9"])?)); }
                else {
                    match t.first(&["libx264", "h264_mf", "libopenh264"])? {
                        "libx264" => add("-c:v libx264 -preset veryfast -crf 20"),
                        other => add(&format!("-c:v {other} -b:v 8M")),
                    }
                }
            }
            // Se copian solo si todas las pistas caben tal cual en el formato.
            let all = |list: &[&str]| p.tracks.iter().all(|t| list.contains(&t.as_str()));
            let keep = match target { Target::Mkv => true, Target::Webm => all(&["opus", "vorbis"]), _ => all(&["aac", "mp3"]) };
            if !ac.is_empty() {
                if keep { add("-c:a copy"); }
                else if web { add(&format!("-c:a {} -b:a 128k", t.first(&["libopus", "libvorbis"])?)); if detail_channels(p) > 2 { add("-ac 2"); } }
                else { add("-c:a aac -b:a 192k"); }
            }
            if matches!(target, Target::Mp4 | Target::Mov) { add("-movflags +faststart"); }
        }
        Target::Mp3 | Target::Wav | Target::M4a | Target::Flac => {
            if ac.is_empty() { return Err("El archivo no tiene sonido.".into()); }
            add("-map 0:a:0 -map_metadata 0");
            match &p.cover {
                Some(c) if target != Target::Wav && ["mjpeg", "png"].contains(&c.codec.as_str()) => add(&format!("-map 0:{} -c:v copy -disposition:v attached_pic", c.at)),
                _ => add("-vn"),
            }
            match target {
                Target::Mp3 if ac == "mp3" => add("-c:a copy -id3v2_version 3"),
                Target::Mp3 => add(&format!("-c:a {} -q:a 2 -id3v2_version 3", t.first(&["libmp3lame"])?)),
                Target::M4a if ["aac", "alac"].contains(&ac.as_str()) => add("-c:a copy -movflags +faststart"),
                Target::M4a => add("-c:a aac -b:a 192k -movflags +faststart"),
                Target::Flac => add("-c:a flac"),
                _ => add("-c:a pcm_s16le"),
            }
        }
        _ => return Err("Ese formato no es de audio ni video.".into()),
    }
    Ok(a)
}
fn detail_channels(p: &Probe) -> u32 {
    let d = p.audio.as_ref().map(|a| a.detail.as_str()).unwrap_or_default();
    if d.contains("5.1") { 6 } else if d.contains("7.1") { 8 } else { 2 }
}

pub(crate) fn convert(src: &Path, to: &Path, target: Target, ctx: &Ctx) -> Res<()> {
    let t = tool().ok_or("Para audio y video hace falta ffmpeg. Elige su ubicación en Ajustes.")?;
    let p = probe(&t, src, ctx)?;
    if p.video.is_none() && p.audio.is_none() { return Err(explain(&p.raw)); }
    if target == Target::Gif {
        let Some(v) = &p.video else { return Err("El archivo no tiene video.".into()) };
        let max = ctx.opts.gif_seconds.max(1) as f64;
        if p.secs.is_some_and(|s| s > max + 0.5) { (ctx.note)(format!("El GIF incluye solo los primeros {} segundos.", ctx.opts.gif_seconds.max(1))); }
        let secs = Some(p.secs.unwrap_or(max).min(max));
        let base = format!("fps={},scale='min({},iw)':-2:flags=lanczos", ctx.opts.gif_fps.clamp(1, 50), ctx.opts.gif_width.clamp(16, 4096));
        let pal = to.with_extension("paleta.png");
        let limit = max.to_string();
        // Dos pasadas: en una sola, ffmpeg guardaría todos los cuadros en memoria.
        ctx.part(0.0, 0.45, |c| run(&t, src, &args(&["-t", &limit, "-map", &format!("0:{}", v.at), "-vf", &format!("{base},palettegen=stats_mode=diff"), "-update", "1"]), &pal, secs, c))?;
        let mut second = vec!["-i".into(), pal.clone().into_os_string()];
        second.extend(args(&["-t", &limit, "-filter_complex", &format!("[0:{}]{base}[x];[x][1:v]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle", v.at), "-loop", "0"]));
        return ctx.part(0.45, 1.0, |c| run(&t, src, &second, to, secs, c));
    }
    if p.subs && matches!(target, Target::Mp4 | Target::Mov | Target::Mkv | Target::Webm) { (ctx.note)("Los subtítulos incrustados no se copiaron.".into()); }
    let list = plan(&t, &p, target, ctx.opts.force_h264)?;
    if matches!(target, Target::Mp4 | Target::Mov) && list.iter().any(|a| a == "hvc1") { (ctx.note)("El video conserva su códec HEVC: algunos reproductores y Windows sin su extensión no lo abren.".into()); }
    run(&t, src, &args(&list), to, p.secs, ctx)
}
fn args<S: AsRef<str>>(a: &[S]) -> Vec<OsString> { a.iter().map(|s| s.as_ref().into()).collect() }

fn run(t: &Tool, src: &Path, out: &[OsString], to: &Path, secs: Option<f64>, ctx: &Ctx) -> Res<()> {
    let mut c = command(&t.exe);
    c.args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-nostats", "-progress", "pipe:1"]).args(SAFE).arg("-i").arg(src).args(out).arg(to);
    let mut child = Kill(c.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?);
    let errors = drain(child.0.stderr.take());
    let (tx, rx) = mpsc::channel();
    let stdout = child.0.stdout.take();
    // Termina solo cuando ffmpeg cierra su salida (al acabar o al matarlo).
    std::thread::Builder::new().spawn(move || {
        for l in stdout.into_iter().flat_map(|s| BufReader::new(s).lines()).map_while(Result::ok) { if tx.send(l).is_err() { break; } }
    })?;
    let mut watch = Watch::new();
    loop {
        ctx.check()?;
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(l) => {
                if let Some(us) = l.strip_prefix("out_time_us=").and_then(|v| v.parse::<f64>().ok()) {
                    if let Some(s) = secs { ctx.progress((us / 1e6 / s) as f32 * 0.99)?; }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        watch.check(&child)?;
    }
    finish(&mut child, errors, to)?;
    ctx.progress(1.0)
}
/// Lee los errores en otro hilo para que ffmpeg nunca se bloquee; conserva solo el final.
fn drain(s: Option<std::process::ChildStderr>) -> Option<std::thread::JoinHandle<String>> {
    std::thread::Builder::new().spawn(move || {
        let mut keep = std::collections::VecDeque::new();
        for l in s.into_iter().flat_map(|s| BufReader::new(s).split(b'\n')).map_while(Result::ok) {
            if keep.len() == 40 { keep.pop_front(); }
            keep.push_back(String::from_utf8_lossy(&l).into_owned());
        }
        keep.into_iter().collect::<Vec<_>>().join("\n")
    }).ok()
}
fn finish(child: &mut Kill, errors: Option<std::thread::JoinHandle<String>>, to: &Path) -> Res<()> {
    let ok = child.0.wait()?.success();
    let text = errors.and_then(|h| h.join().ok()).unwrap_or_default();
    if ok && to.metadata().is_ok_and(|m| m.len() > 0) { Ok(()) } else { Err(explain(&text)) }
}
fn explain(text: &str) -> Fail {
    let t = text.to_lowercase();
    let has = |list: &[&str]| list.iter().any(|w| t.contains(w));
    if has(&["no space left"]) { "No hay espacio suficiente en el disco." }
    else if has(&["permission denied"]) { "Windows no dio permiso para leer el archivo o escribir en su carpeta." }
    else if has(&["no such file"]) { "El archivo ya no está en su lugar." }
    else if has(&["invalid data", "moov atom not found", "could not find codec parameters", "error opening input", "end of file"]) { "El archivo está dañado o no es audio ni video." }
    else if has(&["not currently supported in container", "could not write header", "codec not supported"]) { "Ese formato no admite el contenido de este archivo." }
    else if has(&["decoder", "unknown codec"]) { "Este ffmpeg no puede leer el códec del archivo." }
    else { "ffmpeg no pudo convertir el archivo." }.into()
}

/// Decodifica una imagen fija que WIC no pudo abrir.
pub(crate) fn still(src: &Path, to: &Path, ctx: &Ctx) -> Res<()> {
    let t = tool().ok_or("Falta ffmpeg.")?;
    // Sin -map: las fotos de iPhone son una cuadrícula de mosaicos y `0:v:0` daría solo el primero.
    run(&t, src, &args(&["-an", "-sn", "-dn", "-frames:v", "1", "-update", "1"]), to, None, &Ctx { report: &|_| (), ..*ctx })
}
/// Codifica WebP recibiendo los píxeles por la entrada estándar: sin archivo intermedio.
pub(crate) fn webp(w: u32, h: u32, fmt: Fmt, to: &Path, ctx: &Ctx, feed: impl FnOnce(&mut dyn FnMut(&[u8]) -> Res<()>) -> Res<()>) -> Res<()> {
    let t = tool().ok_or("Para crear WebP hace falta ffmpeg. Elige su ubicación en Ajustes.")?;
    let pix = match fmt { Fmt::Bgra => "bgra", Fmt::Bgr => "bgr24", Fmt::Gray => "gray" };
    let mut c = command(&t.exe);
    c.args(["-hide_banner", "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", pix, "-s", &format!("{w}x{h}"), "-i", "pipe:0"])
        .args(["-frames:v", "1", "-c:v", "libwebp", "-quality", &ctx.opts.quality.clamp(1, 100).to_string(), "-pix_fmt", if fmt == Fmt::Bgra { "yuva420p" } else { "yuv420p" }, "-update", "1"])
        .arg(to).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
    let mut child = Kill(c.spawn()?);
    let errors = drain(child.0.stderr.take());
    let mut pipe = child.0.stdin.take().ok_or("ffmpeg no aceptó la imagen.")?;
    let mut broken = false;
    let fed = feed(&mut |rows| pipe.write_all(rows).map_err(|e| { broken = true; e.into() }));
    drop(pipe);
    // Cancelado o imagen ilegible: ese es el motivo, no lo que diga ffmpeg con datos a medias.
    if fed.is_err() && !broken { return fed; }
    let mut watch = Watch::new();
    while child.0.try_wait()?.is_none() {
        ctx.check()?;
        watch.check(&child)?;
        std::thread::sleep(Duration::from_millis(10));
    }
    // Si la tubería se rompió, el motivo real está en los errores de ffmpeg.
    finish(&mut child, errors, to)?;
    fed?;
    ctx.progress(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    const MKV: &str = "Input #0, matroska,webm, from 'x':\n  Duration: 00:01:02.50, start: 0.000000, bitrate: 1 kb/s\n  Stream #0:0(und): Video: h264 (High), yuv420p(tv, bt709), 1920x1080, 30 fps\n  Stream #0:1(spa): Audio: ac3, 48000 Hz, 5.1(side), fltp\n  Stream #0:2: Subtitle: subrip\n";
    fn tool() -> Tool { Tool { exe: PathBuf::new(), encoders: ["libx264", "libvpx-vp9", "libopus", "libmp3lame"].map(String::from).into() } }
    #[test]
    fn lee_la_ficha() {
        let p = parse_probe(MKV);
        assert_eq!(p.secs, Some(62.5));
        assert_eq!(p.video.as_ref().unwrap().codec, "h264");
        assert_eq!(p.audio.as_ref().unwrap().codec, "ac3");
        assert!(p.subs && p.cover.is_none());
        let song = parse_probe("  Duration: N/A\n  Stream #0:0: Audio: mp3 (mp3float), 44100 Hz\n  Stream #0:1: Video: mjpeg (Baseline), yuvj420p, 500x500 (attached pic)");
        assert!(song.cover.is_some() && song.video.is_none() && song.secs.is_none());
    }
    #[test]
    fn copia_lo_compatible() {
        let p = parse_probe(MKV);
        let mp4 = plan(&tool(), &p, Target::Mp4, false).unwrap().join(" ");
        assert!(mp4.contains("-c:v copy") && mp4.contains("-c:a aac"), "{mp4}");
        let webm = plan(&tool(), &p, Target::Webm, false).unwrap().join(" ");
        assert!(webm.contains("libvpx-vp9") && webm.contains("libopus") && webm.contains("-ac 2"), "{webm}");
        let ten = parse_probe(&MKV.replace("yuv420p(", "yuv420p10le("));
        assert!(plan(&tool(), &ten, Target::Mp4, false).unwrap().join(" ").contains("libx264"));
    }
    #[test]
    fn hevc_se_copia_salvo_que_se_pida() {
        let p = parse_probe(&MKV.replace("h264 (High)", "hevc (Main)"));
        assert!(plan(&tool(), &p, Target::Mp4, false).unwrap().join(" ").contains("-c:v copy -tag:v hvc1"));
        assert!(plan(&tool(), &p, Target::Mp4, true).unwrap().join(" ").contains("libx264"));
    }
    /// Un programa que no termina (aquí `ping`) no bloquea la consulta ni sobrevive a ella.
    #[test]
    fn consulta_colgada_se_cancela() {
        let start = Instant::now();
        let check = || if start.elapsed() > Duration::from_millis(300) { Err(Fail::Cancelled) } else { Ok(()) };
        assert_eq!(ask(command(Path::new("ping.exe")).args(["-n", "60", "127.0.0.1"]), false, &check), Err(Fail::Cancelled));
        assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
        let (ok, text) = ask(command(Path::new("ping.exe")).args(["-n", "1", "127.0.0.1"]), false, &|| Ok(())).unwrap();
        assert!(ok && text.len() > 20);
    }
    #[test]
    fn sin_sonido() {
        let p = parse_probe("  Stream #0:0: Video: h264, yuv420p, 10x10");
        assert_eq!(plan(&tool(), &p, Target::Mp3, false), Err("El archivo no tiene sonido.".into()));
    }
}
