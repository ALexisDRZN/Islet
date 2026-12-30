//! El comportamiento, sin hilos ni esperas: recibe órdenes con la hora en que se dieron y dice cuándo despertarlo.
use crate::{
    alarms::{self, AlarmSpec, Alarms, Ring},
    calendar::{Add, Calendars, Done, Job, Saved as SavedCalendars},
    disk::{self, Disk, Read},
    focus::{PomodoroSettings, SavedPomodoro, SavedStopwatch, Stopwatch, Timer},
    link::Secret,
    notes::{Note, Notes},
    time::{civil, Now, Zone, DAY},
    PlanEvent, Problem,
};
use serde::Serialize;
use serde_json::Value;
use std::{path::Path, sync::Arc, time::Instant};

pub enum Cmd {
    CreateNote(u64, String),
    EditNote(u64, String),
    PinNote(u64, bool),
    DeleteNote(u64),
    UndoNote(u64),
    Pomodoro(Button),
    PomodoroSettings(PomodoroSettings),
    Stopwatch(Button),
    AddAlarm(u64, AlarmSpec),
    ChangeAlarm(u64, AlarmSpec),
    EnableAlarm(u64, bool),
    DeleteAlarm(u64),
    SnoozeAlarm(u64, u32),
    DismissAlarm(u64),
    AddLink(u64, Secret),
    AddFile(u64, String),
    RemoveCalendar(u64),
    Refresh,
    Stop,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Button {
    Start,
    Pause,
    /// Saltar la fase o marcar una vuelta.
    Next,
    Reset,
}

/// Cuándo hace falta despertar. La hora de reloj (ms) sigue siendo correcta tras suspender; la monótona, si cambian la hora.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wake {
    pub wall: Option<i64>,
    pub mono: Option<Instant>,
}

#[derive(Default)]
struct Dirty {
    notes: bool,
    pomodoro: bool,
    stopwatch: bool,
    alarms: bool,
    calendar: bool,
}
#[derive(Default, Serialize)]
struct SavedPlan {
    alarms: Vec<alarms::Saved>,
    pomodoro: Option<SavedPomodoro>,
    stopwatch: Option<SavedStopwatch>,
}

pub type ZoneSource = Box<dyn Fn((i64, i64)) -> Zone + Send>;

pub struct Core {
    zone_source: ZoneSource,
    zone: Zone,
    zone_year: i64,
    last: Now,
    notes: Notes,
    timer: Timer,
    stopwatch: Stopwatch,
    /// Se tocaron antes de poder leer el archivo: ya no se reemplazan con lo guardado.
    touched: (bool, bool),
    alarms: Alarms,
    calendars: Calendars,
    quiet: Option<Instant>,
    /// notas, plan, calendario
    disks: [Disk; 3],
    dirty: Dirty,
    out: Vec<PlanEvent>,
    stopping: bool,
}

/// Diferencia entre relojes que ya no es un ajuste fino.
const JUMP: i64 = 3_000;

impl Core {
    pub fn new(dir: &Path, zone_source: ZoneSource, now: Now) -> Self {
        let mut c = Self {
            zone_source,
            zone: Zone::default(),
            zone_year: i64::MIN,
            last: now,
            notes: Notes::default(),
            timer: Timer::default(),
            stopwatch: Stopwatch::default(),
            touched: (false, false),
            alarms: Alarms::default(),
            calendars: Calendars::default(),
            quiet: None,
            disks: ["notes.json", "plan.json", "calendar.json"].map(|f| Disk::new(dir.join(f))),
            dirty: Dirty { notes: true, pomodoro: true, stopwatch: true, alarms: true, calendar: true },
            out: Vec::new(),
            stopping: false,
        };
        c.update_zone(now, true);
        c
    }
    pub fn zone(&self) -> &Zone {
        &self.zone
    }
    pub fn stopping(&self) -> bool {
        self.stopping
    }
    fn update_zone(&mut self, now: Now, force: bool) {
        let year = civil(self.zone.day(now.secs())).0;
        if !force && year == self.zone_year {
            return;
        }
        self.zone_year = year;
        let zone = (self.zone_source)((year - 1, year + 2));
        if zone != self.zone {
            self.zone = zone;
            self.dirty.alarms = true;
            // Las horas flotantes y los días completos dependen de la zona.
            self.calendars.refresh(now);
        }
    }

    fn read(&mut self, now: Now) {
        fn got<T>(r: Read<T>, out: &mut Vec<PlanEvent>) -> Option<T> {
            match r {
                Read::Got(t) => Some(t),
                Read::Damaged(t) => {
                    out.push(PlanEvent::Problem(Problem::Damaged));
                    Some(t)
                }
                Read::Busy => None,
            }
        }
        if self.disks[0].pending_read(now) {
            let r = self.disks[0].read(now, disk::take_list::<Note>);
            if let Some(v) = got(r, &mut self.out) {
                self.notes.merge(v);
                self.dirty.notes = true;
            }
        }
        if self.disks[1].pending_read(now) {
            let r = self.disks[1].read(now, |mut v, bad| {
                *bad |= !v.is_object() && !v.is_null();
                let mut part = |k: &str| v.get_mut(k).map(Value::take).filter(|v| !v.is_null());
                let alarms = part("alarms").map(|v| disk::take_list(v, bad)).unwrap_or_default();
                let pomodoro = part("pomodoro").and_then(|v| disk::take(v, bad));
                SavedPlan { alarms, pomodoro, stopwatch: part("stopwatch").and_then(|v| disk::take(v, bad)) }
            });
            if let Some(p) = got(r, &mut self.out) {
                self.alarms.merge(p.alarms, now);
                if let Some(s) = p.pomodoro.filter(|_| !self.touched.0) {
                    let (timer, change) = Timer::load(s, now, &self.zone);
                    self.timer = timer;
                    if let Some(c) = change {
                        self.phase_changed(c, now);
                        // Islet pudo morir con No molestar puesto: se pide quitarlo.
                        if c.0 == crate::Phase::Work && self.timer.view().settings.focus {
                            self.quiet = Some(now.mono);
                        }
                    }
                }
                if let Some(s) = p.stopwatch.filter(|_| !self.touched.1) {
                    self.stopwatch = Stopwatch::load(s, now);
                }
                (self.dirty.alarms, self.dirty.pomodoro, self.dirty.stopwatch) = (true, true, true);
            }
        }
        if self.disks[2].pending_read(now) {
            let r = self.disks[2].read(now, SavedCalendars::read);
            if let Some(s) = got(r, &mut self.out) {
                self.calendars.merge(s, now);
                self.dirty.calendar = true;
            }
        }
    }
    fn phase_changed(&mut self, (from, to, cause): crate::focus::Change, now: Now) {
        self.out.push(PlanEvent::PhaseChanged { from, to, cause });
        self.dirty.pomodoro = true;
        self.disks[1].touch(now);
    }

    fn apply(&mut self, cmd: Cmd, now: Now) {
        let secs = now.secs().max(0) as u64;
        let (notes, plan, cal) = (0, 1, 2);
        let (disk, changed, flag) = match cmd {
            Cmd::CreateNote(id, t) => (notes, self.notes.create(id, t, secs), &mut self.dirty.notes),
            Cmd::EditNote(id, t) => (notes, self.notes.edit(id, &t, secs), &mut self.dirty.notes),
            Cmd::PinNote(id, on) => (notes, self.notes.pin(id, on), &mut self.dirty.notes),
            Cmd::DeleteNote(id) => (notes, self.notes.delete(id), &mut self.dirty.notes),
            Cmd::UndoNote(id) => (notes, self.notes.undo(id), &mut self.dirty.notes),
            Cmd::Pomodoro(b) => {
                self.touched.0 = true;
                // La fase pudo terminar un instante antes de tocar el botón.
                if let Some(c) = self.timer.tick(now, &self.zone) {
                    self.phase_changed(c, now);
                }
                let changed = match b {
                    Button::Start => self.timer.start(now),
                    Button::Pause => self.timer.pause(now),
                    Button::Reset => self.timer.reset(),
                    Button::Next => {
                        let c = self.timer.skip(now);
                        self.phase_changed(c, now);
                        true
                    }
                };
                (plan, changed, &mut self.dirty.pomodoro)
            }
            Cmd::PomodoroSettings(s) => {
                self.touched.0 = true;
                (plan, self.timer.configure(s), &mut self.dirty.pomodoro)
            }
            Cmd::Stopwatch(b) => {
                self.touched.1 = true;
                let w = &mut self.stopwatch;
                let changed = match b {
                    Button::Start => w.start(now),
                    Button::Pause => w.pause(now),
                    Button::Next => w.lap(now),
                    Button::Reset => w.reset(),
                };
                (plan, changed, &mut self.dirty.stopwatch)
            }
            Cmd::AddAlarm(id, s) => {
                let ok = self.alarms.add(id, s, now);
                if !ok {
                    self.out.push(PlanEvent::Problem(Problem::Full));
                }
                (plan, ok, &mut self.dirty.alarms)
            }
            Cmd::ChangeAlarm(id, s) => (plan, self.alarms.change(id, s, now), &mut self.dirty.alarms),
            Cmd::EnableAlarm(id, on) => (plan, self.alarms.enable(id, on, now), &mut self.dirty.alarms),
            Cmd::DeleteAlarm(id) => (plan, self.alarms.delete(id), &mut self.dirty.alarms),
            Cmd::SnoozeAlarm(id, min) => (plan, self.alarms.snooze(id, min, now), &mut self.dirty.alarms),
            Cmd::DismissAlarm(id) => (plan, self.alarms.dismiss(id), &mut self.dirty.alarms),
            Cmd::AddLink(..) | Cmd::AddFile(..) => {
                let r = match cmd {
                    Cmd::AddLink(id, s) => self.calendars.add_link(id, s, now),
                    Cmd::AddFile(id, p) => self.calendars.add_file(id, p, now),
                    _ => return,
                };
                let problem = match r {
                    Add::Done => None,
                    Add::Full => Some(Problem::Full),
                    Add::Repeated => Some(Problem::Repeated),
                    Add::NotSealed => Some(Problem::NotSealed),
                };
                let ok = problem.is_none();
                self.out.extend(problem.map(PlanEvent::Problem));
                (cal, ok, &mut self.dirty.calendar)
            }
            Cmd::RemoveCalendar(id) => (cal, self.calendars.remove(id), &mut self.dirty.calendar),
            Cmd::Refresh => return self.calendars.refresh(now),
            Cmd::Stop => {
                self.stopping = true;
                return;
            }
        };
        if changed {
            *flag = true;
            self.disks[disk].touch(now);
        }
    }

    /// Una vuelta completa. `zone_changed` y `resumed` vienen de Windows.
    pub fn step(&mut self, now: Now, cmds: Vec<(Now, Cmd)>, done: Vec<Done>, zone_changed: bool, resumed: bool) -> Vec<PlanEvent> {
        let jump = now.wall - self.last.wall_at(now.mono);
        self.last = now;
        self.update_zone(now, zone_changed);
        self.read(now);
        if jump.abs() >= JUMP {
            // El Pomodoro y el cronómetro siguen por el reloj monótono; lo guardado lleva hora de pared y se rehace.
            self.disks[1].touch(now);
            self.dirty.alarms |= self.alarms.clock_changed(jump / 1000, now);
        }
        if resumed {
            self.calendars.resumed(now);
        }
        for (at, c) in cmds {
            self.apply(c, at);
        }
        for d in done {
            self.calendars.done(d, now);
            self.dirty.calendar = true;
        }
        if !self.stopping {
            self.tick(now);
        }
        if self.stopping {
            self.disks.iter_mut().for_each(Disk::hurry);
            self.read(now);
        }
        self.publish();
        for i in 0..self.disks.len() {
            let force = self.stopping;
            let failed = match i {
                0 => self.disks[i].save(now, force, || self.notes.to_save()),
                1 => self.disks[i].save(now, force, || SavedPlan { alarms: self.alarms.0.clone(), pomodoro: Some(self.timer.save(now)), stopwatch: Some(self.stopwatch.save(now)) }),
                _ => self.disks[i].save(now, force, || self.calendars.save()),
            };
            if failed {
                self.out.push(PlanEvent::Problem(Problem::NotSaved));
            }
        }
        std::mem::take(&mut self.out)
    }
    fn tick(&mut self, now: Now) {
        if let Some(c) = self.timer.tick(now, &self.zone) {
            self.phase_changed(c, now);
        }
        if self.timer.roll(now, &self.zone) {
            self.dirty.pomodoro = true;
        }
        for r in self.alarms.tick(now, &self.zone) {
            self.dirty.alarms = true;
            self.disks[1].touch(now);
            self.out.push(match r {
                Ring::Now(a) => PlanEvent::AlarmRang(a),
                Ring::Missed(alarm, at) => PlanEvent::AlarmMissed { alarm, at },
            });
        }
        for e in self.calendars.tick(now.secs()) {
            self.disks[2].touch(now);
            self.out.push(PlanEvent::EventSoon(e));
        }
        let quiet = self.timer.quiet();
        if quiet != self.quiet {
            self.quiet = quiet;
            self.out.push(PlanEvent::Focus(quiet));
        }
    }
    fn publish(&mut self) {
        let d = std::mem::take(&mut self.dirty);
        let mut out = Vec::new();
        if d.notes {
            out.push(PlanEvent::Notes(Arc::new(self.notes.list().to_vec())));
        }
        if d.pomodoro {
            out.push(PlanEvent::Pomodoro(self.timer.view()));
        }
        if d.stopwatch {
            out.push(PlanEvent::Stopwatch(self.stopwatch.clone()));
        }
        if d.alarms {
            out.push(PlanEvent::Alarms(self.alarms.view(&self.zone)));
        }
        if d.calendar {
            out.push(PlanEvent::Calendar(self.calendars.view()));
        }
        // El estado va antes que los avisos: quien recibe "sonó" ya ve la lista al día.
        out.append(&mut self.out);
        self.out = out;
    }
    pub fn jobs(&mut self, now: Now) -> Vec<Job> {
        self.calendars.jobs(now)
    }
    pub fn jobs_finished(&mut self) {
        self.calendars.finished();
    }
    pub fn next(&self, now: Now) -> Wake {
        let ends = self.timer.ends();
        let secs = now.secs();
        let midnight = (self.timer.view().sessions_today > 0).then(|| self.zone.to_utc((self.zone.day(secs) + 1) * DAY));
        let wall = [self.alarms.next(&self.zone), self.calendars.next_notice(secs), midnight].into_iter().flatten().map(|s| s * 1000);
        Wake {
            wall: wall.chain(ends.map(|e| now.wall_at(e))).min(),
            mono: ends.into_iter().chain(self.disks.iter().filter_map(Disk::due)).chain(self.calendars.due()).min(),
        }
    }
}

#[cfg(test)]
#[path = "core_tests.rs"]
mod tests;
