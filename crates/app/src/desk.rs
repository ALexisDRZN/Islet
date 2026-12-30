//! Widgets del escritorio: lo que la isla sabe de ellos y el hilo que los lleva, encendido solo si hay alguno.
use islet_widgets::{Action, Data, Kind, Palette, Widgets};
use std::{thread::JoinHandle, time::{Duration, Instant}};

/// Lo que el usuario pide desde la vista Widgets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Edit(bool),
    Add(Kind),
    Clear,
}
#[derive(Clone, Debug, Default)]
pub struct Desk {
    /// Qué tipos hay puestos.
    pub placed: Vec<Kind>,
    /// Los que se ven ahora: solo para ellos se mide y se manda algo.
    pub visible: Vec<Kind>,
    pub editing: bool,
    /// Se están quitando todos: en pausa no hay hilo, y hace falta uno para borrarlos.
    pub clearing: bool,
    /// Lo último que no se pudo hacer.
    pub failed: Option<String>,
    /// Las últimas notas que crearon: su marca y el número que les tocó.
    pub made: Vec<(u64, u64)>,
    /// Hay algo nuevo que contarles.
    pub stale: bool,
}
impl Desk {
    /// ¿Hace falta el hilo? `on`: no están en pausa.
    pub fn needed(&self, on: bool) -> bool {
        self.editing || self.clearing || (on && !self.placed.is_empty())
    }
    /// La nota ya creada con esta marca.
    pub fn made(&self, draft: u64) -> Option<u64> {
        self.made.iter().find(|m| m.0 == draft).map(|m| m.1)
    }
    pub fn note_made(&mut self, draft: u64, id: u64) {
        // Con las que se escriben a la vez sobra; las viejas ya las tiene su widget.
        if self.made.len() >= 16 {
            self.made.remove(0);
        }
        self.made.push((draft, id));
        self.stale = true;
    }
    pub fn shows(&self, k: Kind) -> bool {
        self.visible.contains(&k)
    }
}

/// El hilo de los widgets.
#[derive(Default)]
pub struct Service {
    on: Option<Widgets>,
    /// El anterior, que todavía guarda.
    leaving: Option<JoinHandle<()>>,
    offered: Vec<Kind>,
}
impl Service {
    pub fn is_on(&self) -> bool {
        self.on.is_some()
    }
    pub fn start(&mut self, p: Palette, callback: impl Fn(Action) + Send + Sync + 'static) {
        if let Some(h) = self.leaving.take() {
            // Son milésimas, y solo si se quitaron y pusieron seguidos: el nuevo tiene que leer lo que el otro guardó.
            let _ = h.join();
        }
        self.on = Some(Widgets::start(p, callback));
        self.offered.clear();
    }
    /// Los suelta en otro hilo: cerrar sus ventanas y guardar tarda.
    pub fn stop(&mut self) {
        if let Some(w) = self.on.take() {
            self.leaving = std::thread::Builder::new().name("islet-cierre".into()).spawn(move || drop(w)).ok();
        }
    }
    /// Los suelta y espera un momento a que manden lo que se estaba escribiendo en ellos.
    pub fn finish(&mut self, limit: Duration) {
        self.stop();
        let end = Instant::now() + limit;
        while self.leaving.as_ref().is_some_and(|h| !h.is_finished()) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    pub fn close(&mut self) -> Option<JoinHandle<()>> {
        self.stop();
        self.leaving.take()
    }
    pub fn order(&self, o: Order) {
        let Some(w) = &self.on else { return };
        match o {
            Order::Edit(on) => w.edit(on),
            Order::Add(k) => w.add(k),
            Order::Clear => w.clear(),
        }
    }
    pub fn dress(&self, p: Palette) {
        if let Some(w) = &self.on {
            w.set_theme(p);
        }
    }
    pub fn tell(&mut self, offered: Vec<Kind>, d: Data) {
        let Some(w) = &self.on else { return };
        if self.offered != offered {
            w.offer(offered.clone());
            self.offered = offered;
        }
        w.set_data(d);
    }
    /// Solo pruebas en vivo.
    pub fn probe(&self) -> Option<islet_widgets::Probe> {
        self.on.as_ref()?.probe()
    }
    pub fn pretend(&self, on: bool) {
        if let Some(w) = &self.on {
            w.pretend(on);
        }
    }
}
