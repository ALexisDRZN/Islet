//! Barra de comandos: de lo que se escribe a una lista ordenada de respuestas. Lógica pura: no abre ni ejecuta nada.
use crate::calc::{self, Decimal};
use crate::launcher::{App, Usage};
use crate::search::Key;
use crate::units;

/// Una orden de la isla. La interfaz las aporta y las cumple.
#[derive(Clone, Debug, PartialEq)]
pub struct Command { pub id: String, pub title: String, keys: Vec<Key> }
impl Command {
    /// `words`: otras formas de pedirla ("foto", "pantallazo").
    pub fn new(id: &str, title: &str, words: &[&str]) -> Self {
        Self { id: id.into(), title: title.into(), keys: std::iter::once(title).chain(words.iter().copied()).map(Key::new).collect() }
    }
}

pub struct Context<'a> {
    pub apps: &'a [App],
    pub usage: &'a Usage,
    pub commands: &'a [Command],
    /// Ofrecer buscar en la web y abrir direcciones. Con "Sin internet", `false`.
    pub web: bool,
    pub decimal: Decimal,
    /// Segundos desde 1970.
    pub now: u64,
    pub limit: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// Abrir con `Launcher::open(id)`; su icono, con `Launcher::icon(id)`.
    App { id: String },
    Command { id: String },
    /// Una cuenta o conversión: `copy` es lo que va al portapapeles.
    Value { copy: String },
    /// Pasar tal cual al campo del navegador, que ya decide entre dirección y búsqueda.
    Web { text: String, link: bool },
    /// Orden para la terminal. **Dibujarla distinta** y ejecutarla solo con Intro o clic.
    Shell(ShellCommand),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Answer { pub title: String, pub detail: String, pub kind: Kind }

/// Orden que el usuario escribió con `>`. Solo `query` puede crear una, así que ninguna otra parte llega a la terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellCommand(String);
impl ShellCommand {
    pub fn text(&self) -> &str { &self.0 }
    fn arguments(&self, mode: &str) -> String { format!("/d /s {mode} \"{}\"", self.0) }
    /// La abre en una ventana de `cmd` visible, con los permisos normales del usuario, que se queda abierta para ver el resultado.
    pub fn run(&self) -> Result<(), &'static str> {
        use std::os::windows::process::CommandExt;
        let mut run = std::process::Command::new(cmd());
        if let Some(home) = std::env::var_os("USERPROFILE") { run.current_dir(home); }
        run.raw_arg(self.arguments("/k")).creation_flags(windows::Win32::System::Threading::CREATE_NEW_CONSOLE.0);
        run.spawn().map(|_| ()).map_err(|_| "No se pudo abrir la terminal")
    }
}
/// Con ruta completa: un "cmd.exe" plantado en otra carpeta no debe ganar.
fn cmd() -> std::path::PathBuf {
    std::path::Path::new(&std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join(r"System32\cmd.exe")
}

/// Respuestas para `text`, la mejor primero. Vacío: lo más usado y las primeras órdenes.
///
/// Los recordatorios y temporizadores los entiende `app` (`parse.rs`), que pone el suyo delante de esta lista.
pub fn query(text: &str, ctx: &Context) -> Vec<Answer> {
    let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(500).collect();
    let text = text.trim();
    if let Some(command) = text.strip_prefix('>') {
        let command = command.trim();
        if command.is_empty() { return Vec::new(); }
        return vec![Answer { title: command.into(), detail: "Ejecutar en la terminal".into(), kind: Kind::Shell(ShellCommand(command.into())) }];
    }
    let mut list = Vec::new();
    if text.is_empty() {
        let mut used: Vec<(f32, &App)> = ctx.apps.iter().map(|a| (ctx.usage.weight(&a.id, ctx.now), a)).filter(|a| a.0 > 0.0).collect();
        used.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
        list.extend(used.into_iter().take(ctx.limit.div_ceil(2)).map(|(_, a)| app(a)));
        list.extend(ctx.commands.iter().map(command));
        list.truncate(ctx.limit);
        return list;
    }

    if let Some(c) = units::convert(text, ctx.decimal) {
        let value = units::round(c.value);
        list.push(Answer {
            title: format!("{} {}", calc::show(value, ctx.decimal), c.unit),
            detail: format!("{} {}", calc::show(c.from, ctx.decimal), c.from_unit),
            kind: Kind::Value { copy: calc::copy(value, ctx.decimal) },
        });
    } else if let Some(v) = calc::calculate(text, ctx.decimal) {
        list.push(Answer { title: calc::show(v, ctx.decimal), detail: format!("{} =", text.trim_matches(['=', ' '])), kind: Kind::Value { copy: calc::copy(v, ctx.decimal) } });
    }
    // Una dirección escrita entera es una intención clara: va antes que los parecidos.
    let link = ctx.web && is_link(text);
    let web = || Answer { title: if link { format!("Abrir {text}") } else { format!("Buscar «{text}»") }, detail: "En la web".into(), kind: Kind::Web { text: text.into(), link } };
    if link { list.push(web()); }

    let key = Key::new(text);
    if !key.is_empty() {
        let mut found: Vec<(f32, Answer)> = ctx.apps.iter().filter_map(|a| {
            let score = a.score(&key);
            // Lo que se usa a diario sube hasta 15 puntos: gana a otro parecido, no a uno que es claramente mejor.
            (score > 0.0).then(|| (score + 15.0 * (1.0 - (-ctx.usage.weight(&a.id, ctx.now) / 3.0).exp()), app(a)))
        }).collect();
        found.extend(ctx.commands.iter().filter_map(|c| {
            let score = c.keys.iter().map(|k| k.score(&key)).fold(0.0, f32::max);
            (score > 0.0).then(|| (score, command(c)))
        }));
        found.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.title.len().cmp(&b.1.title.len())).then_with(|| a.1.title.cmp(&b.1.title)));
        list.extend(found.into_iter().map(|f| f.1));
    }
    let search = ctx.web && !link;
    list.truncate(ctx.limit.saturating_sub(usize::from(search)));
    if search { list.push(web()); }
    list
}
fn app(a: &App) -> Answer { Answer { title: a.name.clone(), detail: "Programa".into(), kind: Kind::App { id: a.id.clone() } } }
fn command(c: &Command) -> Answer { Answer { title: c.title.clone(), detail: "Islet".into(), kind: Kind::Command { id: c.id.clone() } } }

/// Solo para elegir el texto y el orden; quien decide de verdad qué se abre es el navegador.
fn is_link(text: &str) -> bool {
    if text.contains(char::is_whitespace) || text.contains(['@', '\\']) { return false; }
    let rest = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://"));
    let host = rest.unwrap_or(text).split(['/', '?', '#']).next().unwrap_or("");
    let host = host.split_once(':').map_or(host, |h| h.0);
    if rest.is_some() { return !host.is_empty(); }
    let labels: Vec<&str> = host.split('.').collect();
    let last = labels.last().copied().unwrap_or("");
    // "informe.pdf" y "node.js" son archivos y nombres, no sitios.
    const FILES: [&str; 20] = ["exe", "txt", "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "jpg", "png", "gif", "mp3", "mp4", "zip", "rar", "js", "json", "html", "dll"];
    labels.len() >= 2 && last.len() >= 2 && last.chars().all(char::is_alphabetic) && !FILES.contains(&last.to_lowercase().as_str())
        && labels.iter().all(|l| !l.is_empty() && !l.starts_with('-') && !l.ends_with('-') && l.chars().all(|c| c.is_alphanumeric() || c == '-'))
}

#[cfg(test)]
mod tests {
    use super::*;
    const DAY: u64 = 86_400;
    const NOW: u64 = 1_800_000_000;

    struct World { apps: Vec<App>, usage: Usage, commands: Vec<Command>, web: bool }
    impl World {
        fn new() -> Self {
            let app = |id: &str, name: &str, target: &str| App::new(id.into(), name.into(), target.into(), String::new());
            Self {
                apps: vec![
                    app("chrome", "Google Chrome", r"C:\g\chrome.exe"), app("vs", "Visual Studio Code", r"C:\v\Code.exe"), app("word", "Word", r"C:\o\WINWORD.EXE"), app("wordpad", "WordPad", ""),
                    app("calc!App", "Calculadora", ""), app("notas", "Bloc de notas", r"C:\n\notepad.exe"), app("cam!App", "Cámara", ""), app("cap", "CapCut", ""),
                ],
                usage: Usage::default(),
                commands: vec![Command::new("captura", "Capturar una región", &["foto", "pantallazo", "recorte"]), Command::new("ajustes", "Ajustes", &["configuración", "opciones"]), Command::new("notas", "Notas", &[])],
                web: true,
            }
        }
        fn ask(&self, text: &str) -> Vec<Answer> {
            query(text, &Context { apps: &self.apps, usage: &self.usage, commands: &self.commands, web: self.web, decimal: Decimal::Dot, now: NOW, limit: 6 })
        }
        fn first(&self, text: &str) -> String {
            match self.ask(text).into_iter().next().map(|a| a.kind) {
                Some(Kind::App { id }) => id,
                Some(Kind::Command { id }) => format!("orden {id}"),
                Some(Kind::Value { copy }) => format!("= {copy}"),
                Some(Kind::Web { text, link }) => format!("{} {text}", if link { "abrir" } else { "buscar" }),
                Some(Kind::Shell(c)) => format!("> {}", c.text()),
                None => String::new(),
            }
        }
    }

    #[test]
    fn la_primera_respuesta_es_la_esperada() {
        let w = World::new();
        for (text, first) in [
            ("chrome", "chrome"), ("chorme", "chrome"), ("vsc", "vs"), ("code", "vs"), ("winword", "word"), ("wor", "word"), ("camara", "cam!App"), ("CÁMARA", "cam!App"), ("notepad", "notas"),
            ("pantallazo", "orden captura"), ("region", "orden captura"), ("configuracion", "orden ajustes"), ("notas", "orden notas"),
            ("2+2*3", "= 8"), ("1,200 * 3", "= 3600"), ("10 km a mi", "= 6.2137"), ("15% de 200", "= 30"),
            ("receta de pan", "buscar receta de pan"), ("wikipedia.org", "abrir wikipedia.org"), ("https://a.b/c?d=1", "abrir https://a.b/c?d=1"), ("node.js", "buscar node.js"), ("!!!", "buscar !!!"),
        ] { assert_eq!(w.first(text), first, "{text}"); }
    }
    #[test]
    fn la_terminal_solo_con_prefijo_y_sola() {
        let w = World::new();
        let list = w.ask("  > ping  localhost & echo hola ");
        assert_eq!(list.len(), 1);
        assert!(matches!(&list[0].kind, Kind::Shell(c) if c.text() == "ping  localhost & echo hola"));
        assert!(w.ask(">").is_empty() && w.ask(" >  ").is_empty());
        for text in ["cmd /c del x", "format c:", "2 > 1", "ping localhost", "\"> dir\"", "\n>dir\ndel x"] {
            let shell = w.ask(text).iter().filter(|a| matches!(a.kind, Kind::Shell(_))).count();
            assert_eq!(shell, usize::from(text.trim().starts_with('>')), "{text}");
        }
        assert_eq!(w.first("> a\r\nb"), "> a  b", "un pegado con renglones no cuela una segunda orden");
    }
    #[test]
    fn la_terminal_recibe_la_orden_completa() {
        use std::os::windows::process::CommandExt;
        let c = ShellCommand(r#"echo "a b" & echo c^&d"#.into());
        let out = std::process::Command::new(cmd()).raw_arg(c.arguments("/c")).creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).lines().map(str::trim).collect::<Vec<_>>(), ["\"a b\"", "c&d"]);
    }
    #[test]
    fn el_uso_reordena_sin_mandar_del_todo() {
        let mut w = World::new();
        assert_eq!(w.first("ca"), "cap", "el más corto, sin historial");
        for _ in 0..5 { w.usage.bump("calc!App", NOW - DAY); }
        assert_eq!(w.first("ca"), "calc!App");
        for _ in 0..50 { w.usage.bump("wordpad", NOW); }
        assert_eq!(w.first("wo"), "wordpad");
        for _ in 0..50 { w.usage.bump("vs", NOW); }
        assert_eq!(w.first("chrome"), "chrome");
        // Hace medio año ya no pesa.
        let mut w = World::new();
        for _ in 0..5 { w.usage.bump("calc!App", NOW - 200 * DAY); }
        assert_eq!(w.first("ca"), "cap");
    }
    #[test]
    fn vacio_ofrece_lo_usado_y_ordenes() {
        let mut w = World::new();
        assert_eq!(w.ask("  ").len(), 3);
        w.usage.bump("word", NOW);
        w.usage.bump("chrome", NOW - DAY);
        w.usage.bump("borrado", NOW);
        assert_eq!(w.ask("").iter().map(|a| a.title.as_str()).collect::<Vec<_>>(), ["Word", "Google Chrome", "Capturar una región", "Ajustes", "Notas"]);
    }
    #[test]
    fn respeta_limite_y_sin_internet() {
        let mut w = World::new();
        let list = w.ask("a");
        assert!(list.len() <= 6 && matches!(list.last().unwrap().kind, Kind::Web { link: false, .. }), "buscar siempre cabe");
        w.web = false;
        for text in ["a", "wikipedia.org", "nada que ver"] { assert!(!w.ask(text).iter().any(|a| matches!(a.kind, Kind::Web { .. })), "{text}"); }
    }
    #[test]
    fn enlaces() {
        for s in ["a.com", "www.unam.mx/a?b", "ñandú.com.ar", "http://localhost:3000", "example.com:8080/x"] { assert!(is_link(s), "{s}"); }
        for s in ["a", "a b.com", "3.14", "1.2.3.4a", "informe.PDF", "yo@a.com", r"C:\a.com", "a..com", ".com", "-a.com", "https://", "fin.", "etc.y"] { assert!(!is_link(s), "{s}"); }
    }
    #[test]
    fn cualquier_texto_sin_panico() {
        let w = World::new();
        for s in ["\0", "😀😀", "ﷺ", "e\u{301}", "(((((", "%%%", "%", ".", "a\u{202e}b", &"x ".repeat(5000), &">".repeat(900)] { w.ask(s); }
    }
}
