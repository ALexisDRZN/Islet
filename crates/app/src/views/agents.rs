//! Agentes de programación: quién te necesita, quién trabaja y quién terminó.
use crate::{state::State, activity::status_color, fmt, ui::{id, Cmd, Cx, RADIUS}};
use islet_core::{Action, Agent, AgentStatus};
use islet_gfx::{Icon, Rect, Weight};

const ROW: f32 = 54.0;
const GAP: f32 = 6.0;
const HEAD: f32 = 28.0 + 6.0;

pub fn height(s: &State) -> f32 {
    match s.agents.len() {
        0 => 188.0,
        // Si no caben todos, el último asoma cortado: así se nota que la lista sigue.
        n => (HEAD + n as f32 * (ROW + GAP) - GAP).min(super::LIST_BODY),
    }
}

pub fn draw(cx: &mut Cx, mut r: Rect) {
    let p = cx.p;
    let list = &cx.s.agents;
    if list.is_empty() {
        let mut code = r.cut_bottom(50.0);
        code.cut_bottom(16.0);
        cx.empty(r, Icon::Agents, "Ningún agente trabajando", "Tu agente de programación puede avisarte aquí cuando termine o necesite permiso:");
        let cmd = "islet agent web needs --title \"Permiso\"";
        let t = cx.t(12.0, p.text).weight(Weight::Medium).center();
        let w = cx.c.measure(cmd, 500.0, &t).0 + 28.0;
        let b = code.centered(w, 32.0);
        cx.c.fill_round(b, 10.0, p.fill);
        cx.c.text(cmd, b, &t);
        return;
    }
    let mut bar = r.cut_top(28.0);
    r.cut_top(HEAD - 28.0);
    cx.wipe_button(id("a-vaciar", 0), &mut bar, Cmd::Act(Action::ClearAgents));
    bar.cut_left(2.0);
    let n = fmt::count(list.len(), "aviso", "avisos");
    let nt = cx.t(13.0, p.text).weight(Weight::Semibold);
    let nw = cx.c.measure(&n, 200.0, &nt).0;
    cx.c.text(&n, bar.cut_left(nw), &nt);
    bar.cut_left(8.0);
    let many = |s: AgentStatus| list.iter().filter(|a| a.status == s).count();
    let parts = [(many(AgentStatus::Needs), "te espera", "te esperan"), (many(AgentStatus::Working), "trabajando", "trabajando"), (many(AgentStatus::Done), "listo", "listos")];
    let sum = parts.iter().filter(|p| p.0 > 0).map(|p| fmt::count(p.0, p.1, p.2)).collect::<Vec<_>>().join(" · ");
    cx.c.text(&sum, bar, &cx.t(12.0, p.text3));
    cx.scroll(id("agentes", 0), r, list.len() as f32 * (ROW + GAP) - GAP, false, |cx, body| {
        for (a, k) in list.iter().zip(body.rows(list.len(), GAP)) {
            row(cx, a, k);
        }
    });
}

fn row(cx: &mut Cx, a: &Agent, r: Rect) {
    let p = cx.p;
    let color = status_color(p, a.status);
    let (key, dismiss) = (id("a-quitar", a.updated).wrapping_add(id(&a.id, 0)), Cmd::Act(Action::DismissAgent(a.id.clone())));
    if cx.unseen(r) {
        cx.button_hit(key, r, dismiss);
        return;
    }
    cx.card(r);
    if a.status == AgentStatus::Needs {
        cx.c.fill_round(r, RADIUS, p.warn.alpha(crate::theme::NEEDS_TINT));
        cx.c.stroke_round(r, RADIUS, 1.0, p.warn.alpha(0.35));
    }
    let mut k = r.inset_xy(12.0, 0.0);
    let b = k.cut_left(32.0).centered(32.0, 32.0);
    cx.c.circle(b.center(), 16.0, color.alpha(0.15));
    match a.status {
        AgentStatus::Working => cx.c.icon(Icon::Agents, b.centered(18.0, 18.0), color),
        AgentStatus::Needs => cx.c.icon(Icon::Bell, b.centered(18.0, 18.0), color),
        AgentStatus::Done => cx.c.icon(Icon::Check, b.centered(17.0, 17.0), color),
    }
    k.cut_left(12.0);
    let del = k.cut_right(28.0).centered(28.0, 28.0).offset(4.0, 0.0);
    cx.icon_button(key, del, Icon::Close, 13.0, p.text3, dismiss.clone());
    cx.removable(key, dismiss);
    cx.tip(key, del, "Quitar");
    k.cut_right(8.0);
    let (word, age) = (
        match a.status {
            AgentStatus::Needs => "Te espera",
            AgentStatus::Working => "Trabajando",
            AgentStatus::Done => "Listo",
        },
        fmt::ago(cx.now.secs().saturating_sub(a.updated)),
    );
    let mut side = k.cut_right(92.0).centered(92.0, 35.0);
    k.cut_right(12.0);
    cx.c.text(word, side.cut_top(18.0), &cx.t(12.0, color).weight(Weight::Semibold).end());
    cx.c.text(&age, side, &cx.t(11.0, p.text3).end());
    let mut two = k.centered(k.w, 36.0);
    cx.c.text(&a.title, two.cut_top(18.0), &cx.t(13.0, p.text).weight(Weight::Semibold));
    let sub = [a.project.as_str(), a.detail.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
    cx.c.text(&sub, two, &cx.t(12.0, p.text2));
}
