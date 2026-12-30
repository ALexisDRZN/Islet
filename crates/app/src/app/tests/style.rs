//! Temas propios, personaje y widgets, de la mano del usuario a lo que se le pide a la ventana.
use super::*;
use crate::{desk, hub::{activity::HubNotice, HubNews, HubOut, Press}, style::{Order, Part}, views::settings::Section, widget_data};
use islet_core::{Pal, Theme as Classic, Wear};
use islet_look::{Material, Mood, Rgb, Scene};
use islet_widgets::{Action as Asked, Kind as Widget};

impl Rig {
    fn looks(&mut self, t: f64) {
        self.a.open(View::Settings, true);
        self.a.ui.section = Section::Look;
        self.go(t);
        self.go(t + 1.0);
    }
    /// Baja hasta ese botón y lo pulsa.
    fn reach(&mut self, id: Id) {
        let s = self.a.ui.stop(id).unwrap_or_else(|| panic!("sin botón")).clone();
        self.a.reveal(&s);
        for _ in 0..40 {
            let t = self.a.t + 0.1;
            self.go(t);
        }
        self.click(id);
        let t = self.a.t + 0.1;
        self.go(t);
    }
    fn wear(&self) -> Wear {
        self.a.s.config.style.wear.clone()
    }
    fn editing(&self) -> islet_look::Theme {
        self.a.s.looks.edited().expect("sin editor").1.theme.clone()
    }
}

#[test]
fn los_de_siempre_siguen_igual() {
    let mut r = Rig::new();
    r.looks(2.0);
    assert_eq!((r.wear(), r.a.s.looks.worn(&r.a.s.config.style).is_none()), (Wear::Classic, true));
    r.click(id("tema", Classic::Aurora as u64));
    assert_eq!((r.a.s.config.theme, r.wear()), (Classic::Aurora, Wear::Classic));
    assert!(r.a.shell.look.is_none() && r.a.palette().accent == crate::theme::palette(Classic::Aurora).accent);
    // Uno de estación y de vuelta: el de siempre no se pierde.
    r.reach(id("estacion", 0));
    assert!(matches!(r.wear(), Wear::Season(_)) && r.a.s.config.theme == Classic::Aurora && r.said(Out::Config));
    r.reach(id("tema", Classic::Ink as u64));
    assert_eq!((r.a.s.config.theme, r.wear()), (Classic::Ink, Wear::Classic));
}

#[test]
fn crear_y_editar_un_tema() {
    let mut r = Rig::new();
    r.looks(2.0);
    r.reach(id("temas", 0));
    let Wear::Own(n) = r.wear() else { panic!("se lo pone al crearlo") };
    assert!(r.said(Out::Themes) && r.a.ui.text(FieldId::ThemeName) == r.editing().name);
    // Arrastrar en el cuadro y en el tono pinta al momento, y el código escrito lo sigue.
    let square = r.a.ui.stop(id("color", 0)).unwrap().rect;
    let before = r.editing().bg;
    r.hold(square.x + 20.0, square.y + 80.0);
    r.a.pointer(Some((square.right() - 5.0, square.y + 10.0)));
    let vivid = r.editing().bg;
    assert!(vivid != before && r.a.ui.text(FieldId::ThemeColor) == vivid.to_string());
    r.a.release(square.right() - 5.0, square.y + 10.0);
    r.go(r.a.t + 0.1);
    let hue = r.a.ui.stop(id("tono", 0)).unwrap().rect;
    r.hold(hue.x + hue.w * 0.3, hue.center().1);
    r.a.release(hue.x + hue.w * 0.3, hue.center().1);
    assert_ne!(r.editing().bg, vivid);
    // Con el teclado también.
    r.a.ui.key_focus = Some(id("color", 0));
    let was = r.editing().bg;
    r.a.key(Key::Down, false, false);
    assert_ne!(r.editing().bg, was);
    // Escribir el código y el nombre.
    r.a.run(Cmd::Style(Order::Part(Part::Accent)));
    r.go(r.a.t + 0.1);
    r.click(id("campo", FieldId::ThemeColor as u64));
    r.a.key(Key::All, true, false);
    r.a.insert("ff8800");
    assert_eq!(r.editing().accent, Rgb::parse("FF8800").unwrap());
    assert_ne!(r.editing().bg, r.editing().accent);
    r.a.ui.field(FieldId::ThemeName).set("Mango");
    r.a.focus(FieldId::ThemeName);
    r.a.insert("!");
    assert_eq!(r.a.s.looks.own(n).unwrap().theme.name, "Mango!");
    // Escena y vidrio, uno u otro.
    r.a.run(Cmd::Style(Order::Scene(Some(Scene::ALL[0]))));
    r.a.run(Cmd::Style(Order::Material(Material::Frost)));
    assert_eq!((r.editing().scene, r.editing().material), (None, Material::Frost));
    // Deshacer vuelve a como estaba al entrar, y salir a otra sección cierra el editor.
    r.a.run(Cmd::Style(Order::Undo));
    assert_eq!((r.editing().bg, r.editing().material), (before, Material::Solid));
    r.a.open(View::Home, false);
    assert!(r.a.s.looks.draft.is_none() && r.wear() == Wear::Own(n));
}

#[test]
fn compartir_pegar_y_borrar() {
    let mut r = Rig::new();
    r.looks(2.0);
    r.a.run(Cmd::Style(Order::Paste));
    assert!(r.said(Out::PasteTheme));
    let count = r.a.s.looks.list().len();
    r.a.pasted_theme(Some("cualquier cosa"));
    r.a.pasted_theme(None);
    assert!(r.a.s.looks.refused.is_some() && r.a.s.looks.list().len() == count && r.wear() == Wear::Classic);
    let line = crate::style::seasons()[1].1.theme.export();
    r.a.pasted_theme(Some(&line));
    let Wear::Own(n) = r.wear() else { panic!() };
    assert!(r.a.s.looks.refused.is_none() && r.a.s.looks.list().len() == count + 1);
    r.a.run(Cmd::Style(Order::Copy(n)));
    assert!(r.a.out.iter().any(|o| matches!(o, Out::Copy(s) if islet_look::Theme::import(s).is_ok())));
    // Borrar pide confirmación y deja el de siempre.
    r.go(r.a.t + 0.1);
    r.click(id("editor-borrar", n));
    assert!(r.a.s.looks.own(n).is_some());
    r.go(r.a.t + 1.0);
    r.click(id("editor-borrar", n));
    assert!(r.a.s.looks.own(n).is_none() && r.wear() == Wear::Classic && r.a.s.looks.draft.is_none());
}

#[test]
fn el_personaje_reacciona_y_no_pide_cuadros_apagado() {
    let mut r = Rig::new();
    assert!(r.a.s.config.style.buddy && r.a.ui.buddy.seen.is_some(), "en reposo se ve");
    r.a.say(Notice::LowBattery);
    assert_eq!(r.a.ui.buddy.mood(), Mood::Sad);
    // El suceso dura poco.
    for i in 0..80 {
        r.go(1.1 + i as f64 * 0.1);
    }
    assert_ne!(r.a.ui.buddy.mood(), Mood::Sad);
    r.a.open(View::Home, true);
    r.go(12.0);
    r.click(id("personaje", 0));
    assert_ne!(r.a.ui.buddy.mood(), Mood::Calm);
    // Escribir en un campo.
    r.go(20.0);
    r.a.focus(FieldId::Todo);
    r.a.insert("leche");
    r.go(20.1);
    assert_eq!(r.a.ui.buddy.mood(), Mood::Typing);
    r.a.unfocus();
    r.a.run(Cmd::Act(Action::SetConfig(Box::new({
        let mut c = r.a.s.config.clone();
        c.style.buddy = false;
        c.style.pal = Pal::Berg;
        c
    }))));
    r.go(30.0);
    r.go(30.1);
    assert!(r.a.ui.buddy.seen.is_none() && r.a.buddy_wait() == f32::INFINITY);
}

#[test]
fn widgets_de_la_vista_al_hilo() {
    let mut r = Rig::new();
    r.a.open(View::Widgets, true);
    r.go(2.0);
    assert!(!r.a.s.desk.needed(true), "sin ninguno no hay hilo");
    r.click(id("w-agregar", Widget::Clock as u64));
    assert!(r.said(Out::Desk(desk::Order::Add(Widget::Clock))) && !r.a.is_open() && r.a.s.desk.needed(true));
    r.a.widget(Asked::Editing(true));
    r.a.widget(Asked::Placed(vec![Widget::Clock, Widget::System]));
    r.a.widget(Asked::Editing(false));
    assert!(r.a.s.desk.needed(true) && !r.a.s.desk.needed(false));
    // Solo se mide para lo que se ve.
    r.a.out.clear();
    r.a.widget(Asked::Visible(vec![Widget::Clock, Widget::System]));
    assert!(r.said(Out::StatsActive(true)));
    r.a.widget(Asked::Visible(Vec::new()));
    assert!(r.said(Out::StatsActive(false)));
    // En pausa y desde la vista: quitar todos pide confirmación y despierta el hilo lo justo.
    r.a.s.base.config.style.widgets = false;
    r.a.open(View::Widgets, true);
    r.go(4.0);
    r.click(id("w-quitar", 0));
    r.go(5.0);
    assert!(!r.said(Out::Desk(desk::Order::Clear)));
    r.click(id("w-quitar", 0));
    assert!(r.said(Out::Desk(desk::Order::Clear)) && r.a.s.desk.needed(false));
    r.a.widget(Asked::Placed(vec![Widget::Clock]));
    assert!(r.a.s.desk.needed(false));
    r.a.widget(Asked::Placed(Vec::new()));
    assert!(!r.a.s.desk.needed(false));
    // Agregar estando en pausa los reanuda.
    r.a.run(Cmd::Desk(desk::Order::Add(Widget::Moon)));
    assert!(r.a.s.config.style.widgets);
}

#[test]
fn lo_que_piden_los_widgets_se_cumple() {
    let mut r = Rig::new();
    r.a.widget(Asked::AddTodo("Regar".into()));
    let ids = widget_data::todo_ids(&r.a.s);
    assert!(r.a.s.config.todos[0].text == "Regar" && r.said(Out::Config));
    r.a.widget(Asked::ToggleTodo(ids[0]));
    assert!(r.a.s.config.todos[0].done);
    let left = r.a.s.config.todos.len() - 1;
    r.a.widget(Asked::RemoveTodo(ids[1]));
    r.a.widget(Asked::RemoveTodo(ids[1]));
    assert_eq!((r.a.s.config.todos.len(), r.a.s.config.todos[0].text.as_str()), (left, "Regar"));
    r.a.out.clear();
    r.a.widget(Asked::SetVolume { channel: widget_data::GENERAL.into(), volume: 0.4 });
    assert!(r.said(Out::Act(Action::SetVolume(0.4))));
    r.a.widget(Asked::ToggleMute(widget_data::GENERAL.into()));
    assert!(r.said(Out::Act(Action::ToggleMute)));
    r.a.widget(Asked::Next);
    assert!(r.said(Out::Act(Action::Next)));
    // Solo abre lo que está en favoritos.
    r.a.s.base.config.favorites = vec![r"C:\Ejemplo\Dibujo.exe".into()];
    r.a.widget(Asked::Launch(r"C:\Otro\Cosa.exe".into()));
    assert!(!r.a.out.iter().any(|o| matches!(o, Out::OpenFile(_))));
    r.a.widget(Asked::Launch(r"C:\Ejemplo\Dibujo.exe".into()));
    assert!(r.said(Out::OpenFile(r"C:\Ejemplo\Dibujo.exe".into())));
    r.a.widget(Asked::Open(Widget::System));
    assert!(r.a.is_open() && r.a.shell.view == View::Stats);
    r.a.widget(Asked::Failed("No se pudo guardar".into()));
    assert!(r.a.s.desk.failed.is_some());
}

#[test]
fn notas_cronometro_y_volumen_desde_los_widgets() {
    let mut r = Rig::new();
    r.a.s.hub = crate::hub::demo::hub(r.now.secs());
    let hub = |r: &mut Rig| std::mem::take(&mut r.a.out).into_iter().filter_map(|o| if let Out::Hub(h) = o { Some(h) } else { None }).collect::<Vec<_>>();
    r.a.widget(Asked::StartStop);
    r.a.s.hub.stopwatch.since = Some(r.now.inst);
    r.a.widget(Asked::Lap);
    r.a.widget(Asked::StartStop);
    r.a.widget(Asked::ResetStopwatch);
    assert_eq!(hub(&mut r), [Press::Start, Press::Next, Press::Pause, Press::Reset].map(HubOut::Stopwatch));
    // Uno solo de los programas; el que ya no está se ignora.
    r.a.widget(Asked::SetVolume { channel: "b".into(), volume: 0.25 });
    r.a.widget(Asked::ToggleMute("c".into()));
    r.a.widget(Asked::ToggleMute("ya-no".into()));
    assert_eq!(hub(&mut r), [HubOut::ProgramVolume("b".into(), 0.25), HubOut::ProgramMute("c".into(), false)]);
    // Una nota nueva no se confunde con la que se escribe en la isla, y la editada se ve también ahí.
    r.a.run(crate::hub::HubCmd::Write(Some(2)).into());
    r.a.widget(Asked::SaveNote { id: None, draft: 5, text: "Pan".into() });
    r.a.widget(Asked::SaveNote { id: None, draft: 6, text: "  ".into() });
    r.a.widget(Asked::SaveNote { id: Some(2), draft: 7, text: "Otra cosa".into() });
    assert_eq!(hub(&mut r), [HubOut::WidgetNote { draft: 5, text: "Pan".into() }, HubOut::EditNote(2, "Otra cosa".into())]);
    assert_eq!((r.a.ui.hub.editor.note, r.a.ui.hub.editor.text().as_str()), (Some(2), "Otra cosa"));
    r.a.close();
    r.a.out.clear();
    r.a.widget(Asked::SaveNote { id: Some(3), draft: 8, text: String::new() });
    assert_eq!(hub(&mut r), [HubOut::DeleteNote(3)], "vacía se borra, y se puede deshacer");
    // Mientras se escribe se guarda varias veces: es una sola nota. Si al final se vacía, se borra.
    r.a.s.desk.note_made(5, 77);
    r.a.widget(Asked::SaveNote { id: None, draft: 5, text: "Pan y queso".into() });
    assert_eq!(hub(&mut r), [HubOut::EditNote(77, "Pan y queso".into())]);
    assert!(widget_data::data(&r.a.s, 0).made.contains(&(5, 77)));
    r.a.widget(Asked::SaveNote { id: None, draft: 5, text: String::new() });
    assert_eq!(hub(&mut r), [HubOut::DeleteNote(77)]);
    // El mezclador y las baterías viven mientras se miren, aunque la isla esté cerrada.
    assert!(!r.a.wants().mixer);
    r.a.widget(Asked::Visible(vec![Widget::Mixer, Widget::Battery]));
    assert!(r.a.wants().mixer && r.a.wants().devices && r.a.widget_wants().mixer);
    // Los niveles que bailan con el sonido no les tocan.
    r.a.s.desk.stale = false;
    r.a.news(News::Hub(HubNews::Mixer(MixerEvent::Peaks(vec![("a".into(), 0.5)]))));
    assert!(!r.a.s.desk.stale);
}
#[test]
fn una_nota_larga_se_abre_en_la_isla_entera() {
    let mut r = Rig::new();
    r.a.s.hub = crate::hub::demo::hub(r.now.secs());
    let long: String = "Línea con acentos\n".chars().cycle().take(100_000).collect();
    let id = r.a.s.hub.notes[1].id;
    std::sync::Arc::make_mut(&mut r.a.s.hub.notes)[1].text = long.as_str().into();
    r.a.widget(Asked::OpenNote(id));
    assert!(r.a.is_open() && r.a.shell.view == View::Notes && r.said(Out::Focus(true)));
    assert!(r.a.ui.hub.editor.note == Some(id) && r.a.ui.hub.editor.text() == long);
    // Otra vez con algo a medio guardar: no vuelve a leer la de antes.
    r.a.key(crate::app::Key::Back, false, false);
    r.a.widget(Asked::OpenNote(id));
    assert_eq!(r.a.ui.hub.editor.text().chars().count(), 99_999);
    // Al salir se manda sin esperar a la pausa.
    r.a.out.clear();
    r.a.finish_note();
    assert!(matches!(&r.a.out[..], [Out::Hub(HubOut::EditNote(n, t)), ..] if *n == id && t.chars().count() == 99_999));
    // Una que ya no está no abre nada en blanco encima.
    r.a.close();
    r.a.widget(Asked::OpenNote(999_999));
    assert!(!r.a.s.hub.writing);
}
#[test]
fn el_personaje_celebra_y_se_despierta_con_la_alarma() {
    use islet_plan::{Cause, Phase};
    let mut r = Rig::new();
    r.a.s.hub = crate::hub::demo::hub(r.now.secs());
    r.a.say(Notice::Hub(HubNotice::Phase(Phase::ShortBreak, Cause::Finished)));
    assert_eq!(r.a.ui.buddy.mood(), Mood::Happy);
    for i in 0..100 {
        r.go(1.1 + i as f64 * 0.1);
    }
    assert_ne!(r.a.ui.buddy.mood(), Mood::Happy);
    r.a.say(Notice::Hub(HubNotice::Downloaded(islet_watch::Finished { name: "a".into(), path: "a".into(), bytes: 1 })));
    assert_eq!(r.a.ui.buddy.mood(), Mood::Happy);
    for i in 0..400 {
        r.go(11.0 + i as f64);
    }
    r.a.s.hub.ringing = r.a.s.hub.alarms[..1].to_vec();
    r.go(412.0);
    r.go(412.1);
    assert_eq!(r.a.ui.buddy.mood(), Mood::Surprised);
}

#[test]
fn con_el_puntero_quieto_encima_el_personaje_solo_parpadea() {
    let mut r = Rig::new();
    r.a.open(View::Home, true);
    r.go(2.0);
    let (x, y) = r.a.ui.buddy.seen.unwrap().center();
    r.a.pointer(Some((x + 60.0, y + 40.0)));
    (0..200).for_each(|i| r.go(2.1 + i as f64 * 0.016));
    let mut frames = 0;
    for i in 0..600 {
        r.a.dirty = false;
        r.now.t = 6.0 + i as f64 * 0.016;
        r.a.wake(r.now.t);
        r.a.update(&r.now, 0.016);
        frames += r.a.dirty as u32;
        r.a.drawn();
    }
    assert!(frames < 60, "{frames} cuadros en 10 s");
}
