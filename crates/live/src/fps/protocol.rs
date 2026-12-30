//! Mensajes del ayudante a Islet y argumentos con los que se lanza. Un mensaje de la tubería es un `Message`.
use super::count::Rate;

pub const MAX_RATES: usize = 32;
const HEADER: usize = 8;
const RECORD: usize = 16;
pub const MAX_BYTES: usize = HEADER + MAX_RATES * RECORD;
const MAGIC: [u8; 4] = *b"ISFP";
const VERSION: u8 = 1;
const RATES: u8 = 0;
const ERROR: u8 = 1;

#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    /// Vacío también sirve: dice que el ayudante sigue vivo.
    Rates(Vec<Rate>),
    /// Código de error de Windows.
    Error(u32),
}

impl Message {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(MAX_BYTES);
        out.extend(MAGIC);
        match self {
            Message::Rates(rates) => {
                let rates = &rates[..rates.len().min(MAX_RATES)];
                out.extend([VERSION, RATES, rates.len() as u8, 0]);
                for r in rates {
                    out.extend(r.pid.to_le_bytes());
                    for v in [r.fps, r.frame_ms, r.low_1.unwrap_or(0.0)] { out.extend(v.to_le_bytes()); }
                }
            }
            Message::Error(code) => {
                out.extend([VERSION, ERROR, 0, 0]);
                out.extend(code.to_le_bytes());
            }
        }
        out
    }
    /// None si no es exactamente un mensaje válido.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let (header, body) = bytes.split_at_checked(HEADER)?;
        if header[..4] != MAGIC || header[4] != VERSION || header[7] != 0 { return None; }
        let word = |b: &[u8], i: usize| [b[i], b[i + 1], b[i + 2], b[i + 3]];
        match (header[5], header[6] as usize) {
            (RATES, count) if count <= MAX_RATES && body.len() == count * RECORD => body.as_chunks::<RECORD>().0.iter().map(|b| {
                let (fps, frame_ms, low) = (f32::from_le_bytes(word(b, 4)), f32::from_le_bytes(word(b, 8)), f32::from_le_bytes(word(b, 12)));
                let sane = |v: f32| v.is_finite() && v > 0.0;
                if !sane(fps) || !sane(frame_ms) || !(low == 0.0 || sane(low)) { return None; }
                Some(Rate { pid: u32::from_le_bytes(word(b, 0)), fps, frame_ms, low_1: (low > 0.0).then_some(low) })
            }).collect::<Option<Vec<_>>>().map(Message::Rates),
            (ERROR, 0) if body.len() == 4 => Some(Message::Error(u32::from_le_bytes(word(body, 0)))),
            _ => None,
        }
    }
}

/// Con qué tubería hablar y qué proceso debe estar del otro lado.
#[derive(Clone, Debug, PartialEq)]
pub struct Target { pub token: String, pub parent: u32 }

impl Target {
    pub fn parse(args: &[String]) -> Option<Self> {
        let [token, parent] = args else { return None };
        // Solo la parte aleatoria: el ayudante arma la ruta, así nadie lo manda a otro archivo.
        if token.len() != 32 || !token.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) { return None; }
        Some(Self { token: token.clone(), parent: parent.parse().ok().filter(|p| *p != 0)? })
    }
    pub fn pipe(&self) -> String { format!(r"\\.\pipe\islet-fps-{}", self.token) }
    pub fn args(&self) -> String { format!("{} {} {}", super::HELPER_ARG, self.token, self.parent) }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rate(pid: u32, low_1: Option<f32>) -> Rate { Rate { pid, fps: 60.0, frame_ms: 16.6, low_1 } }

    #[test]
    fn ida_y_vuelta() {
        for m in [Message::Rates(vec![]), Message::Rates(vec![rate(4, None), rate(5, Some(31.5))]), Message::Error(5)] {
            assert_eq!(Message::decode(&m.encode()), Some(m));
        }
        let many = Message::Rates((0..100).map(|i| rate(i, None)).collect()).encode();
        assert_eq!(many.len(), MAX_BYTES);
        assert!(Message::decode(&many).is_some());
    }
    #[test]
    fn rechaza_basura() {
        let good = Message::Rates(vec![rate(4, None)]).encode();
        for n in 0..good.len() { assert_eq!(Message::decode(&good[..n]), None); }
        let mut long = good.clone(); long.push(0);
        assert_eq!(Message::decode(&long), None);
        for i in 0..HEADER { let mut b = good.clone(); b[i] ^= 0x40; assert_eq!(Message::decode(&b), None, "byte {i}"); }
        for v in [f32::NAN, f32::INFINITY, -1.0, 0.0] {
            assert_eq!(Message::decode(&Message::Rates(vec![Rate { fps: v, ..rate(4, None) }]).encode()), None);
        }
    }
    #[test]
    fn valida_los_argumentos() {
        let token = "0123456789abcdef0123456789abcdef".to_string();
        let args = |a: &str, b: &str| [a.to_string(), b.to_string()];
        let t = Target::parse(&args(&token, "42")).unwrap();
        assert_eq!(t.args(), format!("--fps-helper {token} 42"));
        assert!(Target::parse(&args(&token, "0")).is_none());
        assert!(Target::parse(&args(&token, "x")).is_none());
        assert!(Target::parse(&args(r"..\..\..\0123456789abcdef01234567", "42")).is_none());
        assert!(Target::parse(&args(&token.to_uppercase(), "42")).is_none());
        assert!(Target::parse(&[token]).is_none());
    }
}
