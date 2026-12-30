//! Hilo que publica estadísticas y batería.
use crate::{battery, stats::Sampler, util::lock};
use islet_core::{Event, Sink};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Condvar, Mutex,
    },
    time::{Duration, Instant},
};

/// `true`: una muestra por segundo.
static ACTIVE: Mutex<bool> = Mutex::new(true);
static WAKE: Condvar = Condvar::new();

/// Con las gráficas a la vista, una muestra por segundo; sin ellas, una cada 5 s. Al activar, muestrea pronto.
pub fn set_stats_active(active: bool) {
    let mut a = lock(&ACTIVE);
    if *a != active {
        *a = active;
        WAKE.notify_all();
    }
}

pub fn wake() {
    let _g = lock(&ACTIVE);
    WAKE.notify_all();
}

pub fn run(sink: Sink, stop: &AtomicBool) {
    let _watch = battery::PowerWatch::new();
    let mut battery = battery::read();
    sink(Event::Battery(battery));
    let mut sampler = Sampler::new();
    let mut last = Instant::now();
    loop {
        let now_battery = battery::read();
        if now_battery != battery {
            battery = now_battery;
            sink(Event::Battery(battery));
        }
        let active = lock(&ACTIVE);
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let due = last + Duration::from_secs(if *active { 1 } else { 5 });
        let left = due.saturating_duration_since(Instant::now());
        if left.is_zero() {
            let watched = *active;
            drop(active);
            last = Instant::now();
            sink(Event::Stats(sampler.sample()));
            if watched {
                sampler.watch();
            }
        } else {
            drop(WAKE.wait_timeout(active, left));
        }
    }
}
