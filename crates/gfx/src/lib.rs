//! Capa de dibujo de Islet: Direct3D 11 + Direct2D 1.1 + DirectWrite + DirectComposition.
//!
//! ```no_run
//! use islet_gfx::{Color, Gfx, Icon, Island, Rect, Text, Weight};
//! # fn demo(hwnd: windows::Win32::Foundation::HWND, (w, h): (u32, u32), dpi: u32) -> windows::core::Result<()> {
//! let gfx = Gfx::new()?;                              // uno por programa, en el hilo de la ventana
//! let mut target = gfx.window_target(hwnd, w, h)?;    // píxeles físicos; ventana con WS_EX_NOREDIRECTIONBITMAP
//! target.draw(dpi as f32 / 96.0, |c| {                // de aquí en adelante, píxeles lógicos
//!     let isla = Island::new(Rect::new(20.0, 10.0, 190.0, 36.0), 18.0, 18.0, 0.0);
//!     c.island_shadow(&isla, 24.0, 6.0, Color::BLACK.alpha(0.4));
//!     c.island_fill(&isla, Color::hex(0x0B0C0E));     // o c.island(rect, r_top, r_bottom, ears, color)
//!     c.island_stroke(&isla, 1.0, Color::WHITE.alpha(0.1));
//!     c.clip_island(&isla, |c| {
//!         let mut r = isla.rect.inset_xy(10.0, 0.0);
//!         c.icon(Icon::Timer, r.cut_left(18.0), Color::hex(0x6FE3B8));   // se centra solo
//!         r.cut_left(8.0);
//!         c.text("04:59", r, &Text::new(13.0, Color::WHITE).weight(Weight::Semibold).tabular());
//!     });
//! })?;
//! # Ok(()) }
//! ```
//!
//! Lo que hay que saber:
//! - **Unidades.** `window_target` y `resize` van en píxeles físicos; `render_to_png`/`render_to_pixels` y todo `Canvas`, en
//!   lógicos (el PNG mide `w * scale`).
//! - **`draw` puede llamar dos veces a su función** si se perdió el dispositivo: vaciar al empezar cualquier lista que se
//!   llene dibujando. En reposo, `needs_redraw()` dice si hay que repintar por ese motivo.
//! - **Texto**: centrado en vertical en su rectángulo salvo `.top()`; mayúsculas y números quedan a la altura del icono
//!   vecino. Mide `LINE_HEIGHT * size` por renglón. `measure` sirve para dar el ancho exacto.
//! - **`image`** recibe `&Arc<Pixels>` (la caché va por `Arc`) y cubre el rectángulo; `Rect::contain` para verla entera.
//! - **Nitidez**: posiciones en reposo sobre la rejilla con `snap`/`snap_rect`. Bajo `transform` con escala o
//!   desplazamiento fraccionario el texto no se ajusta a la rejilla (se mueve suave, algo menos nítido).
//! - **Clics**: `Island::contains` y `Island::polygon` dan la silueta exacta.
//! - **Coste**: `shadow`, `blur`, `layer` y los recortes redondeados son lo caro; con radio 0 `clip_round` es casi gratis.
//! - **Privacidad**: la caché guarda el texto dibujado; `Gfx::trim` la vacía (al borrar el portapapeles, por ejemplo).
//! - Un solo hilo: nada de aquí es `Send`.

pub use canvas::Canvas;
pub use device::{save_png, Gfx, WindowTarget};
pub use geom::{Color, Rect};
pub use icons::Icon;
pub use page::Page;
pub use path::Island;
pub use text::{Align, Text, Weight, LINE_HEIGHT};

mod cache;
mod canvas;
mod device;
mod geom;
mod icons;
mod page;
mod path;
mod text;
