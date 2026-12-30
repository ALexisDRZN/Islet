//! Temas propios: los del usuario (`temas.json`), los de estación, cuál se lleva puesto y el que se está editando.
//! No toca Windows: `window/style.rs` viste la isla con lo que diga `Looks::worn`.
use crate::theme::Palette;
use islet_core::{config::data_dir, files, Style, Wear};
use islet_look::{Blocked, Material, Picker, Rgb, Scene, Theme};
use islet_gfx::Color;
use serde_json::{json, Value};
use std::{io, path::PathBuf, sync::{Arc, OnceLock}};

/// Temas propios que caben en la galería.
pub const MOST: usize = 24;

/// Un tema con su paleta ya calculada.
#[derive(Clone, Debug)]
pub struct Own {
    pub id: u64,
    pub theme: Theme,
    pub palette: islet_look::Palette,
}
impl Own {
    fn new(id: u64, theme: Theme) -> Self {
        Self { id, palette: theme.palette(), theme }
    }
}
/// Los de estación, con el nombre que guarda `Wear::Season`.
pub fn seasons() -> &'static [(String, Own)] {
    static ALL: OnceLock<Vec<(String, Own)>> = OnceLock::new();
    ALL.get_or_init(|| {
        let key = |s: Scene| serde_json::to_value(s).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
        Theme::seasons().into_iter().enumerate().map(|(i, t)| (t.scene.map(key).unwrap_or_default(), Own::new(i as u64, t))).collect()
    })
}

/// Cuál de los dos colores mueve el selector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    Back,
    Accent,
}
/// Lo que se puede pedir desde la galería y el editor.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    /// Uno nuevo a partir del que se lleva puesto, y a editarlo.
    New,
    Edit(u64),
    Done,
    Part(Part),
    Scene(Option<Scene>),
    Material(Material),
    /// Como estaba al entrar al editor.
    Undo,
    /// La línea para compartir, al portapapeles; y de vuelta.
    Copy(u64),
    Paste,
    Remove(u64),
    /// Clic en el personaje.
    Poke,
}

/// Se está cambiando este.
#[derive(Clone, Debug)]
pub struct Draft {
    pub id: u64,
    pub part: Part,
    pub picker: Picker,
    before: Theme,
}

#[derive(Clone, Debug, Default)]
pub struct Looks {
    list: Vec<Arc<Own>>,
    pub draft: Option<Draft>,
    /// Por qué no se ve el vidrio elegido.
    pub blocked: Option<Blocked>,
    /// Qué salió mal al pegar un tema.
    pub refused: Option<&'static str>,
    /// None: no se pudo leer (o es una prueba) y no se debe guardar encima.
    path: Option<PathBuf>,
    /// El archivo está, pero no se pudo leer ni apartar.
    unread: bool,
    unsaved: bool,
    warned: bool,
}

/// Lo que se entendió, y si fue todo. Un tema dañado no se lleva a los demás.
fn parse(b: &[u8]) -> (Vec<Arc<Own>>, bool) {
    let Ok(v) = serde_json::from_slice::<Value>(b) else { return (Vec::new(), false) };
    let Some(all) = v.get("temas").and_then(Value::as_array) else { return (Vec::new(), false) };
    let (mut list, mut whole) = (Vec::<Arc<Own>>::new(), true);
    for v in all {
        let color = |k: &str| v.get(k).and_then(Value::as_str).and_then(Rgb::parse);
        let id = v.get("id").and_then(Value::as_u64).filter(|id| list.iter().all(|o| o.id != *id));
        let (Some(id), Some(bg), Some(accent), true) = (id, color("bg"), color("accent"), list.len() < MOST) else {
            whole = false;
            continue;
        };
        let mut t = Theme::new(&v.get("name").and_then(Value::as_str).and_then(Theme::clean_name).unwrap_or_else(|| "Mi tema".into()), bg, accent);
        // La escena y el vidrio son adorno: si no se entienden, se queda sin ellos.
        for (k, set) in [("scene", (|t, v| serde_json::from_value(v).map(|v| t.scene = v).is_ok()) as fn(&mut Theme, Value) -> bool), ("material", |t, v| serde_json::from_value(v).map(|v| t.material = v).is_ok())] {
            whole &= v.get(k).cloned().is_none_or(|v| set(&mut t, v));
        }
        list.push(Arc::new(Own::new(id, t)));
    }
    (list, whole)
}

impl Looks {
    pub fn load() -> Self {
        Self::load_from(data_dir().join("temas.json"))
    }
    fn load_from(path: PathBuf) -> Self {
        let (list, ok) = match files::read(&path) {
            Ok(None) => (Vec::new(), true),
            Ok(Some(b)) => {
                let (list, whole) = parse(&b);
                (list, whole || files::back_up(&path).is_ok())
            }
            Err(_) => (Vec::new(), false),
        };
        Self { list, path: ok.then_some(path), unread: !ok, ..Self::default() }
    }
    /// Hay cambios que se perderán al cerrar.
    pub fn lost(&self) -> Option<&'static str> {
        (self.unread && self.unsaved).then_some("Tus temas guardados no se pudieron leer: estos cambios durarán hasta que cierres Islet")
    }
    /// Lo mismo, para decirlo una sola vez.
    pub fn warn_lost(&mut self) -> Option<&'static str> {
        let text = self.lost().filter(|_| !self.warned)?;
        self.warned = true;
        Some(text)
    }
    /// Escribe solo si algo cambió.
    pub fn save(&mut self) -> io::Result<()> {
        let Some(path) = self.path.as_ref().filter(|_| self.unsaved) else { return Ok(()) };
        let list: Vec<Value> = self.list.iter().map(|o| {
            let t = &o.theme;
            json!({ "id": o.id, "name": t.name, "bg": t.bg, "accent": t.accent, "scene": t.scene, "material": t.material })
        }).collect();
        files::write_atomic(path, serde_json::to_string_pretty(&json!({ "temas": list }))?.as_bytes())?;
        self.unsaved = false;
        Ok(())
    }
    pub fn list(&self) -> &[Arc<Own>] {
        &self.list
    }
    pub fn own(&self, id: u64) -> Option<&Own> {
        self.list.iter().find(|o| o.id == id).map(|o| &**o)
    }
    /// El tema puesto. None: uno de los de siempre, o el elegido ya no existe.
    pub fn worn(&self, s: &Style) -> Option<&Own> {
        match &s.wear {
            Wear::Classic => None,
            Wear::Season(name) => seasons().iter().find(|t| t.0 == *name).map(|t| &t.1),
            Wear::Own(id) => self.own(*id),
        }
    }
    pub fn full(&self) -> bool {
        self.list.len() >= MOST
    }
    /// Lo guarda como nuevo. None: ya no caben.
    pub fn add(&mut self, mut t: Theme) -> Option<u64> {
        if self.full() {
            return None;
        }
        // Dos con el mismo nombre no se distinguirían en la galería.
        let taken = |n: &str| self.list.iter().any(|o| o.theme.name == n);
        if taken(&t.name) {
            let base: String = t.name.chars().take(Theme::MAX_NAME - 3).collect();
            t.name = (2..).map(|n| format!("{} {n}", base.trim_end())).find(|n| !taken(n)).unwrap_or(base);
        }
        let id = self.list.iter().map(|o| o.id).max().unwrap_or(0) + 1;
        self.list.push(Arc::new(Own::new(id, t)));
        self.unsaved = true;
        Some(id)
    }
    pub fn remove(&mut self, id: u64) {
        self.list.retain(|o| o.id != id);
        self.draft.take_if(|d| d.id == id);
        self.unsaved = true;
    }
    pub fn edit(&mut self, id: u64) {
        self.refused = None;
        self.draft = self.own(id).map(|o| Draft { id, part: Part::Back, picker: Picker::new(o.theme.bg), before: o.theme.clone() });
    }
    /// El que se edita, con sus cambios.
    pub fn edited(&self) -> Option<(&Draft, &Own)> {
        let d = self.draft.as_ref()?;
        Some((d, self.own(d.id)?))
    }
    pub fn touched(&self) -> bool {
        self.edited().is_some_and(|(d, o)| d.before != o.theme)
    }
    fn change(&mut self, f: impl FnOnce(&mut Theme)) {
        let Some(id) = self.draft.as_ref().map(|d| d.id) else { return };
        let Some(o) = self.list.iter_mut().find(|o| o.id == id) else { return };
        let mut t = o.theme.clone();
        f(&mut t);
        if t != o.theme {
            *o = Arc::new(Own::new(id, t));
            self.unsaved = true;
        }
    }
    pub fn rename(&mut self, s: &str) {
        if let Some(n) = Theme::clean_name(s) {
            self.change(|t| t.name = n);
        }
    }
    pub fn part(&mut self, p: Part) {
        let Some((_, o)) = self.edited() else { return };
        let c = if p == Part::Back { o.theme.bg } else { o.theme.accent };
        if let Some(d) = &mut self.draft {
            (d.part, d.picker) = (p, Picker::new(c));
        }
    }
    /// Mueve el selector y pinta con lo que quede.
    pub fn pick(&mut self, f: impl FnOnce(&mut Picker)) {
        let Some(d) = &mut self.draft else { return };
        f(&mut d.picker);
        let (part, c) = (d.part, d.picker.color());
        self.change(|t| *(if part == Part::Back { &mut t.bg } else { &mut t.accent }) = c);
    }
    /// Escena y vidrio no conviven: elegir uno quita el otro.
    pub fn scene(&mut self, s: Option<Scene>) {
        self.change(|t| {
            t.scene = s;
            if s.is_some() {
                t.material = Material::Solid;
            }
        });
    }
    pub fn material(&mut self, m: Material) {
        self.change(|t| {
            t.material = m;
            if m != Material::Solid {
                t.scene = None;
            }
        });
    }
    pub fn undo(&mut self) {
        let Some(d) = &self.draft else { return };
        let (old, part) = (d.before.clone(), d.part);
        self.change(|t| *t = old);
        self.part(part);
    }
}

/// Base para uno nuevo cuando se lleva uno de los de siempre.
pub fn from_classic(p: &Palette) -> Theme {
    Theme::new("Mi tema", p.bg.into(), p.accent.into())
}
/// La misma cara para el navegador.
pub fn for_web(p: &islet_look::Palette) -> islet_web::Style {
    let p = Palette::from(p);
    islet_web::Style { bg: p.bg, field: p.card(), text: p.text, muted: p.text2, accent: p.accent, warn: p.warn, dark: p.dark }
}
/// Y para los widgets. Debajo pueden tener el fondo de pantalla: se usan las tintas que aguantan un vidrio.
pub fn for_widgets(t: &Theme) -> islet_widgets::Palette {
    let p = Theme { scene: None, material: Material::Frost, ..t.clone() }.palette();
    let (rain, gold) = if p.dark { (0x86BDFF, 0xFFB65C) } else { (0x1F5FA8, 0xE8960C) };
    let rain = Some(Color::hex(rain)).filter(|c| c.contrast(p.bg) >= 4.6).unwrap_or(p.text2);
    islet_widgets::Palette {
        bg: p.bg, text: p.text, text2: p.text2, text3: p.text3, fill: p.fill, fill2: p.fill2, line: p.line, edge: p.edge, accent: p.accent, on_accent: p.on_accent, warn: p.warn, danger: p.danger,
        rain, gold: Color::hex(gold), shadow: if p.dark { 0.34 } else { 0.20 }, dark: p.dark,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("islet-temas-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join("temas.json")
    }
    fn sea() -> Theme {
        Theme { scene: Some(Scene::Sea), ..Theme::new("Marea", Rgb::hex(0x071821), Rgb::hex(0x6FDCE0)) }
    }
    #[test]
    fn guarda_y_recupera() {
        let p = temp("ida");
        let mut l = Looks::load_from(p.clone());
        let a = l.add(sea()).unwrap();
        let b = l.add(sea()).unwrap();
        assert_eq!((l.own(b).unwrap().theme.name.as_str(), a != b), ("Marea 2", true));
        l.edit(b);
        l.material(Material::Liquid);
        l.save().unwrap();
        let r = Looks::load_from(p.clone());
        assert_eq!(r.list.iter().map(|o| (o.id, o.theme.clone())).collect::<Vec<_>>(), l.list.iter().map(|o| (o.id, o.theme.clone())).collect::<Vec<_>>());
        assert!(!p.with_extension("json.bak").exists());
        std::fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }
    #[test]
    fn un_archivo_danado_no_se_lleva_todo() {
        let (l, whole) = parse(br#"{"temas":[{"id":1,"name":"Bien","bg":"071821","accent":"6FDCE0","scene":"marte"},{"id":1,"bg":"000000","accent":"FFFFFF"},{"id":3,"bg":"rojo"},7,{"id":4,"bg":"101010","accent":"FF0000","material":"liquid"}]}"#);
        assert!(!whole);
        assert_eq!(l.iter().map(|o| (o.id, o.theme.scene, o.theme.material)).collect::<Vec<_>>(), [(1, None, Material::Solid), (4, None, Material::Liquid)]);
        for junk in ["", "[]", "{\"temas\":3}", "\0\0"] {
            assert!(parse(junk.as_bytes()).0.is_empty());
        }
        let p = temp("roto");
        std::fs::write(&p, "{\"temas\":[{").unwrap();
        let mut l = Looks::load_from(p.clone());
        assert_eq!(std::fs::read(p.with_extension("json.bak")).unwrap(), b"{\"temas\":[{");
        l.add(sea());
        l.save().unwrap();
        assert_eq!(Looks::load_from(p.clone()).list.len(), 1);
        std::fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }
    #[test]
    fn si_no_se_pudieron_leer_se_dice_y_no_se_pisan() {
        // Una carpeta con ese nombre: ni se lee ni se puede apartar, como un archivo bloqueado.
        let p = temp("bloqueado");
        std::fs::create_dir(&p).unwrap();
        let mut l = Looks::load_from(p.clone());
        assert!(l.lost().is_none(), "sin cambios no se pierde nada");
        l.add(sea());
        assert!(l.warn_lost().is_some() && l.warn_lost().is_none() && l.lost().is_some());
        l.save().unwrap();
        assert!(p.is_dir());
        // Las demás cosas sin archivo (pruebas) no avisan.
        let mut l = Looks::default();
        l.add(sea());
        assert!(l.lost().is_none());
        std::fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }
    #[test]
    fn el_puesto_y_el_que_ya_no_esta() {
        let mut l = Looks::default();
        let id = l.add(sea()).unwrap();
        let wear = |w| Style { wear: w, ..Style::default() };
        assert!(l.worn(&wear(Wear::Classic)).is_none());
        assert_eq!(l.worn(&wear(Wear::Own(id))).unwrap().theme.name, "Marea");
        assert_eq!(l.worn(&wear(Wear::Season("winter".into()))).unwrap().theme.scene, Some(Scene::Winter));
        assert!(l.worn(&wear(Wear::Season("marte".into()))).is_none());
        l.remove(id);
        assert!(l.worn(&wear(Wear::Own(id))).is_none());
        assert_eq!(seasons().len(), 6);
    }
    #[test]
    fn editar_y_deshacer() {
        let mut l = Looks::default();
        let id = l.add(sea()).unwrap();
        l.edit(id);
        assert!(!l.touched());
        l.part(Part::Accent);
        l.pick(|p| p.set(Rgb::hex(0xFF0000)));
        l.material(Material::Frost);
        l.rename("  Otro  ");
        l.rename(" ");
        let t = l.own(id).unwrap().theme.clone();
        assert_eq!((t.name.as_str(), t.accent, t.scene, t.material), ("Otro", Rgb::hex(0xFF0000), None, Material::Frost));
        l.scene(Some(Scene::Night));
        assert_eq!(l.own(id).unwrap().theme.material, Material::Solid);
        l.undo();
        assert_eq!((l.own(id).unwrap().theme.clone(), l.touched()), (sea(), false));
        assert_eq!(l.draft.as_ref().unwrap().picker.color(), sea().accent);
        while l.add(sea()).is_some() {}
        assert_eq!(l.list.len(), MOST);
    }
    #[test]
    fn las_tintas_se_leen_en_navegador_y_widgets() {
        for (bg, accent) in [(0x071821, 0x6FDCE0), (0x808080, 0x808080), (0xF4E8D0, 0xFFD000), (0x000000, 0x0000FF), (0xFFFFFF, 0xFFFFFF), (0x4A1030, 0x20FF20)] {
            let t = Theme::new("x", Rgb::hex(bg), Rgb::hex(accent));
            let w = for_web(&t.palette());
            for c in [w.text, w.muted, w.accent, w.warn] {
                assert!(c.contrast(w.bg) >= 4.5 && c.contrast(w.field) >= 4.5, "{bg:06X}");
            }
            let p = for_widgets(&t);
            for c in p.inks() {
                assert!(c.contrast(p.bg) >= 4.5, "{bg:06X}");
            }
        }
    }
}
