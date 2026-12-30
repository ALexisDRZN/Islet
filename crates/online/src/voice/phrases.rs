//! De las órdenes a la lista cerrada de frases que se le da al reconocedor.

/// Hasta dónde llega `{n}`.
pub const MAX_NUMBER: u32 = 120;
/// Con más, el reconocedor tarda y confunde.
const MAX_PHRASES: usize = 4000;

/// Lo que se puede decir para una orden. `{n}` acepta un número: "temporizador de {n} minutos".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    /// Lo que vuelve en `VoiceEvent::Heard`.
    pub id: String,
    pub phrases: Vec<String>,
}
impl Command {
    pub fn new(id: &str, phrases: &[&str]) -> Self {
        Self { id: id.into(), phrases: phrases.iter().map(|p| p.to_string()).collect() }
    }
}
pub fn open_program(id: &str, name: &str) -> Command {
    Command { id: id.into(), phrases: ["abre", "abrir"].map(|v| format!("{v} {name}")).into() }
}
/// Órdenes para lo que la isla ya sabe hacer, comprobadas con el reconocedor de Windows.
pub fn suggestions() -> Vec<Command> {
    vec![
        Command::new("pausa", &["pausa", "pausar la música", "detén la música"]),
        Command::new("continuar", &["continúa", "reproducir música", "pon música"]),
        Command::new("siguiente", &["siguiente", "siguiente canción", "la que sigue"]),
        Command::new("anterior", &["anterior", "canción anterior"]),
        Command::new("subir-volumen", &["sube el volumen", "más volumen"]),
        Command::new("bajar-volumen", &["baja el volumen", "menos volumen"]),
        Command::new("silenciar", &["silenciar", "quita el sonido"]),
        Command::new("captura", &["captura", "toma una captura", "captura de pantalla"]),
        Command::new("temporizador", &["temporizador de {n} minutos", "avísame en {n} minutos", "pon {n} minutos"]),
        Command::new("clima", &["clima", "cómo está el clima"]),
        Command::new("abrir-isla", &["abre la isla"]),
        Command::new("cerrar-isla", &["cierra la isla"]),
    ]
}

#[derive(Clone, Debug, PartialEq)]
pub struct Phrase {
    pub id: String,
    pub text: String,
    pub number: Option<u32>,
}
pub fn expand(commands: &[Command]) -> Vec<Phrase> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for c in commands {
        for p in &c.phrases {
            let all: Vec<(Option<u32>, String)> = match p.split_once("{n}") {
                Some((a, b)) => (1..=MAX_NUMBER).map(|n| (Some(n), number(a, n, b))).collect(),
                None => vec![(None, p.clone())],
            };
            for (number, text) in all {
                // Solo palabras: los signos de un nombre de programa ("Paint.NET") no se pronuncian.
                let text = text.chars().map(|c| if c.is_alphanumeric() || c == '\'' { c } else { ' ' }).collect::<String>();
                let text = text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
                // Una frase repetida sería ambigua: se queda la primera.
                if !text.is_empty() && text.len() < 200 && out.len() < MAX_PHRASES && seen.insert(text.clone()) {
                    out.push(Phrase { id: c.id.clone(), text, number });
                }
            }
        }
    }
    out
}
/// "de {1} minutos" -> "de un minuto"; "{21} horas" -> "veintiuna horas".
fn number(before: &str, n: u32, after: &str) -> String {
    let after = after.trim_start();
    let noun = after.split(' ').next().unwrap_or_default();
    let feminine = noun.ends_with('a') || noun.ends_with("as");
    let rest = match noun.strip_suffix('s') {
        Some(one) if n == 1 => format!("{one}{}", &after[noun.len()..]),
        _ => after.to_owned(),
    };
    format!("{} {} {rest}", before.trim_end(), words(n, feminine))
}
fn words(n: u32, feminine: bool) -> String {
    const LOW: [&str; 30] = [
        "cero", "un", "dos", "tres", "cuatro", "cinco", "seis", "siete", "ocho", "nueve", "diez", "once", "doce", "trece", "catorce", "quince", "dieciséis", "diecisiete", "dieciocho", "diecinueve", "veinte",
        "veintiún", "veintidós", "veintitrés", "veinticuatro", "veinticinco", "veintiséis", "veintisiete", "veintiocho", "veintinueve",
    ];
    const TENS: [&str; 10] = ["", "", "", "treinta", "cuarenta", "cincuenta", "sesenta", "setenta", "ochenta", "noventa"];
    match n {
        1 if feminine => "una".into(),
        21 if feminine => "veintiuna".into(),
        0..=29 => LOW[n as usize].into(),
        30..=99 if n % 10 == 0 => TENS[n as usize / 10].into(),
        30..=99 => format!("{} y {}", TENS[n as usize / 10], words(n % 10, feminine)),
        100 => "cien".into(),
        _ => format!("ciento {}", words(n % 100, feminine)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numeros() {
        for (n, f, w) in [(1, false, "un"), (1, true, "una"), (16, false, "dieciséis"), (21, false, "veintiún"), (30, false, "treinta"), (45, false, "cuarenta y cinco"), (31, true, "treinta y una"), (100, false, "cien"), (101, false, "ciento un"), (120, false, "ciento veinte")] {
            assert_eq!(words(n, f), w);
        }
        let all: std::collections::HashSet<_> = (1..=MAX_NUMBER).map(|n| words(n, false)).collect();
        assert_eq!(all.len(), MAX_NUMBER as usize);
    }
    #[test]
    fn frases() {
        let p = expand(&[Command::new("t", &["temporizador de {n} minutos"]), Command::new("h", &["en {n} horas"]), Command::new("x", &["¡Pausa!", "pausa"]), Command::new("y", &["pausa"]), open_program("p", "Paint.NET")]);
        let text = |n: usize| (p[n].text.as_str(), p[n].number);
        assert_eq!((text(0), text(4)), (("temporizador de un minuto", Some(1)), ("temporizador de cinco minutos", Some(5))));
        assert_eq!(text(120), ("en una hora", Some(1)));
        assert_eq!(p[240..].iter().map(|p| (p.id.as_str(), p.text.as_str())).collect::<Vec<_>>(), [("x", "pausa"), ("p", "abre paint net"), ("p", "abrir paint net")]);
        assert!(expand(&[]).is_empty());
    }
}
