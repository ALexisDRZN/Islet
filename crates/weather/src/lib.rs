//! Clima de Open-Meteo para la ciudad que el usuario escribe. Sin clave, cuenta ni identificadores.
//!
//! Red: sin ciudad y sin búsquedas, o con "Sin internet" activado, no se abre ninguna conexión.
//! Sale de la PC solo el nombre buscado y, después, las coordenadas redondeadas a 0.1°. Nunca se
//! detecta la ubicación. (Como en cualquier conexión, el servidor ve la dirección IP.)
mod http;
mod model;
mod parse;
mod power;
mod service;

pub use model::*;
pub use service::Weather;

/// La licencia de los datos (CC BY 4.0) pide mostrar esto junto al clima o en Ajustes.
pub const ATTRIBUTION: &str = "Datos del clima: Open-Meteo.com (CC BY 4.0)";
