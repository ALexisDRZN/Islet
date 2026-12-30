//! Prueba manual: `convertir <formato|formatos> <archivo...> [--dpi N] [--calidad N] [--original] [--foto-jpeg] [--limite S] [--cancelar MS] [--espera MS] [--h264]`
use islet_convert::*;
use std::{path::PathBuf, sync::{mpsc, Arc}, time::{Duration, Instant}};

fn main() {
    let mut args = std::env::args().skip(1);
    let what = args.next().expect("falta el formato").to_lowercase();
    let (mut files, mut opts, mut cancel) = (Vec::new(), Options::default(), None);
    let mut wait = Duration::ZERO;
    while let Some(a) = args.next() {
        let mut n = || args.next().and_then(|v| v.parse::<u32>().ok()).expect("falta un número");
        match a.as_str() {
            "--dpi" => opts.dpi = n(),
            "--calidad" => opts.quality = n() as u8,
            "--limite" => opts.office_timeout = Duration::from_secs(n() as u64),
            "--cancelar" => cancel = Some(Duration::from_millis(n() as u64)),
            "--espera" => wait = Duration::from_millis(n() as u64),
            "--original" => opts.page = PageSize::Original,
            "--h264" => opts.force_h264 = true,
            "--foto-jpeg" => opts.pdf_photos_as_jpeg = true,
            _ => files.push(PathBuf::from(a)),
        }
    }
    if what == "formatos" {
        let t = Instant::now();
        let list = targets_for(&files);
        println!("{:?}\n{list:?}\nprimera consulta: {:?}", engines(), t.elapsed());
        return;
    }
    let target = Target::ALL.into_iter().find(|t| format!("{t:?}").to_lowercase() == what).expect("formato desconocido");
    let (tx, rx) = mpsc::channel();
    let c = Converter::start(Settings::default(), Arc::new(move |e| { let _ = tx.send(e); })).expect("no arrancó");
    let id = c.enqueue(files, target, opts);
    if let Some(d) = cancel { std::thread::sleep(d); c.cancel(id); }
    let (mut steps, mut last) = (0, 0.0);
    for e in rx {
        match e {
            ConvertEvent::Progress { fraction, .. } => { assert!(fraction >= last, "el progreso retrocedió"); last = fraction; steps += 1; }
            ConvertEvent::Finished { outcome, .. } => { 
                let name = |p: &PathBuf| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                println!("creados {}: {}", outcome.outputs.len(), outcome.outputs.iter().map(name).collect::<Vec<_>>().join(" | "));
                for f in &outcome.failures { println!("  FALLO {}: {}", name(&f.file), f.message); }
                if !outcome.skipped.is_empty() { println!("  omitidos {}", outcome.skipped.len()); }
                for n in &outcome.notes { println!("  aviso: {n}"); }
                println!("  cancelado={} tiempo={:?} progreso={steps} pasos, último {last:.2}", outcome.cancelled, outcome.elapsed);
                break;
             }
            _ => {}
        }
    }
    std::thread::sleep(wait);
    let t = Instant::now();
    drop(c);
    println!("cierre: {:?}", t.elapsed());
}
