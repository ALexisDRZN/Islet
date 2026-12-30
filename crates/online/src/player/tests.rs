use super::*;
use std::path::PathBuf;
use windows::Media::Control::{GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager};

/// "Sin internet" es de todo el proceso: las pruebas que lo tocan no pueden ir a la vez.
static NET: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn wav(path: &Path, secs: u32) {
    let n = 8000 * secs;
    let mut b = Vec::new();
    b.extend(b"RIFF");
    b.extend((36 + n * 2).to_le_bytes());
    b.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    b.extend(8000u32.to_le_bytes());
    b.extend(16000u32.to_le_bytes());
    b.extend(b"\x02\0\x10\0data");
    b.extend((n * 2).to_le_bytes());
    b.extend((0..n).flat_map(|i| (((i as f32 * 0.35).sin() * 300.0) as i16).to_le_bytes()));
    std::fs::write(path, b).unwrap();
}
fn folder(name: &str) -> (PathBuf, Vec<Song>) {
    let dir = std::env::temp_dir().join(format!("islet-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let songs = ["uno #1 100%", "dos ñandú", "tres"].map(|n| {
        let path = dir.join(format!("{n}.wav"));
        wav(&path, 20);
        Song { path, name: n.into() }
    });
    (dir, songs.into())
}
/// Volumen 0 siempre: la PC está en uso.
fn player() -> (Player, Receiver<PlayerState>) {
    let (tx, rx) = channel();
    (Player::start(0.0, Arc::new(move |s| drop(tx.send(s)))).unwrap(), rx)
}
fn until(rx: &Receiver<PlayerState>, what: &str, f: impl Fn(&PlayerState) -> bool) -> PlayerState {
    let end = Instant::now() + Duration::from_secs(15);
    let mut last = None;
    while let Ok(s) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
        if f(&s) {
            return s;
        }
        last = Some(s);
    }
    panic!("{what}: {last:?}")
}
/// La sesión multimedia de esta prueba; las del usuario no se miran.
fn own_session() -> Option<Session> {
    let exe = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().to_lowercase();
    let all = Manager::RequestAsync().ok()?.join().ok()?.GetSessions().ok()?;
    all.into_iter().find(|s| s.SourceAppUserModelId().is_ok_and(|id| id.to_string_lossy().to_lowercase().contains(&exe)))
}
fn wait_for<T>(what: &str, f: impl Fn() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(8);
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn rutas() {
    for (p, u) in [(r"C:\Música\a#b 1%.mp3", Some("file:///C:/Música/a%23b 1%25.mp3")), (r"\\nas\mi música\x.mp3", Some("file://nas/mi música/x.mp3")), (r"\\?\D:\x.mp3", Some("file:///D:/x.mp3")), (r"x.mp3", None), (r"\\.\COM1", None)] {
        assert_eq!(file_uri(Path::new(p)).as_deref(), u, "{p}");
    }
}
#[test]
fn sin_internet_no_hay_radio() {
    let _g = NET.lock().unwrap_or_else(|e| e.into_inner());
    islet_net::set_offline(true);
    let (p, rx) = player();
    let station = |url: &str| Station { name: "Inventada".into(), url: url.into(), country: String::new(), codec: String::new(), kbps: 0 };
    p.play_radio(station("https://radio.example.com/a"));
    assert_eq!(until(&rx, "sin internet", |s| s.error.is_some()), PlayerState { error: Some(PlayError::Offline), ..Default::default() });
    p.stop();
    until(&rx, "para", |s| s.error.is_none());
    islet_net::set_offline(false);
    p.play_radio(station("https://192.168.0.1/a"));
    let s = until(&rx, "red de casa", |s| s.error.is_some());
    assert_eq!((s.error, s.source), (Some(PlayError::Station), None));
    islet_net::set_offline(true);
}
/// Suena de verdad, pero con volumen 0: crea una sesión multimedia unos segundos.
#[test]
fn toca_archivos_y_windows_los_ve() {
    let (dir, songs) = folder("reproductor");
    let (p, rx) = player();
    p.play_files(songs.clone(), 1);
    let s = until(&rx, "suena", |s| s.status == Status::Playing);
    assert_eq!((s.source, s.index, s.total), (Some(Source::File(songs[1].clone())), 1, 3));
    let session = wait_for("sesión", own_session);
    let title = || session.TryGetMediaPropertiesAsync().ok()?.join().ok()?.Title().ok().map(|t| t.to_string_lossy());
    wait_for("título", || title().filter(|t| t == "dos ñandú"));
    assert_eq!(s.title, "dos ñandú", "el mismo que ve Windows");
    let controls = session.GetPlaybackInfo().unwrap().Controls().unwrap();
    assert!(controls.IsNextEnabled().unwrap() && controls.IsPreviousEnabled().unwrap());

    // Los botones de Windows (los que usa la isla) mandan en la lista sin código propio.
    session.TrySkipNextAsync().unwrap().join().unwrap();
    until(&rx, "siguiente", |s| s.index == 2);
    p.next();
    let s = until(&rx, "vuelve al principio", |s| s.index == 0 && s.status == Status::Playing);
    assert_eq!(s.source, Some(Source::File(songs[0].clone())));
    wait_for("título con signos", || title().filter(|t| t == "uno #1 100%"));
    p.seek(Duration::from_secs(10));
    wait_for("salto", || session.GetTimelineProperties().ok()?.Position().ok().filter(|t| t.duration >= 100_000_000));
    p.toggle();
    until(&rx, "pausa", |s| s.status == Status::Paused);
    p.toggle();
    until(&rx, "sigue", |s| s.status == Status::Playing);
    p.previous();
    std::thread::sleep(Duration::from_millis(300));
    p.previous();
    until(&rx, "anterior", |s| s.index == 2);
    p.set_shuffle(true);
    until(&rx, "aleatorio", |s| s.shuffle);
    p.stop();
    let s = until(&rx, "para", |s| s.source.is_none());
    assert_eq!((s.status, s.shuffle, s.error), (Status::Stopped, true, None));
    drop(p);
    wait_for("sin sesión", || own_session().is_none().then_some(()));
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn archivos_rotos_y_listas_largas() {
    let (dir, songs) = folder("rotos");
    let bad: Vec<Song> = (0..2).map(|i| { let path = dir.join(format!("roto{i}.mp3")); std::fs::write(&path, b"no es audio").unwrap(); Song { path, name: "roto".into() } }).collect();
    let (p, rx) = player();
    p.play_files(bad.clone(), 0);
    assert_eq!(until(&rx, "todos rotos", |s| s.error.is_some()).error, Some(PlayError::File));
    p.play_files(vec![], 0);
    p.play_files(vec![bad[0].clone(), songs[0].clone()], 0);
    until(&rx, "salta el roto", |s| s.index == 1 && s.status == Status::Playing);
    let many: Vec<Song> = (0..3000).map(|i| Song { path: dir.join(format!("{i}.mp3")), name: i.to_string() }).chain([songs[2].clone()]).collect();
    let t = Instant::now();
    p.play_files(many, 3000);
    let s = until(&rx, "lista larga", |s| s.status == Status::Playing && s.total == MAX_LIST);
    assert_eq!(s.source, Some(Source::File(songs[2].clone())));
    println!("lista de {MAX_LIST}: {:?}", t.elapsed());
    drop(p);
    std::fs::remove_dir_all(dir).unwrap();
}
/// Red real, volumen 0: busca una emisora, la toca unos segundos y comprueba que "Sin internet" la corta.
#[test]
#[ignore]
fn radio_real() {
    let _g = NET.lock().unwrap_or_else(|e| e.into_inner());
    islet_net::set_offline(false);
    let (tx, found) = channel();
    let d = crate::radio::Directory::start(Arc::new(move |s| drop(tx.send(s)))).unwrap();
    d.search("jazz");
    let list = found.recv_timeout(Duration::from_secs(60)).unwrap().result.unwrap();
    println!("{} emisoras", list.len());
    let (p, rx) = player();
    let mut played = false;
    for s in list.into_iter().take(5) {
        let detail = s.detail();
        p.play_radio(s);
        let s = until(&rx, "emisora", |s| s.status == Status::Playing || s.error.is_some());
        println!("{detail}: {:?} {:?}", s.status, s.error);
        if s.status == Status::Playing {
            played = true;
            break;
        }
    }
    assert!(played);
    std::thread::sleep(Duration::from_secs(2));
    let t = Instant::now();
    islet_net::set_offline(true);
    let s = until(&rx, "corte", |s| s.error.is_some());
    assert_eq!((s.error, s.source), (Some(PlayError::Offline), None));
    assert!(t.elapsed() < Duration::from_secs(3));
    println!("cortada en {:?}", t.elapsed());
}
