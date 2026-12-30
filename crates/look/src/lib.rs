//! El aspecto propio de Islet: personaje, escenas de estación, temas del usuario y vidrio.
//!
//! ```no_run
//! use islet_look::{Buddy, Glass, Kind, Material, Mood, Scene, Stage, Theme};
//! # fn demo(c: &islet_gfx::Canvas, hwnd: windows::Win32::Foundation::HWND, isla: islet_gfx::Island, dt: f32) -> windows::core::Result<()> {
//! let tema = Theme::import("islet-tema:1;Marea;071821;6FDCE0").unwrap_or_else(|_| Theme::seasons()[5].clone());
//! let p = tema.palette();                                   // todo derivado y con AA
//! let mut escena = Stage::new(Scene::Sea);
//! escena.step(dt);                                          // tiempo real; volver tras `next_frame()`
//! escena.draw(c, &isla, &p);                                // en lugar del degradado de fondo
//! let mut yo = Buddy::new(Kind::Dune);
//! yo.set(Mood::Dancing);
//! yo.step(dt);
//! yo.draw(c, islet_gfx::Rect::new(20.0, 20.0, 72.0, 72.0));
//! let mut vidrio = Glass::new(hwnd)?;                       // la ventana de `WindowTarget`
//! islet_look::paint(c, &isla, &p, Material::Liquid, 1.0);    // el fondo de la isla, en lugar del opaco
//! vidrio.update(&[isla], c.scale(), Material::Liquid, 1.0)?;
//! # Ok(()) }
//! ```
pub use buddy::{Buddy, Kind, Mood};
pub use color::{Hsv, Picker, Rgb};
pub use glass::{paint, Blocked, Glass, Material, Permit, Presence};
pub use look::{Look, Status};
pub use scene::{Scene, Stage};
pub use theme::{Palette, Theme};

mod buddy;
mod color;
mod effect;
mod glass;
mod look;
mod scene;
mod shape;
mod theme;
