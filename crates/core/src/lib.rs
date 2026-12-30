//! Contrato común: estado, eventos, acciones, configuración y animación. Sin dependencias de Windows.
pub mod anim;
pub mod config;
pub mod files;
pub mod keys;
pub mod model;
pub mod modules;
pub mod style;
pub mod tools;
pub use anim::Spring;
pub use config::{Config, Quick, Theme};
pub use keys::{Chord, Shortcut, Shortcuts};
pub use model::*;
pub use modules::Modules;
pub use style::{Pal, Style, Wear};
pub use tools::{ColorText, Tools};
