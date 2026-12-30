//! Todos los servicios juntos sobre una carpeta temporal. El historial del portapapeles va apagado: no se lee el real.
use islet_core::*;
use islet_system::{write_agent, System};
use std::{
    path::PathBuf,
    sync::{
        mpsc::{channel, Receiver},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

fn start() -> (System, Receiver<Event>) {
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let sink: Sink = Arc::new(move |e| drop(tx.lock().unwrap().send(e)));
    (System::start(sink, &Config { clipboard_history: false, ..Default::default() }), rx)
}
fn wait<T>(rx: &Receiver<Event>, what: &str, f: impl Fn(Event) -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(6);
    while let Ok(e) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
        if let Some(t) = f(e) {
            return t;
        }
    }
    panic!("no llegó: {what}");
}

#[test]
fn servicios() {
    let dir = std::env::temp_dir().join(format!("islet-servicios-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("ISLET_DATA", &dir);
    let file: PathBuf = dir.join("ejemplo.txt");
    std::fs::write(&file, "x").unwrap();

    let (s, rx) = start();
    assert!(!s.handle(&Action::PlayPause) && !s.handle(&Action::Quit));
    let stats = wait(&rx, "estadísticas", |e| if let Event::Stats(s) = e { Some(s) } else { None });
    assert!(stats.memory_total_gb > 1.0);

    // Estante.
    assert!(s.handle(&Action::AddFiles(vec![file.clone()])));
    let id = wait(&rx, "estante con icono", |e| match e {
        Event::Shelf(v) if v.first().is_some_and(|i| i.icon.is_some()) => Some(v[0].id),
        _ => None,
    });

    // Agentes: aparece, cambia y se descarta.
    let mut a = Agent { id: "prueba".into(), title: "Compilar".into(), detail: String::new(), project: "Islet".into(), status: AgentStatus::Working, updated: 0 };
    let agents = |e| if let Event::Agents(v) = e { Some(v) } else { None };
    write_agent(&a).unwrap();
    let at = Instant::now();
    wait(&rx, "agente", |e| agents(e).filter(|v| v.len() == 1 && v[0].status == AgentStatus::Working));
    assert!(at.elapsed() < Duration::from_secs(1), "{:?}", at.elapsed());
    a.status = AgentStatus::Needs;
    write_agent(&a).unwrap();
    wait(&rx, "agente pide permiso", |e| agents(e).filter(|v| v[0].status == AgentStatus::Needs));
    s.handle(&Action::DismissAgent("prueba".into()));
    wait(&rx, "agente descartado", |e| agents(e).filter(Vec::is_empty));
    assert!(!dir.join("agents").join("prueba.json").exists());
    // Alguien borra la carpeta entera: debe recuperarse sola.
    std::fs::remove_dir_all(dir.join("agents")).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    write_agent(&a).unwrap();
    wait(&rx, "agente tras recrear la carpeta", |e| agents(e).filter(|v| v.len() == 1));
    s.handle(&Action::ClearAgents);
    wait(&rx, "agentes vacíos", |e| agents(e).filter(Vec::is_empty));

    // Temporizador, posponer y quitar.
    s.handle(&Action::AddTimer { secs: 1, text: "té".into() });
    let r = wait(&rx, "temporizador", |e| if let Event::ReminderFired(r) = e { Some(r) } else { None });
    s.handle(&Action::Snooze { id: r.id, secs: 300 });
    wait(&rx, "pospuesto", |e| if let Event::Reminders(v) = e { v.iter().any(|r| !r.fired && r.total_secs == 300).then_some(()) } else { None });

    let at = Instant::now();
    drop(s);
    assert!(at.elapsed() < Duration::from_millis(800), "cierre lento: {:?}", at.elapsed());

    // Todo se recupera al volver a abrir.
    let (s, rx) = start();
    let seen = std::cell::Cell::new((false, false));
    wait(&rx, "datos guardados", |e| {
        // Los eventos llegan en cualquier orden.
        let mut s = seen.get();
        match e {
            Event::Shelf(v) => s.0 |= v.len() == 1 && v[0].name == "ejemplo.txt",
            Event::Reminders(v) => s.1 |= v.len() == 1 && !v[0].fired,
            _ => {}
        }
        seen.set(s);
        (s.0 && s.1).then_some(())
    });
    s.handle(&Action::RemoveShelf(id));
    wait(&rx, "estante vacío", |e| if let Event::Shelf(v) = e { v.is_empty().then_some(()) } else { None });
    assert!(file.exists(), "el original no se toca");
    drop(s);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Abre una consola un instante, por eso no corre por defecto: `cargo test -- --ignored abrir`.
#[test]
#[ignore]
fn abrir_del_estante() {
    let dir = std::env::temp_dir().join(format!("islet-abrir-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("ISLET_DATA", &dir);
    let file = dir.join("marca ñ.cmd");
    std::fs::write(&file, "@echo ok> marca.txt\r\n@exit\r\n").unwrap();
    let (s, rx) = start();
    s.handle(&Action::AddFiles(vec![file]));
    let id = wait(&rx, "estante", |e| if let Event::Shelf(v) = e { v.first().map(|i| i.id) } else { None });
    s.handle(&Action::OpenShelf(id));
    let end = Instant::now() + Duration::from_secs(5);
    while !dir.join("marca.txt").exists() {
        assert!(Instant::now() < end, "no se abrió");
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(s);
    std::thread::sleep(Duration::from_millis(500));
    std::fs::remove_dir_all(&dir).unwrap();
}
