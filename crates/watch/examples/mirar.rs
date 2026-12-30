//! Enciende todos los observadores y el lanzador durante 20 s. Imprime programas y cuentas, nunca títulos ni nombres
//! de archivo. `mirar <segundos> [quieto [Jobs Front…]]`: con `quieto` no pide nada bajo demanda, para medir el reposo;
//! los nombres limitan qué observadores se encienden.
use islet_watch::{front, programs, Launcher, LauncherEvent, Observer, Watch, WatchEvent};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::System::WindowsProgramming::QueryProcessCycleTime;

/// Ciclos gastados. `GetProcessTimes` cuenta de 15 en 15 ms, demasiado grueso para lo que se mide aquí.
fn cycles() -> u64 {
    let mut n = 0;
    unsafe { QueryProcessCycleTime(GetCurrentProcess(), &mut n) }.expect("ciclos del proceso");
    n
}
/// Ciclos por segundo del reloj del procesador, medidos durante 100 ms.
fn rate() -> f64 {
    let read = || unsafe { std::arch::x86_64::_rdtsc() };
    let (from, t) = (read(), Instant::now());
    std::thread::sleep(Duration::from_millis(100));
    (read() - from) as f64 / t.elapsed().as_secs_f64()
}

fn main() {
    let secs = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(20);
    let quiet = std::env::args().nth(2).is_some();
    let only: Vec<String> = std::env::args().skip(3).collect();
    let (events, start) = (Arc::new(AtomicU32::new(0)), Instant::now());
    let seen = events.clone();
    let watch = Watch::start(Arc::new(move |event| {
        seen.fetch_add(1, Relaxed);
        let at = start.elapsed().as_secs_f32();
        match event {
            WatchEvent::Front(f) => println!("{at:5.1} s  al frente: {}", f.map_or("escritorio".into(), |f| format!("{} ({}), monitor de {}x{}", f.program.name, f.program.exe, f.monitor.w, f.monitor.h))),
            WatchEvent::InUse(u) => {
                let names = |l: &[islet_watch::AppUse]| l.iter().map(|u| u.program.name.clone()).collect::<Vec<_>>();
                println!("{at:5.1} s  cámara: {:?}  micrófono: {:?}", names(&u.camera), names(&u.microphone));
            }
            WatchEvent::Jobs(j) => println!("{at:5.1} s  trabajos: {:?}", j.iter().map(|j| (&j.program, j.percent)).collect::<Vec<_>>()),
            WatchEvent::Downloads(d) => println!("{at:5.1} s  descargas: {}", d.len()),
            other => println!("{at:5.1} s  {other:?}"),
        }
    }));
    for o in Observer::ALL { watch.set(o, only.is_empty() || only.contains(&format!("{o:?}"))); }

    let icons = Arc::new(AtomicU32::new(0));
    let got = icons.clone();
    let launcher = Arc::new(Launcher::start(Arc::new(move |event| match event {
        LauncherEvent::Apps => println!("índice listo en {} ms", start.elapsed().as_millis()),
        LauncherEvent::Icon(_) => { got.fetch_add(1, Relaxed); }
        LauncherEvent::Failed(m) => println!("{m}"),
    })));
    std::thread::sleep(Duration::from_secs(4));
    let apps = launcher.apps();
    println!("programas: {} ({} de la Tienda)", apps.len(), apps.iter().filter(|a| a.is_store()).count());
    if !quiet {
        let t = Instant::now();
        let running = launcher.running();
        println!("corriendo del menú: {} ({:?})", running.len(), t.elapsed());
        let t = Instant::now();
        println!("con ventana: {} ({:?})", programs::with_window().len(), t.elapsed());
        println!("monitor bajo el ratón: {:?}", front::monitor_under_mouse().map(|m| (m.w, m.h, m.primary)));
        let t = Instant::now();
        for q in ["c", "calc", "visual", "zzzz", "chorme", "12*3", "10 km a mi"] { launcher.query(q, &[], true, 8); }
        println!("7 consultas: {:?}", t.elapsed());
        let t = Instant::now();
        for a in apps.iter() { launcher.icon(&a.id); }
        while icons.load(Relaxed) < apps.len() as u32 && t.elapsed() < Duration::from_secs(20) { std::thread::sleep(Duration::from_millis(5)); }
        println!("iconos: {} de {} en {:?}", icons.load(Relaxed), apps.len(), t.elapsed());
    }
    let rate = rate();
    let (before, from) = (cycles(), Instant::now());
    std::thread::sleep(Duration::from_secs(secs).saturating_sub(start.elapsed()).max(Duration::from_secs(5)));
    let (used, wall) = ((cycles() - before) as f64 / rate, from.elapsed().as_secs_f64());
    println!("reposo: {:.2} ms de CPU en {wall:.0} s = {:.4} % de un núcleo; avisos: {}", used * 1e3, used / wall * 100.0, events.load(Relaxed));
    let t = Instant::now();
    drop(watch);
    drop(launcher);
    println!("cerrado en {:?}", t.elapsed());
}
