//! Rejilla del escritorio: celdas, imán y dónde queda cada widget según las pantallas que haya. Lógica pura.
use crate::model::Size;
use serde::{Deserialize, Serialize};

/// Celda y separación, en píxeles lógicos.
pub const CELL: f32 = 72.0;
pub const GAP: f32 = 12.0;
const STEP: f32 = CELL + GAP;
const MARGIN: f32 = 16.0;
/// En la pantalla principal, sitio para la isla cerrada.
const TOP: f32 = 56.0;

pub fn span(cells: i32) -> f32 {
    cells as f32 * STEP - GAP
}

/// Rectángulo en píxeles físicos.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Px {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}
impl Px {
    pub const fn new(l: i32, t: i32, r: i32, b: i32) -> Self {
        Self { l, t, r, b }
    }
    pub fn w(&self) -> i32 {
        self.r - self.l
    }
    pub fn h(&self) -> i32 {
        self.b - self.t
    }
    pub fn center(&self) -> (i32, i32) {
        ((self.l + self.r) / 2, (self.t + self.b) / 2)
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.l && x < self.r && y >= self.t && y < self.b
    }
    pub fn at(&self, x: i32, y: i32) -> Self {
        Self::new(x, y, x + self.w(), y + self.h())
    }
    /// ¿La tapan por completo entre todas estas? Resta una por una y mira si queda algo.
    pub fn covered(&self, by: &[Px]) -> bool {
        let mut left = vec![*self];
        for c in by {
            let mut next = Vec::with_capacity(left.len());
            for p in left {
                let i = Px::new(p.l.max(c.l), p.t.max(c.t), p.r.min(c.r), p.b.min(c.b));
                if i.w() <= 0 || i.h() <= 0 {
                    next.push(p);
                    continue;
                }
                let parts = [Px::new(p.l, p.t, p.r, i.t), Px::new(p.l, i.b, p.r, p.b), Px::new(p.l, i.t, i.l, i.b), Px::new(i.r, i.t, p.r, i.b)];
                next.extend(parts.into_iter().filter(|q| q.w() > 0 && q.h() > 0));
            }
            left = next;
            if left.is_empty() {
                return true;
            }
        }
        false
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// Identificador del monitor, estable entre reinicios.
    pub key: String,
    pub full: Px,
    /// Sin la barra de tareas.
    pub work: Px,
    pub scale: f32,
    pub primary: bool,
}
impl Screen {
    fn top(&self) -> f32 {
        if self.primary { TOP } else { MARGIN }
    }
    /// Columnas y filas que caben.
    pub fn cells(&self) -> (i32, i32) {
        let n = |px: i32, used: f32| (((px as f32 / self.scale - used + GAP) / STEP).floor() as i32).max(2);
        (n(self.work.w(), 2.0 * MARGIN), n(self.work.h(), self.top() + MARGIN))
    }
    fn origin(&self) -> (f32, f32) {
        let free = self.work.w() as f32 / self.scale - span(self.cells().0);
        (self.work.l as f32 / self.scale + (free / 2.0).floor(), self.work.t as f32 / self.scale + self.top())
    }
    pub fn rect(&self, (col, row): (i32, i32), size: Size) -> Px {
        let (x0, y0) = self.origin();
        let (w, h) = size.cells();
        let (l, t) = (((x0 + col as f32 * STEP) * self.scale).round() as i32, ((y0 + row as f32 * STEP) * self.scale).round() as i32);
        Px::new(l, t, l + (span(w) * self.scale).round() as i32, t + (span(h) * self.scale).round() as i32)
    }
    /// Celda más cercana a un rectángulo con esa esquina, dentro de la pantalla.
    pub fn snap(&self, l: i32, t: i32, size: Size) -> (i32, i32) {
        let ((x0, y0), (w, h), (cols, rows)) = (self.origin(), size.cells(), self.cells());
        let n = |v: i32, o: f32, max: i32| (((v as f32 / self.scale - o) / STEP).round() as i32).clamp(0, max.max(0));
        (n(l, x0, cols - w), n(t, y0, rows - h))
    }
}

/// Lo que el usuario eligió: celda y medidas que tenía la rejilla entonces.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Home {
    pub screen: String,
    pub col: i32,
    pub row: i32,
    pub cols: i32,
    pub rows: i32,
}
/// Dónde está ahora.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub screen: usize,
    pub cell: (i32, i32),
}

fn clash(a: ((i32, i32), Size), b: ((i32, i32), Size)) -> bool {
    let ((aw, ah), (bw, bh)) = (a.1.cells(), b.1.cells());
    a.0 .0 < b.0 .0 + bw && b.0 .0 < a.0 .0 + aw && a.0 .1 < b.0 .1 + bh && b.0 .1 < a.0 .1 + ah
}
/// El hueco libre más cercano a `want`. `None`: no cabe.
pub fn nearest(s: &Screen, want: (i32, i32), size: Size, taken: &[((i32, i32), Size)]) -> Option<(i32, i32)> {
    let ((w, h), (cols, rows)) = (size.cells(), s.cells());
    let free = |c: &(i32, i32)| !taken.iter().any(|t| clash((*c, size), *t));
    let all = (0..=cols - w).flat_map(|c| (0..=rows - h).map(move |r| (c, r)));
    all.filter(free).min_by_key(|c| (c.0 - want.0).pow(2) + (c.1 - want.1).pow(2))
}

/// Coloca todos con las pantallas de este momento. Quien tiene su pantalla y su sitio, ahí queda; los demás van al hueco más
/// cercano sin que se olvide de dónde venían. La primera pantalla de la lista es la principal.
pub fn resolve(items: &[(Home, Size)], screens: &[Screen]) -> Vec<Spot> {
    let mut out: Vec<Option<Spot>> = vec![None; items.len()];
    // Lo que estaba en la mitad derecha (o inferior) se cuenta desde ese lado: sigue junto a su borde al cambiar la resolución.
    let anchor = |v: i32, len: i32, then: i32, now: i32| if then != now && 2 * v + len > then { now - (then - v) } else { v };
    let want = |h: &Home, z: Size, s: &Screen| {
        let ((cols, rows), (w, k)) = (s.cells(), z.cells());
        (anchor(h.col, w, h.cols, cols), anchor(h.row, k, h.rows, rows))
    };
    let taken = |out: &[Option<Spot>], screen: usize| -> Vec<((i32, i32), Size)> {
        out.iter().zip(items).filter_map(|(o, i)| o.filter(|o| o.screen == screen).map(|o| (o.cell, i.1))).collect()
    };
    for (i, (h, z)) in items.iter().enumerate() {
        let Some(n) = screens.iter().position(|s| s.key == h.screen) else { continue };
        let (c, (w, k), (cols, rows)) = (want(h, *z, &screens[n]), z.cells(), screens[n].cells());
        let fits = c.0 >= 0 && c.1 >= 0 && c.0 + w <= cols && c.1 + k <= rows;
        if fits && !taken(&out, n).iter().any(|t| clash((c, *z), *t)) {
            out[i] = Some(Spot { screen: n, cell: c });
        }
    }
    for (i, (h, z)) in items.iter().enumerate() {
        if out[i].is_some() || screens.is_empty() {
            continue;
        }
        let own = screens.iter().position(|s| s.key == h.screen).unwrap_or(0);
        let order = std::iter::once(own).chain((0..screens.len()).filter(|n| *n != own));
        let spot = order.filter_map(|n| nearest(&screens[n], want(h, *z, &screens[n]), *z, &taken(&out, n)).map(|cell| Spot { screen: n, cell })).next();
        // Ni un hueco: encimado, pero a la vista.
        out[i] = Some(spot.unwrap_or(Spot { screen: own, cell: (0, 0) }));
    }
    out.into_iter().map(|o| o.unwrap_or(Spot { screen: 0, cell: (0, 0) })).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn screen(key: &str, l: i32, w: i32, h: i32, scale: f32, primary: bool) -> Screen {
        Screen { key: key.into(), full: Px::new(l, 0, l + w, h), work: Px::new(l, 0, l + w, h - 48), scale, primary }
    }
    fn home(s: &Screen, col: i32, row: i32) -> Home {
        let (cols, rows) = s.cells();
        Home { screen: s.key.clone(), col, row, cols, rows }
    }
    #[test]
    fn celdas_e_iman() {
        let s = screen("a", 0, 1920, 1080, 1.0, true);
        assert_eq!(s.cells(), (22, 11));
        for size in Size::ALL {
            for c in [(0, 0), (3, 2), (18, 7)] {
                let r = s.rect(c, size);
                assert_eq!(s.snap(r.l + 20, r.t - 20, size), c);
            }
        }
        assert_eq!(s.snap(-5000, 9000, Size::L), (0, 7));
        let d = screen("b", 1920, 2560, 1440, 1.5, false);
        let r = d.rect((0, 0), Size::S);
        assert_eq!((r.w(), r.h()), (234, 234));
        assert!(d.work.contains(r.l, r.t) && d.rect((d.cells().0 - 4, d.cells().1 - 4), Size::L).b <= d.work.b);
    }
    #[test]
    fn hueco_mas_cercano() {
        let s = screen("a", 0, 1920, 1080, 1.0, true);
        assert_eq!(nearest(&s, (4, 4), Size::S, &[]), Some((4, 4)));
        let c = nearest(&s, (4, 4), Size::S, &[((4, 4), Size::S)]).unwrap();
        assert!(!clash((c, Size::S), ((4, 4), Size::S)) && (c.0 - 4).abs() + (c.1 - 4).abs() == 2);
        let full: Vec<_> = (0..22).flat_map(|c| (0..11).map(move |r| ((c, r), Size::S))).collect();
        assert_eq!(nearest(&s, (0, 0), Size::S, &full), None);
    }
    #[test]
    fn pantallas_que_van_y_vienen() {
        let (a, b) = (screen("a", 0, 1920, 1080, 1.0, true), screen("b", 1920, 1920, 1080, 1.0, false));
        let items = [(home(&a, 0, 0), Size::S), (home(&b, 0, 0), Size::M), (home(&a, 20, 9), Size::S)];
        let both = [a.clone(), b.clone()];
        let at = |v: &[Spot]| v.iter().map(|s| (s.screen, s.cell)).collect::<Vec<_>>();
        let before = resolve(&items, &both);
        assert_eq!(at(&before), [(0, (0, 0)), (1, (0, 0)), (0, (20, 9))]);
        // Sin la segunda, el suyo pasa a la principal sin encimarse; al volver, regresa.
        let one = resolve(&items, &both[..1]);
        assert!(one.iter().all(|s| s.screen == 0) && !clash((one[1].cell, Size::M), (one[0].cell, Size::S)));
        assert_eq!(resolve(&items, &both), before);
        // Menos resolución: el de la esquina inferior derecha sigue en ella.
        let small = [screen("a", 0, 1280, 720, 1.0, true)];
        let (cols, rows) = small[0].cells();
        assert_eq!(resolve(&items[2..], &small)[0].cell, (cols - 2, rows - 2));
        // Más widgets que sitio: ninguno se pierde.
        let many: Vec<_> = (0..30).map(|i| (home(&a, i % 5 * 4, i % 2 * 4), Size::L)).collect();
        assert!(resolve(&many, &small).iter().all(|s| s.cell.0 + 4 <= cols && s.cell.1 + 4 <= rows));
        assert_eq!(resolve(&items, &[]).len(), 3);
    }
    #[test]
    fn tapado_entre_varias() {
        let w = Px::new(100, 100, 300, 300);
        assert!(!w.covered(&[]));
        assert!(w.covered(&[Px::new(0, 0, 1920, 1080)]));
        assert!(w.covered(&[Px::new(0, 0, 200, 400), Px::new(200, 50, 500, 200), Px::new(150, 200, 500, 300)]));
        assert!(!w.covered(&[Px::new(0, 0, 200, 400), Px::new(200, 50, 500, 200), Px::new(201, 200, 500, 300)]), "queda una raya de un píxel");
        assert!(!w.covered(&[Px::new(300, 100, 500, 300)]), "tocarse no es tapar");
    }
}
