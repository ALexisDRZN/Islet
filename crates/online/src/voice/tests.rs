use super::{engine::tests::say, *};
use std::{sync::mpsc::{channel, Receiver}, time::Instant};

/// Nunca el micrófono: el audio lo pone la voz de Windows, sin sonar.
fn voice(commands: Vec<Command>, ears: impl Fn() -> Result<Vec<i16>, VoiceError> + Send + Sync + 'static) -> (Voice, Receiver<VoiceEvent>) {
    let (tx, rx) = channel();
    let ears: Ears = Arc::new(move |on, ready| {
        ready();
        while on() {
            std::thread::sleep(Duration::from_millis(5));
        }
        ears()
    });
    (Voice::start_with(commands, Arc::new(move |e| drop(tx.send(e))), ears).unwrap(), rx)
}
fn answer(v: &Voice, rx: &Receiver<VoiceEvent>) -> VoiceEvent {
    v.press();
    assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), VoiceEvent::Listening);
    v.release();
    loop {
        match rx.recv_timeout(Duration::from_secs(20)).unwrap() {
            VoiceEvent::Thinking => {}
            e => return e,
        }
    }
}
fn has_spanish() -> bool {
    let ok = installed().iter().any(|r| r.language == "es") && say("hola", "es").is_some();
    if !ok {
        println!("sin voz o reconocedor en español: prueba omitida");
    }
    ok
}

#[test]
fn reconoce_ordenes_y_rechaza_lo_demas() {
    if !has_spanish() {
        return;
    }
    let mut commands = suggestions();
    for name in ["Calculadora", "Spotify", "Bloc de notas", "Visual Studio Code", "Paint"] {
        commands.push(open_program(&format!("abrir:{name}"), name));
    }
    let said = Arc::new(Mutex::new(Vec::new()));
    let s = said.clone();
    let (v, rx) = voice(commands.clone(), move || Ok(s.lock().unwrap().clone()));
    let mut bad = Vec::new();
    let mut check = |text: &str, want: Option<(&str, Option<u32>)>| {
        *said.lock().unwrap() = say(text, "es").unwrap();
        let t = Instant::now();
        let got = answer(&v, &rx);
        println!("{text:40} {got:?} {:?}", t.elapsed());
        let ok = match (&got, want) {
            (VoiceEvent::Heard { id, number, .. }, Some((i, n))) => id == i && *number == n,
            (VoiceEvent::NotUnderstood, None) => true,
            _ => false,
        };
        if !ok {
            bad.push(text.to_owned());
        }
    };
    for c in &commands {
        for p in c.phrases.iter().filter(|p| !p.contains("{n}")) {
            check(p, Some((&c.id, None)));
        }
    }
    for (n, text) in [(1, "temporizador de un minuto"), (5, "temporizador de cinco minutos"), (15, "avísame en quince minutos"), (25, "pon veinticinco minutos"), (40, "temporizador de cuarenta minutos"), (60, "temporizador de sesenta minutos"), (70, "temporizador de setenta minutos"), (90, "temporizador de noventa minutos")] {
        check(text, Some(("temporizador", Some(n))));
    }
    for text in ["el perro duerme en la cocina", "mañana tengo que comprar leche y pan", "no sé qué hora es", "me gusta caminar por la playa", "ayer vimos una película muy larga", "abre la puerta", "pon la mesa", "temporada de lluvias", "sube la escalera"] {
        check(text, None);
    }
    assert!(bad.is_empty(), "{bad:?}");
}
#[test]
fn silencio_toques_y_errores() {
    if installed().iter().all(|r| r.language != "es") {
        return;
    }
    let next = Arc::new(Mutex::new(Ok(vec![0i16; 100])));
    let n = next.clone();
    let (v, rx) = voice(suggestions(), move || n.lock().unwrap().clone());
    assert_eq!(answer(&v, &rx), VoiceEvent::NotUnderstood, "un toque");
    *next.lock().unwrap() = Ok(vec![0; 32_000]);
    assert_eq!(answer(&v, &rx), VoiceEvent::Failed(VoiceError::Muted));
    // Ruido suave, sin voz.
    *next.lock().unwrap() = Ok((0..32_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 26) as i16 - 32).collect());
    assert_eq!(answer(&v, &rx), VoiceEvent::NotUnderstood);
    *next.lock().unwrap() = Err(VoiceError::Denied);
    assert_eq!(answer(&v, &rx), VoiceEvent::Failed(VoiceError::Denied));
    v.press();
    let t = Instant::now();
    drop(v);
    assert!(t.elapsed() < Duration::from_secs(5), "soltarlo a media pulsación no se cuelga");
}
