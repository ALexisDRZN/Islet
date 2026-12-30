use super::*;
use std::sync::mpsc::{channel, Receiver};
const LONG: Duration = Duration::from_secs(5);

fn track(title: &str, artist: &str, app: &str) -> Track {
    Track { title: title.into(), artist: artist.into(), duration: Duration::from_secs(200), app: app.into(), kind: MediaKind::Unknown }
}
fn record(artist: &str, secs: f64, synced: &str, plain: &str, instrumental: bool) -> String {
    serde_json::json!({ "id": 1, "artistName": artist, "duration": secs, "instrumental": instrumental, "syncedLyrics": synced, "plainLyrics": plain }).to_string()
}
fn run(name: &str, reply: impl Fn(&str) -> Result<String, NetError> + Send + Sync + 'static) -> (Finder, Receiver<Found>, Receiver<String>, PathBuf) {
    let dir = std::env::temp_dir().join(format!("islet-finder-{name}-{}", std::process::id()));
    let ((tx, rx), (ptx, prx)) = (channel(), channel());
    let net: Transport = Arc::new(move |host, path, _| {
        assert_eq!(host, HOST);
        let _ = ptx.send(path.to_owned());
        reply(path).map(String::into_bytes).map_err(Fail::Error)
    });
    let f = Finder::start_with(Arc::new(move |x| drop(tx.send(x))), net, dir.clone(), Duration::from_millis(30)).unwrap();
    (f, rx, prx, dir)
}

#[test]
fn renglon_segun_la_posicion() {
    let l = Lyrics { lines: lrc::parse("[00:10.0]a\n[00:20.5]b"), synced: true, instrumental: false };
    let s = Duration::from_secs_f64;
    assert_eq!([9.9, 10.0, 20.4, 20.5, 99.0].map(|t| l.line_at(s(t))), [None, Some(0), Some(0), Some(1), Some(1)]);
    assert_eq!([0.0, 10.0, 20.5].map(|t| l.next_change(s(t))), [Some(s(10.0)), Some(s(20.5)), None]);
    let plain = Lyrics { synced: false, ..l };
    assert_eq!((plain.line_at(s(15.0)), plain.next_change(s(0.0))), (None, None));
}
#[test]
fn elige_por_duracion_artista_y_tiempos() {
    let r = |a: &str, d: f64, s: &str, p: &str, i| serde_json::from_str::<Record>(&record(a, d, s, p, i)).unwrap();
    let all = [
        r("Otra Banda", 200.0, "[00:01.00]x", "", false),
        r("Los Inventados", 260.0, "[00:01.00]x", "", false),
        r("Los Inventados", 200.0, "", "x", false),
        r("Los Inventados", 202.0, "[00:01.00]x", "", false),
        r("Inventados", 199.5, "[00:01.00]x", "", false),
        r("Los Inventados", 200.0, "", "", true),
    ];
    let at = |v: &[Record], secs| pick(v, secs, "Los Inventados").map(|p| v.iter().position(|x| std::ptr::eq(x, p)).unwrap());
    assert_eq!(at(&all, 200.0), Some(4));
    assert_eq!(at(&all[..3], 200.0), Some(2));
    assert_eq!(at(&all[5..], 200.0), Some(0));
    assert_eq!(at(&all, 230.0), None);
}
#[test]
fn envia_solo_lo_dicho_y_recuerda() {
    let (f, rx, paths, dir) = run("exacta", |_| Ok(record("Los Inventados", 200.0, "[00:01.50]verso inventado", "", false)));
    let t = track("Luna de Papel (Official Video)", "Los Inventados", "Spotify");
    f.set_track(Some(t.clone()));
    let got = rx.recv_timeout(LONG).unwrap();
    assert_eq!(got.track, t);
    let Outcome::Found(l) = got.outcome else { panic!() };
    assert_eq!((l.lines[0].at, l.synced), (Duration::from_millis(1500), true));
    assert_eq!(paths.recv().unwrap(), "/api/get?track_name=Luna%20de%20Papel&artist_name=Los%20Inventados&duration=200");
    f.set_track(Some(t));
    assert!(matches!(rx.recv_timeout(LONG).unwrap().outcome, Outcome::Found(_)));
    assert!(paths.try_recv().is_err(), "la segunda vez sale del disco");
    drop(f);
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn busca_y_acepta_que_no_hay() {
    let (f, rx, paths, dir) = run("busca", |p| if p.starts_with("/api/get?") { Err(NetError::Server(404)) } else { Ok("[]".into()) });
    f.set_track(Some(track("Nada", "Uno & Dos", "Spotify")));
    assert_eq!(rx.recv_timeout(LONG).unwrap().outcome, Outcome::NotFound);
    assert_eq!(paths.try_iter().skip(1).collect::<Vec<_>>(), ["/api/search?track_name=Nada&artist_name=Uno", "/api/search?track_name=Nada"]);
    f.set_track(Some(track("Nada", "Uno & Dos", "Spotify")));
    assert_eq!(rx.recv_timeout(LONG).unwrap().outcome, Outcome::NotFound);
    assert!(paths.try_recv().is_err());
    drop(f);
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn no_pregunta_por_lo_que_no_es_musica() {
    let (f, rx, paths, _) = run("salta", |_| Err(NetError::Timeout));
    let podcast = Track { duration: Duration::from_secs(3600), ..track("Charla", "Alguien", "Spotify") };
    let kind = |kind, t: Track| Track { kind, ..t };
    for t in [
        track("Video privado", "Canal", "Google Chrome"), track("Sin artista", "", "Spotify"), podcast,
        // Un video en un reproductor cualquiera, lo diga o no, y lo que suena en el navegador de Islet o en sus chats.
        track("Cliente X - Oferta", "", "Vlc"), kind(MediaKind::Video, track("Cliente X - Oferta", "Yo", "Reproductor multimedia")), kind(MediaKind::Video, track("Clip", "Banda", "Spotify")),
        kind(MediaKind::Music, track("Video privado", "Canal", "Islet")), kind(MediaKind::Music, track("Video privado", "Canal", "msedgewebview2")),
        // Aunque digan que es música.
        kind(MediaKind::Music, track("Cliente X - Reunión.mp4", "", "Vlc")), kind(MediaKind::Music, track("Cliente X 2026-03-09", "Yo", "Spotify")),
    ] {
        f.set_track(Some(t));
        assert_eq!(rx.recv_timeout(LONG).unwrap().outcome, Outcome::Skipped);
    }
    assert!(paths.try_recv().is_err());
    // Un programa cualquiera que sí lo presenta como música, y el reproductor de Islet.
    for t in [kind(MediaKind::Music, track("Luna", "Banda", "Vlc")), track("Luna", "Banda", OWN_PLAYER)] {
        f.set_track(Some(t));
        assert_eq!(rx.recv_timeout(LONG).unwrap().outcome, Outcome::Failed(Problem::Timeout));
        assert_eq!(paths.recv().unwrap(), "/api/get?track_name=Luna&artist_name=Banda&duration=200");
        assert_eq!(rx.recv_timeout(Duration::from_millis(10)).ok(), None);
    }
    f.set_browsers(true);
    f.set_track(Some(track("Cliente X - Reunión.mp4", "Canal", "Google Chrome")));
    assert_eq!(rx.recv_timeout(LONG).unwrap().outcome, Outcome::Skipped, "ni con permiso");
    f.set_track(Some(track("Canal - Cosa", "Canal", "Microsoft Edge")));
    assert_eq!(rx.recv_timeout(LONG).unwrap().outcome, Outcome::Failed(Problem::Timeout));
    assert_eq!(paths.recv().unwrap(), "/api/get?track_name=Cosa&artist_name=Canal&duration=200");
    for (app, b) in [("Google Chrome", true), ("Mozilla Firefox", true), ("msedge", true), ("Reproductor", true), ("Spotify", false), ("Reproductor multimedia", false), ("Search", false), ("Islet", true), ("Msedgewebview2", true), (OWN_PLAYER, false)] {
        assert_eq!(is_browser(app), b, "{app}");
    }
}
#[test]
fn saltar_canciones_solo_pregunta_por_la_ultima() {
    let (f, rx, paths, dir) = run("salto", |_| Ok(record("B", 200.0, "", "", true)));
    for i in 0..5 {
        f.set_track(Some(track(&format!("Tema {i}"), "B", "Spotify")));
    }
    let got = rx.recv_timeout(LONG).unwrap();
    assert_eq!(got.track.title, "Tema 4");
    assert!(matches!(got.outcome, Outcome::Found(l) if l.instrumental && l.lines.is_empty()));
    assert_eq!(paths.try_iter().count(), 1);
    drop(f);
    std::fs::remove_dir_all(dir).unwrap();
}
/// Red real: solo comprueba que hay renglones con tiempo; no imprime la letra.
#[test]
#[ignore]
fn letra_real() {
    islet_net::set_offline(false);
    let dir = std::env::temp_dir().join(format!("islet-finder-real-{}", std::process::id()));
    let (tx, rx) = channel();
    let f = Finder::start_with(Arc::new(move |x| drop(tx.send(x))), https(3 << 20), dir.clone(), Duration::from_millis(700)).unwrap();
    for (title, artist, secs) in [("Bohemian Rhapsody - Remastered 2011", "Queen", 354), ("Zzqx Inexistente Wvut", "Nadie Qwzx", 200)] {
        f.set_track(Some(Track { title: title.into(), artist: artist.into(), duration: Duration::from_secs(secs), app: "Spotify".into(), kind: MediaKind::Music }));
        let got = rx.recv_timeout(Duration::from_secs(60)).unwrap();
        match got.outcome {
            Outcome::Found(l) => println!("{artist}: {} renglones, con tiempos: {}, ordenados: {}", l.lines.len(), l.synced, l.lines.windows(2).all(|w| w[0].at <= w[1].at)),
            o => println!("{artist}: {o:?}"),
        }
    }
    drop(f);
    let _ = std::fs::remove_dir_all(dir);
}
