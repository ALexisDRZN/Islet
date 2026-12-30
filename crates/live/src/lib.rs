//! Notificaciones de Windows, FPS del juego en primer plano y sensores de la GPU.
//!
//! Todo vive en memoria y nada se registra: ni el texto de las notificaciones ni qué programas corren.
pub mod fps;
pub mod gpu;
pub mod notifications;
mod util;
