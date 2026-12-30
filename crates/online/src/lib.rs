//! Lo que Islet puede buscar en internet y la música propia: letras, traducción, clima ampliado, radio, chats de IA y
//! órdenes de voz. Todo nace apagado: un servicio existe solo mientras la aplicación conserva su valor, y soltarlo lo
//! apaga. Cada módulo trae `PRIVACY`, la frase exacta que se le enseña al usuario antes de encenderlo.
pub mod chats;
pub mod favorites;
pub mod library;
pub mod lyrics;
pub mod player;
pub mod radio;
pub mod sky;
pub mod translate;
pub mod voice;
mod problem;
mod worker;

pub use problem::Problem;
