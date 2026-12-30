//! Puente entre la puerta común a internet (`islet-net`) y los errores del clima.
use crate::model::WeatherError;
use islet_net::NetError;

/// Por qué no hubo respuesta. `Cancelled` nunca llega a la interfaz.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fail {
    Cancelled,
    Error(WeatherError),
}
impl From<WeatherError> for Fail {
    fn from(e: WeatherError) -> Self {
        Fail::Error(e)
    }
}
impl From<NetError> for WeatherError {
    fn from(e: NetError) -> Self {
        match e {
            NetError::Offline => WeatherError::Offline,
            NetError::NoConnection => WeatherError::NoConnection,
            NetError::Timeout => WeatherError::Timeout,
            NetError::NotSecure => WeatherError::NotSecure,
            NetError::BadResponse => WeatherError::BadResponse,
            NetError::RateLimited => WeatherError::RateLimited,
            NetError::Server(s) => WeatherError::Server(s),
        }
    }
}

pub(crate) fn get(host: &str, path: &str, cancelled: &dyn Fn() -> bool) -> Result<Vec<u8>, Fail> {
    islet_net::get(host, path, cancelled).map_err(|e| match e {
        islet_net::Fail::Cancelled => Fail::Cancelled,
        islet_net::Fail::Error(e) => Fail::Error(e.into()),
    })
}
