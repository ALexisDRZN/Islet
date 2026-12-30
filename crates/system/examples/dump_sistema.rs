//! Muestra estadísticas, batería y solo CANTIDADES del resto durante 5 segundos. No imprime contenido del usuario.
//! `dump 60 lento` dura 60 s con el muestreo de fondo, para medir el consumo propio.
use islet_core::{Config, Event};
use std::{sync::Arc, time::Duration};
use windows::Win32::{
    Foundation::FILETIME,
    System::Threading::{GetCurrentProcess, GetProcessTimes},
};

fn cpu_ms() -> f64 {
    let mut t = [FILETIME::default(); 4];
    let [a, b, k, u] = &mut t;
    let _ = unsafe { GetProcessTimes(GetCurrentProcess(), a, b, k, u) };
    let n = |t: FILETIME| ((t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64) as f64 / 10_000.0;
    n(t[2]) + n(t[3])
}

fn main() {
    let mut args = std::env::args().skip(1);
    let secs = args.next().and_then(|s| s.parse().ok()).unwrap_or(5);
    islet_system::set_stats_active(args.next().is_none());
    let sink = Arc::new(|e: Event| match e {
        Event::Stats(s) => println!("{s:?}"),
        Event::Battery(b) => println!("{b:?}"),
        Event::Clipboard(v) => println!("portapapeles: {} elementos", v.len()),
        Event::Shelf(v) => println!("estante: {} archivos, {} con icono", v.len(), v.iter().filter(|i| i.icon.is_some()).count()),
        Event::Reminders(v) => println!("recordatorios: {}", v.len()),
        Event::ReminderFired(_) => println!("venció un recordatorio"),
        Event::Agents(v) => println!("agentes: {}", v.len()),
        _ => {}
    });
    let system = islet_system::System::start(sink, &Config::load());
    std::thread::sleep(Duration::from_secs(1));
    let before = cpu_ms();
    std::thread::sleep(Duration::from_secs(secs));
    println!("CPU propia: {:.1} ms en {secs} s", cpu_ms() - before);
    let at = std::time::Instant::now();
    drop(system);
    println!("cierre: {:?}", at.elapsed());
}
