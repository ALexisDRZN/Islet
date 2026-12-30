//! Posición de la ventana, distribución de la barra y atajos. Lógica pura.
use islet_gfx::Rect;

/// Rectángulo de pantalla en píxeles físicos.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScreenRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}
impl ScreenRect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self { left, top, right, bottom }
    }
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
}

pub const DEFAULT_SIZE: (f32, f32) = (420.0, 620.0);
pub const MIN_SIZE: (f32, f32) = (340.0, 280.0);
const GAP: f32 = 10.0;
const MARGIN: f32 = 8.0;

/// Centrada bajo la isla y siempre dentro del área de trabajo. `size` en píxeles lógicos.
pub fn place(island: ScreenRect, work: ScreenRect, size: (f32, f32), scale: f32) -> ScreenRect {
    let px = |v: f32| (v * scale).round() as i32;
    let m = px(MARGIN);
    let w = px(size.0).min(work.width() - 2 * m).max(1);
    let top = (island.bottom + px(GAP)).clamp(work.top + m, (work.bottom - m - px(MIN_SIZE.1)).max(work.top + m));
    let h = px(size.1).min(work.bottom - m - top).max(1);
    let center = island.left + island.width() / 2;
    let left = (center - w / 2).min(work.right - m - w).max(work.left + m);
    ScreenRect::new(left, top, left + w, top + h)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Back,
    Forward,
    Reload,
    Address,
    External,
    Pin,
    Close,
    /// Botones del aviso o del panel: 0 = el seguro.
    Choice(u8),
}

/// Zonas de la barra, en píxeles lógicos.
pub struct Bar {
    pub back: Rect,
    pub forward: Rect,
    pub reload: Rect,
    pub address: Rect,
    /// Donde va el campo de texto nativo.
    pub edit: Rect,
    pub external: Rect,
    pub pin: Rect,
    pub close: Rect,
    pub prompt: Option<Prompt>,
}
pub struct Prompt {
    pub area: Rect,
    pub text: Rect,
    pub deny: Rect,
    pub allow: Rect,
}
pub const BAR_H: f32 = 52.0;
pub const PROMPT_H: f32 = 84.0;
/// Franja superior para arrastrar la ventana.
const GRIP_H: f32 = 13.0;
/// Alto del borde superior que cambia el tamaño.
pub const RESIZE: f32 = 4.0;

pub fn bar_height(prompt: bool) -> f32 {
    BAR_H + if prompt { PROMPT_H } else { 0.0 }
}
pub fn bar(width: f32, prompt: bool) -> Bar {
    const B: f32 = 30.0;
    let mut row = Rect::new(6.0, GRIP_H, (width - 12.0).max(0.0), 32.0);
    let back = row.cut_left(B);
    let forward = row.cut_left(B);
    let reload = row.cut_left(B);
    let close = row.cut_right(B);
    let pin = row.cut_right(B);
    let external = row.cut_right(B);
    let address = row.inset_xy(5.0, 0.0);
    Bar {
        back,
        forward,
        reload,
        address,
        edit: Rect::new(address.x + 12.0, address.y + 6.0, (address.w - 24.0).max(0.0), 20.0),
        external,
        pin,
        close,
        prompt: prompt.then(|| {
            let area = Rect::new(8.0, BAR_H, (width - 16.0).max(0.0), PROMPT_H - 8.0);
            let mut inner = area.inset_xy(12.0, 8.0);
            let mut buttons = inner.cut_bottom(28.0);
            let allow = buttons.cut_right(92.0);
            buttons.cut_right(8.0);
            Prompt { area, text: inner, deny: buttons.cut_right(92.0), allow }
        }),
    }
}
impl Bar {
    pub fn hit(&self, x: f32, y: f32) -> Option<Button> {
        if let Some(p) = &self.prompt {
            if p.deny.contains(x, y) {
                return Some(Button::Choice(0));
            }
            if p.allow.contains(x, y) {
                return Some(Button::Choice(1));
            }
        }
        [
            (self.back, Button::Back),
            (self.forward, Button::Forward),
            (self.reload, Button::Reload),
            (self.address, Button::Address),
            (self.external, Button::External),
            (self.pin, Button::Pin),
            (self.close, Button::Close),
        ]
        .into_iter()
        .find(|(r, _)| r.contains(x, y))
        .map(|(_, b)| b)
    }
}
/// Botón del panel (sin página, error). Coincide con lo que dibuja `paint`.
pub fn panel_button(w: f32, h: f32) -> Rect {
    let area = Rect::new(0.0, BAR_H, w, (h - BAR_H).max(0.0));
    let (cx, cy) = area.center();
    Rect::centered_at(cx, cy + 74.0, 200.0, 34.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    FocusAddress,
    Back,
    Forward,
    Reload,
    Escape,
    Close,
}
/// Atajos del navegador; lo demás sigue hacia la página.
pub fn shortcut(vk: u16, ctrl: bool, alt: bool, shift: bool) -> Option<Shortcut> {
    const F5: u16 = 0x74;
    match (vk, ctrl, alt, shift) {
        (0x4C, true, false, false) | (0x44, false, true, false) | (0x75, false, false, false) => Some(Shortcut::FocusAddress), // Ctrl+L, Alt+D, F6
        (0x25, false, true, false) | (0xA6, false, false, false) => Some(Shortcut::Back),
        (0x27, false, true, false) | (0xA7, false, false, false) => Some(Shortcut::Forward),
        (F5, _, false, _) | (0x52, true, false, _) => Some(Shortcut::Reload),
        (0x1B, false, false, false) => Some(Shortcut::Escape),
        (0x57, true, false, false) => Some(Shortcut::Close),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const WORK: ScreenRect = ScreenRect::new(0, 0, 1920, 1040);

    #[test]
    fn debajo_de_la_isla() {
        let r = place(ScreenRect::new(865, 8, 1055, 44), WORK, DEFAULT_SIZE, 1.0);
        assert_eq!(r, ScreenRect::new(750, 54, 1170, 674));
        let r = place(ScreenRect::new(1730, 16, 2110, 88), ScreenRect::new(0, 0, 3840, 2080), DEFAULT_SIZE, 2.0);
        assert_eq!((r.width(), r.height(), r.top), (840, 1240, 108));
    }
    #[test]
    fn nunca_se_sale() {
        for island in [
            ScreenRect::new(-3000, -500, -2900, -400), ScreenRect::new(1900, 1000, 1990, 1036), ScreenRect::new(0, 0, 10, 10),
            ScreenRect::new(5000, 5000, 5100, 5100),
        ] {
            for work in [WORK, ScreenRect::new(-1280, -200, 0, 520), ScreenRect::new(0, 0, 300, 200)] {
                for scale in [1.0, 1.5, 2.0] {
                    let r = place(island, work, DEFAULT_SIZE, scale);
                    assert!(r.left >= work.left && r.top >= work.top && r.right <= work.right && r.bottom <= work.bottom, "{island:?} {work:?} {scale}: {r:?}");
                    assert!(r.width() > 0 && r.height() > 0);
                }
            }
        }
    }
    #[test]
    fn la_barra_no_se_encima() {
        for w in [MIN_SIZE.0, DEFAULT_SIZE.0, 900.0] {
            let b = bar(w, true);
            let row = [b.back, b.forward, b.reload, b.address, b.external, b.pin, b.close];
            for p in row.windows(2) {
                assert!(p[0].right() <= p[1].x + 0.01 && p[0].w >= 28.0 && p[0].h >= 28.0);
            }
            assert!(b.close.right() <= w && b.edit.w > 80.0);
            let p = b.prompt.as_ref().expect("aviso");
            assert!(p.deny.right() < p.allow.x && p.text.bottom() <= p.allow.y + 0.01 && p.area.bottom() <= bar_height(true));
        }
    }
    #[test]
    fn clics() {
        let b = bar(420.0, false);
        let at = |r: Rect| b.hit(r.center().0, r.center().1);
        assert_eq!((at(b.back), at(b.address), at(b.close)), (Some(Button::Back), Some(Button::Address), Some(Button::Close)));
        assert_eq!(b.hit(200.0, 5.0), None, "la franja de arriba arrastra");
        assert_eq!(b.hit(380.0, 100.0), None);
        let b = bar(420.0, true);
        let p = b.prompt.as_ref().expect("aviso");
        assert_eq!(b.hit(p.deny.center().0, p.deny.center().1), Some(Button::Choice(0)));
        assert_eq!(b.hit(p.allow.center().0, p.allow.center().1), Some(Button::Choice(1)));
    }
    #[test]
    fn atajos() {
        assert_eq!(shortcut(0x4C, true, false, false), Some(Shortcut::FocusAddress));
        assert_eq!(shortcut(0x25, false, true, false), Some(Shortcut::Back));
        assert_eq!(shortcut(0x25, false, false, false), None, "la flecha sola es de la página");
        assert_eq!(shortcut(0x74, false, false, false), Some(Shortcut::Reload));
        assert_eq!(shortcut(0x1B, false, false, false), Some(Shortcut::Escape));
        assert_eq!(shortcut(0x46, true, false, false), None, "Ctrl+F es del navegador");
        assert_eq!(shortcut(0x4C, true, true, false), None, "AltGr no es Ctrl");
    }
}
