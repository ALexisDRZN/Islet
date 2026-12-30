//! Tipos públicos y cálculos puros: unidades, textos en español y hora local de la ciudad.
pub use islet_core::{Place, Units};

/// Redondea a 0.1° sin dejar "-0".
pub(crate) fn round_coord(v: f64) -> f64 {
    (v * 10.0).round() / 10.0 + 0.0
}

/// Estado del cielo, a partir del código WMO.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Condition {
    Clear,
    MostlyClear,
    PartlyCloudy,
    Cloudy,
    Fog,
    Drizzle,
    FreezingRain,
    LightRain,
    Rain,
    HeavyRain,
    Showers,
    LightSnow,
    Snow,
    HeavySnow,
    Thunderstorm,
    Hail,
    Unknown,
}
impl Condition {
    pub fn from_wmo(code: i64) -> Self {
        use Condition::*;
        match code {
            0 => Clear,
            1 => MostlyClear,
            2 => PartlyCloudy,
            3 => Cloudy,
            45 | 48 => Fog,
            51 | 53 | 55 => Drizzle,
            56 | 57 | 66 | 67 => FreezingRain,
            61 => LightRain,
            63 => Rain,
            65 | 82 => HeavyRain,
            80 | 81 => Showers,
            71 | 77 | 85 => LightSnow,
            73 => Snow,
            75 | 86 => HeavySnow,
            95 => Thunderstorm,
            96 | 99 => Hail,
            _ => Unknown,
        }
    }
    pub fn text(self, is_day: bool) -> &'static str {
        use Condition::*;
        match self {
            Clear if is_day => "Soleado",
            Clear => "Despejado",
            MostlyClear if is_day => "Mayormente soleado",
            MostlyClear => "Mayormente despejado",
            PartlyCloudy => "Parcialmente nublado",
            Cloudy => "Nublado",
            Fog => "Niebla",
            Drizzle => "Llovizna",
            FreezingRain => "Lluvia helada",
            LightRain => "Lluvia ligera",
            Rain => "Lluvia",
            HeavyRain => "Lluvia fuerte",
            Showers => "Chubascos",
            LightSnow => "Nevada ligera",
            Snow => "Nieve",
            HeavySnow => "Nevada fuerte",
            Thunderstorm => "Tormenta",
            Hail => "Tormenta con granizo",
            Unknown => "Sin datos del cielo",
        }
    }
}

/// Temperaturas en °C, viento en km/h, porcentajes 0..=100, horas en segundos desde 1970 (UTC).
#[derive(Clone, Debug, PartialEq)]
pub struct Current {
    pub temp: f32,
    pub feels_like: Option<f32>,
    pub condition: Condition,
    pub is_day: bool,
    pub humidity: Option<u8>,
    pub wind: Option<f32>,
    /// Probabilidad de lluvia de la hora en curso.
    pub rain_chance: Option<u8>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Hour {
    pub time: i64,
    pub temp: f32,
    pub condition: Condition,
    pub is_day: bool,
    pub rain_chance: Option<u8>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Day {
    pub date: Date,
    pub condition: Condition,
    pub high: f32,
    pub low: f32,
    pub rain_chance: Option<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Forecast {
    /// La ciudad pedida; comparar con la elegida si se acaba de cambiar.
    pub place: Place,
    pub current: Current,
    /// Momento de los datos según el servicio.
    pub observed_at: i64,
    /// Segundos que hay que sumar a UTC para la hora local de la ciudad.
    pub utc_offset: i32,
    /// Hasta 24 horas desde la actual; para mostrar, `next_hours`.
    pub hours: Vec<Hour>,
    /// Hasta 7 días desde hoy; para mostrar, `today` y `next_days`.
    pub days: Vec<Day>,
}
impl Forecast {
    /// Las próximas 12 horas completas a partir de `now` (UTC). Avanza sola aunque no haya datos nuevos.
    pub fn next_hours(&self, now: i64) -> &[Hour] {
        let from = self.hours.partition_point(|h| h.time <= now);
        &self.hours[from..self.hours.len().min(from + 12)]
    }
    /// El día en curso en la ciudad, con su máxima y mínima.
    pub fn today(&self, now: i64) -> Option<&Day> {
        let d = self.local(now).date;
        self.days.iter().find(|x| x.date == d)
    }
    /// Los 5 días siguientes a hoy (fecha de la ciudad).
    pub fn next_days(&self, now: i64) -> &[Day] {
        let d = self.local(now).date;
        let from = self.days.partition_point(|x| x.date <= d);
        &self.days[from..self.days.len().min(from + 5)]
    }
    /// Fecha y hora en la ciudad.
    pub fn local(&self, unix: i64) -> LocalTime {
        LocalTime::new(unix.saturating_add(self.utc_offset as i64))
    }
    /// Datos de hace más de 90 minutos: conviene mostrarlos atenuados.
    pub fn is_stale(&self, now: i64) -> bool {
        now.saturating_sub(self.observed_at) > 90 * 60
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}
impl Date {
    /// Días desde 1970-01-01 a fecha civil (algoritmo de Howard Hinnant).
    pub(crate) fn from_days(days: i64) -> Self {
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        Self { year: (yoe + era * 400 + i64::from(month <= 2)) as i32, month: month as u8, day: (doy - (153 * mp + 2) / 5 + 1) as u8 }
    }
    fn weekday_index(self) -> usize {
        // Sakamoto: 0 = domingo.
        const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
        let m = self.month.clamp(1, 12);
        let y = self.year - i32::from(m < 3);
        (y + y / 4 - y / 100 + y / 400 + T[m as usize - 1] + self.day as i32).rem_euclid(7) as usize
    }
    pub fn weekday(self) -> &'static str {
        ["domingo", "lunes", "martes", "miércoles", "jueves", "viernes", "sábado"][self.weekday_index()]
    }
    pub fn weekday_short(self) -> &'static str {
        ["dom", "lun", "mar", "mié", "jue", "vie", "sáb"][self.weekday_index()]
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    pub date: Date,
    pub hour: u8,
    pub minute: u8,
}
impl LocalTime {
    pub(crate) fn new(local_secs: i64) -> Self {
        let s = local_secs.rem_euclid(86_400);
        Self { date: Date::from_days(local_secs.div_euclid(86_400)), hour: (s / 3600) as u8, minute: (s / 60 % 60) as u8 }
    }
    /// "14:00" o "2:00 p. m.".
    pub fn clock(&self, h24: bool) -> String {
        if h24 {
            return format!("{:02}:{:02}", self.hour, self.minute);
        }
        let half = if self.hour < 12 { "a. m." } else { "p. m." };
        format!("{}:{:02} {half}", (self.hour + 11) % 12 + 1, self.minute)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeatherError {
    /// "Sin internet" está activado: no se intentó conectar.
    Offline,
    InvalidQuery,
    NoConnection,
    Timeout,
    /// Falló la conexión segura (certificado o TLS). No se envía nada sin cifrar.
    NotSecure,
    RateLimited,
    Server(u16),
    BadResponse,
}
impl WeatherError {
    pub fn message(self) -> &'static str {
        match self {
            WeatherError::Offline => "Activaste \"Sin internet\"",
            WeatherError::InvalidQuery => "Escribe al menos 2 letras de la ciudad",
            WeatherError::NoConnection => "Sin conexión con el servicio del clima",
            WeatherError::Timeout => "El servicio del clima tardó demasiado",
            WeatherError::NotSecure => "No se pudo establecer una conexión segura",
            WeatherError::RateLimited => "El servicio del clima pide esperar un poco",
            WeatherError::Server(_) => "El servicio del clima no está disponible",
            WeatherError::BadResponse => "El servicio del clima respondió algo inesperado",
        }
    }
}
impl std::fmt::Display for WeatherError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}
impl std::error::Error for WeatherError {}

#[derive(Clone, Debug)]
pub enum WeatherEvent {
    /// Datos nuevos; no se repite si no cambió nada.
    Updated(std::sync::Arc<Forecast>),
    /// No se pudo actualizar; se reintenta solo. Se avisa al empezar y si cambia el tipo de fallo.
    Failed(WeatherError),
    /// Respuesta a `search_city`; lista vacía = no se encontró.
    Search { id: u64, result: Result<Vec<Place>, WeatherError> },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unidades() {
        assert_eq!(Units::Celsius.short(-0.4), "0°");
        assert_eq!(Units::Fahrenheit.short(-40.0), "-40°");
        assert_eq!(Units::Fahrenheit.long(21.0), "70 °F");
        assert_eq!(Units::Celsius.long(20.6), "21 °C");
        assert_eq!(Units::Fahrenheit.wind(100.0), "62 mph");
        assert_eq!(Units::Celsius.wind(3.1), "3 km/h");
    }
    #[test]
    fn fechas_y_horas() {
        let d = |y, m, d| Date { year: y, month: m, day: d };
        assert_eq!(Date::from_days(0), d(1970, 1, 1));
        assert_eq!(Date::from_days(-1), d(1969, 12, 31));
        assert_eq!(Date::from_days(19_782), d(2024, 2, 29));
        assert_eq!(d(1970, 1, 1).weekday(), "jueves");
        assert_eq!(d(2024, 2, 29).weekday(), "jueves");
        assert_eq!(d(2026, 12, 29).weekday_short(), "mar");
        for i in 0..800 {
            assert_eq!(Date::from_days(i).weekday_index() as i64, (i + 4) % 7);
        }
        let t = |h, m| LocalTime { date: d(2026, 1, 1), hour: h, minute: m };
        assert_eq!(t(0, 5).clock(false), "12:05 a. m.");
        assert_eq!(t(12, 0).clock(false), "12:00 p. m.");
        assert_eq!(t(23, 59).clock(false), "11:59 p. m.");
        assert_eq!(t(7, 0).clock(true), "07:00");
    }
    #[test]
    fn cielo() {
        assert_eq!(Condition::from_wmo(0).text(true), "Soleado");
        assert_eq!(Condition::from_wmo(0).text(false), "Despejado");
        assert_eq!(Condition::from_wmo(1234), Condition::Unknown);
        assert_eq!(Condition::from_wmo(-1), Condition::Unknown);
        for c in [0, 1, 2, 3, 45, 48, 51, 53, 55, 56, 57, 61, 63, 65, 66, 67, 71, 73, 75, 77, 80, 81, 82, 85, 86, 95, 96, 99] {
            assert_ne!(Condition::from_wmo(c), Condition::Unknown, "{c}");
        }
    }
    #[test]
    fn etiqueta() {
        let p = |r: &str, c: &str| Place { name: "Tokio".into(), region: r.into(), country: c.into(), lat: 0.0, lon: 0.0 }.label();
        assert_eq!(p("Tokio", "Japón"), "Tokio, Japón");
        assert_eq!(p("", ""), "Tokio");
        assert_eq!(p("Kanto", "Japón"), "Tokio, Kanto, Japón");
    }
}
