//! Rectángulo en píxeles físicos del escritorio virtual. El origen puede ser negativo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Zone {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Zone {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    /// El que abarca dos píxeles, ambos incluidos.
    pub fn between(a: (i32, i32), b: (i32, i32)) -> Self {
        Self::new(a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs() + 1, (a.1 - b.1).abs() + 1)
    }
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
    pub fn contains(&self, (x, y): (i32, i32)) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn intersect(&self, o: &Self) -> Self {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        Self::new(x, y, (self.right().min(o.right()) - x).max(0), (self.bottom().min(o.bottom()) - y).max(0))
    }
    pub fn area(&self) -> i64 {
        self.w.max(0) as i64 * self.h.max(0) as i64
    }
    pub(crate) fn offset(&self, dx: i32, dy: i32) -> Self {
        Self::new(self.x + dx, self.y + dy, self.w, self.h)
    }
    pub(crate) fn max_one(&self) -> Self {
        Self::new(self.x, self.y, self.w.max(1), self.h.max(1))
    }
}
impl From<windows::Win32::Foundation::RECT> for Zone {
    fn from(r: windows::Win32::Foundation::RECT) -> Self {
        Self::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zonas() {
        let a = Zone::between((5, 9), (-3, 2));
        assert_eq!(a, Zone::new(-3, 2, 9, 8));
        assert!(a.contains((5, 9)) && !a.contains((6, 9)));
        assert_eq!(a.intersect(&Zone::new(0, 0, 100, 4)), Zone::new(0, 2, 6, 2));
        assert!(a.intersect(&Zone::new(50, 50, 5, 5)).is_empty());
    }
}
