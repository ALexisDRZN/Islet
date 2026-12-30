//! Comprobación en vivo sin mostrar contenido: solo cuenta. `--toast` crea tres notificaciones propias,
//! silenciosas y sin ventana, comprueba que llegan y las quita. No toca las demás.
use islet_live::gpu::GpuSensors;
use islet_live::notifications::{NotificationEvent, Notifications};
use std::sync::{mpsc::channel, Arc};
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Data::Xml::Dom::XmlDocument;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

fn cpu() -> Duration {
    let mut t = [FILETIME::default(); 4];
    let [a, b, k, u] = &mut t;
    unsafe { GetProcessTimes(GetCurrentProcess(), a, b, k, u).unwrap() };
    let ns = |f: &FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) * 100;
    Duration::from_nanos(ns(&t[2]) + ns(&t[3]))
}

fn main() -> windows::core::Result<()> {
    let (tx, rx) = channel();
    let gpu = GpuSensors::start(Arc::new(move |r| { let _ = tx.send(r); }));
    println!("gpu {:?}", rx.recv_timeout(Duration::from_secs(5)));
    let t = Instant::now();
    drop(gpu);
    println!("gpu cerrada en {:?}", t.elapsed());

    let (tx, rx) = channel();
    let service = Notifications::start(Arc::new(move |e| { let _ = tx.send(e); }));
    let toast = std::env::args().any(|a| a == "--toast");
    let title = format!("Islet prueba {}", std::process::id());
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe"));
    let (start, mut sent, mut count) = (Instant::now(), None::<Instant>, 0);
    let mut mine: Option<u32> = None;
    let mut base = None;
    while start.elapsed() < Duration::from_secs(if toast { 14 } else { 22 }) {
        match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(NotificationEvent::Access(a)) => println!("acceso {a:?}"),
            Ok(NotificationEvent::Quiet(q)) => println!("no molestar {q}"),
            Ok(NotificationEvent::Arrived(n)) => println!("aviso; propia: {}", n.title == title),
            Ok(NotificationEvent::List(l)) => {
                println!("lista {} | con app {} | con icono {} | con titulo {} | {:?}", l.len(), l.iter().filter(|n| !n.app.is_empty()).count(),
                    l.iter().filter(|n| n.icon.is_some()).count(), l.iter().filter(|n| !n.title.is_empty()).count(), start.elapsed());
                match (l.iter().find(|n| n.title == title), &mine) {
                    (Some(n), None) => {
                        println!("llego la propia: cuerpo {:?} app {:?} icono {:?} tras {:?}", n.body, n.app, n.icon, sent.map(|s| s.elapsed()));
                        mine = Some(n.id);
                        service.dismiss(n.id);
                    }
                    (None, Some(_)) => { println!("la propia se quito"); mine = None; }
                    _ => {}
                }
            }
            Err(_) => {}
        }
        if start.elapsed() > Duration::from_secs(2) && base.is_none() { base = Some((cpu(), Instant::now())); }
        if toast && count < 3 && start.elapsed() > Duration::from_secs(3 + 3 * count) {
            let xml = XmlDocument::new()?;
            xml.LoadXml(&HSTRING::from(format!("<toast><visual><binding template='ToastGeneric'><text>{title}</text><text>linea 1</text><text>linea 2</text></binding></visual><audio silent='true'/></toast>")))?;
            let n = ToastNotification::CreateToastNotification(&xml)?;
            n.SetSuppressPopup(true)?;
            notifier.as_ref().map_err(Clone::clone)?.Show(&n)?;
            sent = Some(Instant::now());
            count += 1;
        }
    }
    if let Some((c, t)) = base { println!("CPU {:?} en {:?}", cpu() - c, t.elapsed()); }
    let t = Instant::now();
    drop(service);
    println!("cerrado en {:?}", t.elapsed());
    Ok(())
}
