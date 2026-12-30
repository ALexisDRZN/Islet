//! Lo que la ventana hace por el aspecto: vestir la isla (y con ella al navegador y a los widgets) y llevar los widgets.
use super::{Main, News};
use crate::{app::Out, desk::Order, style, widget_data};
use islet_look::Theme;

/// Lo último que se vistió.
#[derive(Default)]
pub struct Dressed {
    island: Option<Theme>,
    /// El de siempre y el propio que ya tienen el navegador y los widgets.
    others: Option<(islet_core::Theme, Option<Theme>)>,
}

impl Main {
    /// En cada vuelta: si todo está como debe, solo compara.
    pub(super) fn dress(&mut self) {
        let c = &self.app.s.config;
        let (classic, own) = (c.theme, self.app.s.looks.worn(&c.style).map(|o| o.theme.clone()));
        if self.dressed.island != own {
            match (&own, &mut self.app.shell.look) {
                // Sin soltar el vidrio ni la escena: el color se está arrastrando.
                (Some(t), Some(l)) => l.restyle(t),
                (t, _) => self.wear(t.as_ref()),
            }
            self.dressed.island = own.clone();
            self.app.dirty = true;
        }
        let blocked = self.app.shell.look.as_ref().and_then(islet_look::Look::blocked);
        if blocked != self.app.s.looks.blocked {
            (self.app.s.looks.blocked, self.app.dirty) = (blocked, true);
        }
        // A los demás hilos, el color con el que se quede.
        let new = Some((classic, own));
        if self.dressed.others != new && self.app.ui.pressed.is_none() {
            let own = new.as_ref().and_then(|n| n.1.as_ref());
            self.services.dress_web(own.map(|t| style::for_web(&t.palette())));
            self.services.desk.dress(self.widget_palette());
            self.dressed.others = new;
        }
    }
    fn widget_palette(&self) -> islet_widgets::Palette {
        let c = &self.app.s.config;
        self.app.s.looks.worn(&c.style).map_or_else(|| c.theme.into(), |o| style::for_widgets(&o.theme))
    }

    /// Enciende o apaga su hilo según haya algo que enseñar, y le cuenta lo nuevo si alguien lo mira.
    pub(super) fn tend_widgets(&mut self) {
        if self.quit {
            // Ya se soltaron para que guardaran.
            return;
        }
        let s = &self.app.s;
        let (needed, on) = (s.desk.needed(s.config.style.widgets), self.services.desk.is_on());
        if needed && !on {
            let (post, palette) = (self.mail.post(self.input), self.widget_palette());
            self.services.desk.start(palette, move |a| post(News::Desk(a)));
            // El primer dibujo ya sale con datos.
            self.tell_widgets();
        } else if !needed && on {
            self.services.desk.stop();
            self.app.s.desk.visible.clear();
            self.app.out.push(Out::StatsActive(self.app.watches_stats()));
        } else if on && s.desk.stale && !s.desk.visible.is_empty() {
            self.tell_widgets();
        }
    }
    fn tell_widgets(&mut self) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        self.services.desk.tell(widget_data::offered(&self.app.s), widget_data::data(&self.app.s, now));
        self.app.s.desk.stale = false;
    }
    pub(super) fn order_widgets(&mut self, o: Order) {
        // El primero de todos: todavía no hay hilo.
        self.tend_widgets();
        self.services.desk.order(o);
    }
}
