//! Imprime lo que informa el crate durante 5 segundos. Solo lee: no manda ninguna acción.
use islet_core::Event;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn main() {
    let start = Instant::now();
    let media = islet_media::Media::start(Arc::new(move |event| {
        let t = start.elapsed().as_millis();
        match event {
            Event::Media(None) => println!("[{t:>5} ms] musica: nada"),
            Event::Media(Some(m)) => println!(
                "[{t:>5} ms] musica: {:?} / artista: {} letras / app {:?} / portada {:?} / acento {:?} / suena {} / {:.1} de {:.1} s, dato de hace {:.1} s / saltar {} sig {} ant {}",
                m.title, m.artist.chars().count(), m.app, m.art, m.accent, m.playing, m.position.as_secs_f32(), m.duration.as_secs_f32(),
                m.sampled_at.map_or(0.0, |s| s.elapsed().as_secs_f32()), m.can_seek, m.can_next, m.can_previous),
            Event::Audio(a) => println!(
                "[{t:>5} ms] audio: volumen {:.2} silencio {} / microfono {} silencio {} volumen {:.2} en uso {} / {} salidas, predeterminadas {}, nombres de {:?} letras",
                a.volume, a.muted, a.mic_present, a.mic_muted, a.mic_volume, a.mic_in_use, a.outputs.len(),
                a.outputs.iter().filter(|o| o.is_default).count(), a.outputs.iter().map(|o| o.name.chars().count()).collect::<Vec<_>>()),
            _ => {}
        }
    }));
    std::thread::sleep(Duration::from_secs(5));
    let closing = Instant::now();
    drop(media);
    println!("cerrado en {} ms", closing.elapsed().as_millis());
}
