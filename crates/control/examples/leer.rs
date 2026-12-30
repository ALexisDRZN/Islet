//! SOLO LECTURA: enciende cada servicio, imprime cuentas y estados (sin nombres de programas, redes ni dispositivos) y lo
//! apaga. No manda ninguna orden. Con `--ddc` pregunta además su brillo a los monitores externos; con `--segundos N` se
//! queda escuchando N segundos (6 por defecto).
use islet_control::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn main() {
    // Con una carpeta vacía no hay nada pendiente que restaurar: así, ni al arrancar se escribe en Windows.
    let dir = std::env::temp_dir().join(format!("islet-leer-{}", std::process::id()));
    std::env::set_var("ISLET_DATA", &dir);
    let args: Vec<String> = std::env::args().collect();
    let seconds = args.iter().position(|a| a == "--segundos").and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(6);
    let start = Instant::now();
    let t = move || format!("[{:>5} ms]", start.elapsed().as_millis());

    let mixer = Mixer::start(Arc::new(move |e| match e {
        MixerEvent::Programs(list) => {
            println!("{} mezclador: {} programas", t(), list.len());
            for p in list {
                println!("              volumen {:>3.0} % / silencio {} / suena {} / sistema {} / nombre de {} letras / icono {:?}",
                    p.volume * 100.0, p.muted, p.active, p.system, p.name.chars().count(), p.icon);
            }
        }
        MixerEvent::Peaks(list) => println!("{} niveles: {:?}", t(), list.iter().map(|(_, p)| (p * 100.0).round() / 100.0).collect::<Vec<_>>()),
    }));
    let brightness = Brightness::start(Arc::new(move |e| match e {
        BrightnessEvent::Screens(list) => println!("{} brillo: {:?}", t(), list.iter().map(|s| (s.built_in, s.level)).collect::<Vec<_>>()),
        BrightnessEvent::Changed(s) => println!("{} brillo cambiado desde fuera: {} %", t(), s.level),
        BrightnessEvent::Failed(e) => println!("{} brillo: {e}", t()),
    }));
    let radios = Radios::start(Arc::new(move |e| match e {
        RadiosEvent::State(s) => println!("{} radios: Wi-Fi {:?} / Bluetooth {:?} / móvil {:?} / avión {} / nombre de red de {:?} letras",
            t(), s.wifi, s.bluetooth, s.mobile, s.airplane, s.network.map(|n| n.chars().count())),
        RadiosEvent::Failed(e) => println!("{} radios: {e}", t()),
    }));
    let vpns = Vpns::start(Arc::new(move |e| match e {
        VpnEvent::List(list) => println!("{} VPN: {} configuradas {list:?}", t(), list.len()),
        VpnEvent::Failed { message, .. } => println!("{} VPN: {message}", t()),
    }));
    let quiet = Quiet::start(Arc::new(move |e| println!("{} no molestar: {e:?}", t())));
    let batteries = Batteries::start(Arc::new(move |e| println!("{} batería Bluetooth: {e:?}", t())));
    let desktop = Desktop::start(Arc::new(move |e| println!("{} escritorio limpio: {e:?}", t())));

    std::thread::sleep(Duration::from_secs(1));
    for _ in 0..3 {
        mixer.request_peaks();
        std::thread::sleep(Duration::from_millis(100));
    }
    if args.iter().any(|a| a == "--ddc") { brightness.scan_external(); }
    std::thread::sleep(Duration::from_secs(seconds));

    let closing = Instant::now();
    drop((mixer, brightness, radios, vpns, quiet, batteries, desktop));
    println!("{} cerrado en {} ms", t(), closing.elapsed().as_millis());
    let left = std::fs::read_dir(&dir).map_or(0, |d| d.count());
    println!("archivos de estado que dejó: {left}");
    let _ = std::fs::remove_dir_all(&dir);
}
