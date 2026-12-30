//! Control: conexiones, brillo, No molestar, escritorio, batería de los dispositivos y energía.
use crate::{hub::{activity::at_time, state::{key, Area, Switch}, HubCmd, HubOut, HubSlide}, state::State, ui::{id, Cmd, Cx, Look, Slide, RADIUS}, views::home};
use islet_control::{PowerOrder, VpnState, QUIET_SPANS};
use islet_gfx::{Icon, Rect, Weight};

const TILE: f32 = 60.0;
const ROW: f32 = 42.0;
const GAP: f32 = 6.0;
const DEVICE: f32 = 36.0;

/// VPN que no caben en su casilla: con una, basta la casilla.
fn vpns(s: &State) -> &[islet_control::Vpn] {
    s.hub.vpns.as_deref().filter(|v| v.len() > 1).unwrap_or_default()
}
pub fn height(s: &State) -> f32 {
    let h = &s.hub;
    let rows = 2 + vpns(s).len() + h.screens.as_ref().map_or(1, |v| v.len().max(1));
    let notes = [Area::Radios, Area::Vpn, Area::Screens, Area::Quiet, Area::Desktop, Area::Power].iter().filter(|a| h.trouble.contains_key(a)).count();
    let devices = h.devices.len().div_ceil(2) as f32 * (DEVICE + GAP);
    (TILE + GAP + rows as f32 * (ROW + GAP) + notes as f32 * 34.0 + devices + 34.0).min(super::MAX_BODY)
}

pub fn draw(cx: &mut Cx, r: Rect) {
    cx.stack(id("control", 0), r, |cx, k| {
        links(cx, k);
        quiet(cx, k);
        screens(cx, k);
        let clean = cx.s.hub.clean.unwrap_or(false);
        let sub = match (cx.s.hub.clean, busy(cx, &Switch::Clean)) {
            (_, true) => "Un momento…",
            (None, _) => "Averiguando cómo está…",
            (Some(true), _) => "Los iconos están ocultos",
            _ => "Oculta los iconos",
        };
        if cx.s.hub.icons_off && !clean {
            let r = cx.row(k, ROW);
            cx.card(r);
            cx.labels(r.inset_xy(13.0, 0.0), "Escritorio limpio", "Ya ocultas los iconos desde Windows", cx.p.text2);
        } else {
            cx.switch(k, id("limpio", 0), "Escritorio limpio", sub, clean, HubCmd::Switch(Switch::Clean, !clean).into());
        }
        trouble(cx, k, Area::Desktop);
        devices(cx, k);
        power(cx, k);
    });
}

fn busy(cx: &Cx, s: &Switch) -> bool {
    cx.s.hub.pending.contains_key(s)
}
/// Por qué no salió lo último, debajo de lo que falló, con la puerta a Windows si ahí se arregla.
fn trouble(cx: &mut Cx, k: &mut Rect, a: Area) {
    let Some(m) = cx.s.hub.trouble.get(&a) else { return };
    let fix = match a {
        Area::Radios => Some(HubOut::RadioSettings),
        Area::Vpn => Some(HubOut::VpnSettings),
        _ => None,
    };
    let w = if fix.is_some() { cx.button_width("Abrir Windows", None) } else { 0.0 };
    let t = cx.t(11.5, cx.p.warn).lines(2);
    let h = cx.c.measure(m, k.w - 16.0 - w, &t).1.ceil() + 2.0;
    let mut r = cx.row(k, if fix.is_some() { h.max(28.0) } else { h }).inset_xy(2.0, 0.0);
    if let Some(o) = fix {
        cx.button(id("arreglo", a as u64), r.cut_right(w).centered(w, 28.0), "Abrir Windows", None, Look::Soft, o.into());
        r.cut_right(12.0);
    }
    cx.c.text(m, r, &t);
}

// --- Conexiones ---

fn links(cx: &mut Cx, k: &mut Rect) {
    let h = &cx.s.hub;
    let line = cx.row(k, TILE);
    let radio = |s: Switch, on: Option<bool>, off: &str, yes: String| {
        let sub = match on {
            _ if h.radios.is_none() => "Buscando…".into(),
            None => "No hay".into(),
            Some(true) => yes,
            Some(false) => off.into(),
        };
        (on, sub, on.map(|on| Cmd::from(HubCmd::Switch(s.clone(), !on))), busy(cx, &s))
    };
    let r = h.radios.as_ref();
    let wifi = radio(Switch::Wifi, r.and_then(|r| r.wifi), "Apagado", r.and_then(|r| r.network.clone()).unwrap_or_else(|| "Sin conectar".into()));
    let blue = radio(Switch::Bluetooth, r.and_then(|r| r.bluetooth), "Apagado", "Encendido".into());
    let plane = radio(Switch::Airplane, r.map(|r| r.airplane), "Apagado", "Todo en silencio".into());
    let list = h.vpns.as_deref();
    let live = list.into_iter().flatten().find(|v| v.state != VpnState::Off);
    let vpn = match (list, live) {
        (None, _) => (None, "Buscando…".into(), None, false),
        (Some([]), _) => (Some(false), "Añadir en Windows".into(), Some(HubOut::VpnSettings.into()), false),
        (Some(_), Some(v)) => (Some(v.state == VpnState::On), v.name.clone(), Some(HubCmd::Switch(Switch::Vpn(v.id.clone()), false).into()), v.state == VpnState::Connecting || busy(cx, &Switch::Vpn(v.id.clone()))),
        (Some([one]), _) => (Some(false), one.name.clone(), Some(HubCmd::Switch(Switch::Vpn(one.id.clone()), true).into()), busy(cx, &Switch::Vpn(one.id.clone()))),
        (Some(many), _) => (Some(false), format!("{} para elegir", many.len()), None, false),
    };
    let icon = |on: Option<bool>| if on == Some(true) { Icon::Wifi } else { Icon::WifiOff };
    let tiles = [(icon(wifi.0), "Wi-Fi", wifi), (Icon::Bluetooth, "Bluetooth", blue), (Icon::Plane, "Modo avión", plane), (Icon::Key, "VPN", vpn)];
    for (i, ((icon, name, t), b)) in tiles.into_iter().zip(line.columns(4, 8.0)).enumerate() {
        tile(cx, id("enlace", i as u64), b, icon, name, t);
    }
    trouble(cx, k, Area::Radios);
    for v in vpns(cx.s) {
        let on = v.state != VpnState::Off;
        let sub = if v.state == VpnState::Connecting || busy(cx, &Switch::Vpn(v.id.clone())) { "Conectando…" } else if on { "Conectada" } else { "" };
        cx.switch(k, id("vpn", key(&v.id)), &v.name, sub, on, HubCmd::Switch(Switch::Vpn(v.id.clone()), !on).into());
    }
    trouble(cx, k, Area::Vpn);
}

type Tile = (Option<bool>, String, Option<Cmd>, bool);
fn tile(cx: &mut Cx, key: u64, r: Rect, icon: Icon, name: &str, (on, sub, cmd, waits): Tile) {
    let p = cx.p;
    let h = if cmd.is_some() { cx.heat(key) } else { 0.0 };
    let v = cx.ui.anim(key ^ 0x71, (on == Some(true)) as u32 as f32, 0.22);
    cx.c.fill_round(r, RADIUS, p.fill.mix(p.fill2, h * 0.7).mix(p.accent.alpha(0.18 + 0.06 * h), v));
    let mut k = r.inset_xy(11.0, 9.0);
    let top = k.cut_top(18.0);
    let color = if on.is_none() { p.text3 } else { p.text2.mix(p.accent, v) };
    cx.c.icon(icon, Rect { w: 18.0, ..top }, color);
    if waits {
        cx.spinner((top.right() - 7.0, top.center().1), 6.0);
    } else if on == Some(true) {
        cx.c.circle((top.right() - 4.0, top.y + 5.0), 3.0, p.accent);
    }
    k.cut_top(1.0);
    cx.c.text(name, k.cut_top(14.0).offset(0.0, 1.0), &cx.t(11.5, p.text).weight(Weight::Semibold));
    cx.c.text(&sub, k.offset(0.0, 1.5), &cx.t(10.5, p.text2));
    if let Some(cmd) = cmd {
        cx.focus_ring(key, r.inset(2.5), RADIUS - 2.5);
        cx.button_hit(key, r, cmd);
    }
}

// --- No molestar ---

fn quiet(cx: &mut Cx, k: &mut Rect) {
    let (p, q) = (cx.p, cx.s.hub.quiet.clone());
    let r = cx.row(k, ROW);
    cx.card(r);
    let mut b = r.inset_xy(13.0, 0.0);
    let (on, ours) = q.as_ref().map_or((false, false), |q| (q.active, q.ours));
    cx.c.icon(Icon::Moon, b.cut_left(17.0), if on { p.accent } else { p.text2 });
    b.cut_left(10.0);
    let sub = match &q {
        None => "Averiguando cómo está…".into(),
        // Lo encendió el usuario en Windows: se respeta y se dice.
        Some(q) if q.active && !q.ours => "Lo encendiste en Windows, y así se queda".into(),
        Some(q) if q.active => match q.until.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()) {
            Some(t) => format!("Hasta las {}{}", at_time(t.as_secs(), cx.s), if cx.s.hub.focus_quiet { ", por el Pomodoro" } else { "" }),
            None => "Hasta que lo quites".into(),
        },
        _ => "Calla los avisos de Windows".into(),
    };
    if on && ours {
        let w = cx.button_width("Quitar", None);
        cx.button(id("quieto-no", 0), b.cut_right(w).offset(5.0, 0.0).centered(w, 30.0), "Quitar", None, Look::Soft, HubCmd::QuietOff.into());
    } else if q.is_some() && !on {
        let mut s = b.cut_right(4.0 * 58.0 + 3.0 * 4.0).offset(5.0, 0.0);
        for (i, (label, span)) in ["30 min", "1 h", "2 h", "Siempre"].into_iter().zip(QUIET_SPANS).enumerate() {
            cx.button(id("quieto", i as u64), s.cut_left(58.0).centered(58.0, 30.0), label, None, Look::Soft, HubCmd::Quiet(span).into());
            s.cut_left(4.0);
        }
    }
    b.cut_right(10.0);
    cx.labels(b, "No molestar", &sub, p.text2);
    trouble(cx, k, Area::Quiet);
}

// --- Brillo ---

fn screens(cx: &mut Cx, k: &mut Rect) {
    let p = cx.p;
    let list = cx.s.hub.screens.as_deref();
    let scan = (!cx.s.hub.scanned).then(|| Cmd::from(HubOut::ScanScreens));
    match list {
        Some(v) if !v.is_empty() => {
            for (i, d) in v.iter().enumerate() {
                let r = cx.row(k, ROW);
                cx.card(r);
                let mut b = r.inset_xy(13.0, 0.0);
                cx.c.icon(Icon::Sun, b.cut_left(17.0), p.text2);
                b.cut_left(10.0);
                // Los monitores externos no se buscan solos: preguntarles puede hacer parpadear a alguno.
                if let (0, Some(cmd)) = (i, &scan) {
                    let key = id("buscar-pantallas", 0);
                    let at = b.cut_right(28.0).offset(6.0, 0.0).centered(28.0, 28.0);
                    cx.icon_button(key, at, Icon::Search, 15.0, p.text2, cmd.clone());
                    cx.tip(key, at, "Buscar monitores externos");
                }
                let t = cx.t(12.0, p.text2).weight(Weight::Medium).tabular().end();
                cx.c.text(&format!("{} %", d.level), b.cut_right(40.0), &t);
                b.cut_right(10.0);
                let bar = b.cut_right(230.0);
                b.cut_right(12.0);
                cx.slider(id("brillo", key(&d.id)), bar.centered(230.0, 30.0), d.level as f32 / 100.0, p.accent, Some(Slide::Hub(HubSlide::Screen(key(&d.id)))));
                let name = if d.built_in { "Brillo" } else { &d.name };
                cx.c.text(name, b, &cx.t(12.5, p.text).weight(Weight::Medium));
            }
        }
        _ => {
            let sub = match (list, &scan) {
                (None, _) => "Buscando pantallas…",
                (_, Some(_)) => "Esta PC no tiene pantalla propia que lo permita",
                _ => "Ningún monitor deja cambiarlo desde la PC",
            };
            let key = id("brillo-no", 0);
            match scan.filter(|_| list.is_some()) {
                Some(cmd) => cx.link(k, key, "Brillo", sub, "Buscar monitores", cmd),
                None => {
                    let r = cx.row(k, ROW);
                    cx.card(r);
                    cx.labels(r.inset_xy(13.0, 0.0), "Brillo", sub, p.text2);
                }
            }
        }
    }
    trouble(cx, k, Area::Screens);
}

// --- Dispositivos y energía ---

fn devices(cx: &mut Cx, k: &mut Rect) {
    let p = cx.p;
    for pair in cx.s.hub.devices.chunks(2) {
        for (d, r) in pair.iter().zip(cx.row(k, DEVICE).columns(2, 6.0)) {
            cx.c.fill_round(r, 11.0, p.fill);
            let mut b = r.inset_xy(12.0, 0.0);
            cx.c.icon(Icon::Bluetooth, b.cut_left(15.0), p.text2);
            b.cut_left(8.0);
            let c = if d.percent <= 20 { p.danger } else { p.text2 };
            cx.c.text(&format!("{} %", d.percent), b.cut_right(36.0), &cx.t(12.0, c).weight(Weight::Medium).tabular().end());
            b.cut_right(6.0);
            home::battery(cx, b.cut_right(25.0), d.percent as f32 / 100.0, false, c);
            b.cut_right(10.0);
            cx.c.text(&d.name, b, &cx.t(12.5, p.text));
        }
    }
}

fn power(cx: &mut Cx, k: &mut Rect) {
    let line = cx.row(k, 32.0);
    let list = [
        (Icon::Lock, "Bloquear", "", PowerOrder::Lock),
        (Icon::Moon, "Suspender", "¿Suspender?", PowerOrder::Sleep),
        (Icon::Refresh, "Reiniciar", "¿Reiniciar?", PowerOrder::Restart),
        (Icon::Power, "Apagar", "¿Apagar?", PowerOrder::ShutDown),
    ];
    for (i, ((icon, name, ask, order), r)) in list.into_iter().zip(line.columns(4, 8.0)).enumerate() {
        let key = id("energia", i as u64);
        let cmd = Cmd::from(HubOut::Power(order));
        if ask.is_empty() {
            cx.button(key, r, name, Some(icon), Look::Soft, cmd);
            continue;
        }
        let on = cx.ui.asking.is_some_and(|a| a.0 == key);
        cx.button(key, r, if on { ask } else { name }, Some(icon), if on { Look::Danger } else { Look::Soft }, Cmd::Ask(key, Box::new(cmd)));
    }
    trouble(cx, k, Area::Power);
}
