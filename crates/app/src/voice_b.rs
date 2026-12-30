//! Órdenes de voz: qué se puede decir y qué hace cada cosa. Lista cerrada y sin nada destructivo: ni borrar, ni cerrar
//! programas, ni apagar. Nada de esto pide confirmación, así que nada de esto debe necesitarla.
use crate::views::{home::app_name, View, SECTIONS};
use islet_core::Config;
use islet_online::voice::{open_program, suggestions, Command};
use islet_watch::App;
use std::path::PathBuf;

/// Lo que se entendió, ya resuelto.
#[derive(Clone, Debug, PartialEq)]
pub enum Say {
    Pause,
    Play,
    Next,
    Previous,
    /// Puntos de volumen.
    Volume(f32),
    Mute,
    Shot,
    Timer(u32),
    See(View),
    Open,
    Close,
    Run(String, Launch),
}
#[derive(Clone, Debug, PartialEq)]
pub enum Launch {
    /// Favorito de Inicio.
    File(PathBuf),
    /// Del menú Inicio, por su identificador.
    App(String),
}

/// Programas que se pueden abrir por su nombre: los favoritos de Inicio y los del buscador de la barra de comandos.
/// Con un nombre repetido gana el favorito.
pub fn programs(c: &Config, apps: &[App]) -> Vec<(String, Launch)> {
    let own = c.favorites.iter().map(|p| (app_name(p), Launch::File(p.clone())));
    own.chain(apps.iter().filter(|a| harmless(a)).map(|a| (a.name.clone(), Launch::App(a.id.clone())))).collect()
}
/// Un acceso directo a un guion o a una consola con argumentos puede hacer cualquier cosa («Apagar», «Limpiar»): esos
/// solo se abren a mano.
fn harmless(a: &App) -> bool {
    let target = a.target.to_lowercase();
    let name = target.rsplit('\\').next().unwrap_or_default();
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    let host = ["cmd", "powershell", "pwsh", "wscript", "cscript", "mshta", "rundll32", "schtasks", "msiexec", "wsl", "conhost", "wt"].contains(&stem);
    stem != "shutdown" && !["bat", "cmd", "ps1", "vbs", "js", "reg"].contains(&ext) && !(host && !a.arguments.trim().is_empty())
}

const VIEW: &str = "ver:";
const PROGRAM: &str = "programa:";
const APP: &str = "app:";

pub fn commands(c: &Config, apps: &[App]) -> Vec<Command> {
    let mut v = suggestions();
    v.extend(SECTIONS.iter().filter(|v| !matches!(v, View::Web | View::Weather)).chain([&View::Settings]).map(|v| {
        let p = v.page();
        let name = p.label;
        Command::new(&format!("{VIEW}{}", p.slug), &[&format!("abre {name}"), &format!("ver {name}"), &format!("muestra {name}")])
    }));
    // Al final: si un programa se llama como una sección, gana la sección, que no abre nada fuera de Islet.
    v.extend(programs(c, apps).into_iter().map(|(name, p)| open_program(&key(&p), &name)));
    v
}

fn key(l: &Launch) -> String {
    match l {
        Launch::File(p) => format!("{PROGRAM}{}", p.display()),
        Launch::App(id) => format!("{APP}{id}"),
    }
}

pub fn meaning(id: &str, number: Option<u32>, c: &Config, apps: &[App]) -> Option<Say> {
    Some(match id {
        "pausa" => Say::Pause,
        "continuar" => Say::Play,
        "siguiente" => Say::Next,
        "anterior" => Say::Previous,
        "subir-volumen" => Say::Volume(10.0),
        "bajar-volumen" => Say::Volume(-10.0),
        "silenciar" => Say::Mute,
        "captura" => Say::Shot,
        "temporizador" => Say::Timer(number.filter(|n| *n > 0)?),
        "clima" => Say::See(View::Weather),
        "abrir-isla" => Say::Open,
        "cerrar-isla" => Say::Close,
        _ => {
            if let Some(slug) = id.strip_prefix(VIEW) {
                return View::all().find(|v| v.page().slug == slug).map(Say::See);
            }
            // Se busca otra vez en la lista: solo se abre algo que siga en ella.
            let (name, p) = programs(c, apps).into_iter().find(|(_, p)| key(p) == id)?;
            Say::Run(name, p)
        }
    })
}
impl Say {
    /// Lo que se enseña al entenderlo.
    pub fn text(&self) -> String {
        match self {
            Say::Pause => "Pausa".into(),
            Say::Play => "Reproducir".into(),
            Say::Next => "Siguiente".into(),
            Say::Previous => "Anterior".into(),
            Say::Volume(v) => if *v > 0.0 { "Más volumen" } else { "Menos volumen" }.into(),
            Say::Mute => "En silencio".into(),
            Say::Shot => "Captura".into(),
            Say::Timer(1) => "Temporizador de 1 minuto".into(),
            Say::Timer(n) => format!("Temporizador de {n} minutos"),
            Say::See(v) => v.page().label.into(),
            Say::Open => "Abrir la isla".into(),
            Say::Close => "Cerrar la isla".into(),
            Say::Run(name, _) => format!("Abriendo {name}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn todo_lo_que_se_puede_decir_tiene_quien_lo_haga() {
        let c = Config { favorites: vec![r"C:\Apps\Editor.exe".into(), r"C:\Apps\Música.lnk".into()], ..Default::default() };
        let app = |id: &str, name: &str, target: &str, args: &str| App::new(id.into(), name.into(), target.into(), args.into());
        let apps = [app("Tienda!App", "Calculadora", "", ""), app("ed", "Editor", r"C:\Apps\Editor.exe", ""), app("web", "Correo", r"C:\Apps\chrome_proxy.exe", "--app-id=abc")];
        let all = commands(&c, &apps);
        for q in &all {
            assert!(meaning(&q.id, Some(5), &c, &apps).is_some_and(|s| !s.text().is_empty()), "{}", q.id);
        }
        assert_eq!(meaning("ver:musica", None, &c, &apps), Some(Say::See(View::Media)));
        assert_eq!(meaning(r"programa:C:\Apps\Editor.exe", None, &c, &apps), Some(Say::Run("Editor".into(), Launch::File(r"C:\Apps\Editor.exe".into()))));
        assert_eq!(meaning("app:Tienda!App", None, &c, &apps), Some(Say::Run("Calculadora".into(), Launch::App("Tienda!App".into()))));
        // Un favorito va antes que el mismo programa del menú Inicio.
        assert_eq!(all.iter().find(|q| q.phrases.iter().any(|p| p == "abre Editor")).unwrap().id, r"programa:C:\Apps\Editor.exe");
        // Lo que ya no está en la lista, o nunca estuvo, no se abre.
        assert_eq!(meaning(r"programa:C:\Windows\System32\shutdown.exe", None, &c, &apps), None);
        assert_eq!(meaning("app:Tienda!App", None, &c, &[]), None);
        assert_eq!((meaning("temporizador", None, &c, &[]), meaning("temporizador", Some(0), &c, &[]), meaning("borrar", None, &c, &[])), (None, None, None));
        // «Abre Música» es la sección, aunque haya un programa con ese nombre.
        let first = all.iter().find(|q| q.phrases.iter().any(|p| p == "abre Música")).unwrap();
        assert_eq!(first.id, "ver:musica");
    }
    #[test]
    fn por_voz_no_se_abren_guiones() {
        let app = |target: &str, args: &str| App::new("x".into(), "x".into(), target.into(), args.into());
        for (target, args) in [(r"C:\Windows\System32\shutdown.exe", "/s /t 0"), (r"C:\Windows\System32\cmd.exe", "/c del *"), (r"D:\Limpiar.BAT", ""), (r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe", "-File x.ps1")] {
            assert!(!harmless(&app(target, args)), "{target}");
        }
        for (target, args) in [("", ""), (r"C:\Windows\System32\cmd.exe", ""), (r"C:\Apps\Update.exe", "--processStart Discord.exe")] {
            assert!(harmless(&app(target, args)), "{target}");
        }
    }
}
