//! "New unreads" / "New mentions" pills: when channels that want attention are scrolled out of
//! the list's view, a pill at the edge on their side says so and scrolls to the nearest one.

use super::*;
use crate::ui::motion;

/// How much a channel wants attention.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) enum Level {
    Read,
    Unread,
    Mention,
}

/// The nearest channel past one edge, and whether the pill is a mention one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Edge {
    pub id: Id,
    pub mention: bool,
}

/// What a channel row asks for: mentions (also while muted), else unread and not muted. The open
/// channel and the ones this client cannot open ask for nothing.
pub(super) fn level(s: &AppState, id: Id) -> Level {
    let openable = s.channels.get(&id).is_some_and(|c| c.is_text_chat() || matches!(c.kind, ct::GUILD_FORUM | ct::GUILD_MEDIA));
    if !openable || s.selected_channel == Some(id) {
        Level::Read
    } else if s.mention_count(id) > 0 {
        Level::Mention
    } else if s.is_unread(id) && !s.is_channel_muted(id) {
        Level::Unread
    } else {
        Level::Read
    }
}

type Row = (Id, f32, Level);

/// (above, below): for each side the nearest row wholly outside `view` that asks for attention;
/// a mention beats an unread one that is nearer. `rows` = (channel, top y, level), `ROW_H` tall.
pub(super) fn out_of_view(rows: &[Row], view: egui::Rangef) -> (Option<Edge>, Option<Edge>) {
    let pick = |above: bool| {
        let mut side: Vec<&Row> = rows.iter().filter(|r| r.2 > Level::Read && if above { r.1 + crate::theme::row_h(ROW_H) <= view.min } else { r.1 >= view.max }).collect();
        // Nearest first: the lowest of those above, the highest of those below.
        side.sort_by(|a, b| if above { b.1.total_cmp(&a.1) } else { a.1.total_cmp(&b.1) });
        let best = side.iter().find(|r| r.2 == Level::Mention).or(side.first())?;
        Some(Edge { id: best.0, mention: best.2 == Level::Mention })
    };
    (pick(true), pick(false))
}

fn edges_id(guild: Id) -> egui::Id {
    egui::Id::unique(("rc_pill_edges", guild))
}

/// Remembers which pills the list wants this pass (`view` = the list's visible span).
pub(super) fn record(ui: &egui::Ui, guild: Id, rows: &[Row], view: egui::Rangef) {
    let e = out_of_view(rows, view);
    ui.data_mut(|d| d.insert_temp(edges_id(guild), e));
}

/// Draws the pills over the top and bottom of the list (`inner` = its visible rect); a click
/// scrolls to the channel it names (`reveal_padded`). They fade in and out over FAST.
pub(super) fn show(ui: &mut egui::Ui, cx: &UiCx<'_>, guild: Id, inner: Rect) {
    let now: (Option<Edge>, Option<Edge>) = ui.data(|d| d.get_temp(edges_id(guild))).unwrap_or_default();
    for (above, edge) in [(true, now.0), (false, now.1)] {
        let last_id = egui::Id::unique(("rc_pill_last", guild, above));
        let last: Option<Edge> = ui.data(|d| d.get_temp(last_id));
        let alpha = motion::value(ui.ctx(), last_id.with("a"), if edge.is_some() { 1.0 } else { 0.0 }, motion::FAST);
        let Some(shown) = edge.or(last).filter(|_| alpha > 0.01) else { continue };
        if edge.is_some() {
            ui.data_mut(|d| d.insert_temp(last_id, shown));
        }
        if pill(ui, cx, inner, above, shown.mention, alpha) {
            reveal_padded(ui.ctx(), shown.id);
        }
    }
}

/// One pill; true when clicked.
fn pill(ui: &mut egui::Ui, cx: &UiCx<'_>, inner: Rect, above: bool, mention: bool, alpha: f32) -> bool {
    let (c, tk) = (&cx.theme.colors, cx.theme.tokens());
    let label = if mention { "New mentions" } else { "New unreads" };
    let font = super::super::super::semibold(cx.theme.font.size - 2.0);
    let g = ui.painter().layout_no_wrap(label.to_owned(), font, Color32::WHITE);
    let (w, h) = (g.size().x + 44.0, 28.0);
    let y = if above { inner.top() + 8.0 } else { inner.bottom() - 8.0 - h };
    let rect = Rect::from_center_size(pos2(inner.center().x, y + h / 2.0), vec2(w, h));
    let resp = ui.interact(rect, egui::Id::unique(("rc_pill", above)), if alpha > 0.5 { Sense::click() } else { Sense::hover() });
    let (fill, fg, edge) = if mention { (tk.danger_fill, tk.danger_label, Color32::TRANSPARENT) } else { (tk.raised, c.text.to_color32(), tk.rule) };
    let fill = fill.blend(Color32::WHITE.gamma_multiply(if resp.hovered() { 0.08 } else { 0.0 }));
    let (fill, fg, edge) = (fill.gamma_multiply(alpha), fg.gamma_multiply(alpha), edge.gamma_multiply(alpha));
    let p = ui.painter();
    p.rect(rect, h / 2.0, fill, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
    let cy = rect.center().y;
    // A chevron towards the channel, then the words.
    let tip = if above { -2.0 } else { 2.0 };
    let at = pos2(rect.left() + 16.0, cy);
    p.add(Shape::line(vec![at + vec2(-4.0, -tip), at + vec2(0.0, tip), at + vec2(4.0, -tip)], Stroke::new(1.5, fg)));
    p.galley_with_override_text_color(pos2(rect.left() + 28.0, cy - g.size().y / 2.0), g, fg);
    if resp.has_focus() {
        p.rect_stroke(rect.expand(2.0), h / 2.0 + 2.0, Stroke::new(2.0, tk.focus), egui::StrokeKind::Outside);
    }
    let name = if above { format!("{label}, above") } else { format!("{label}, below") };
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
    resp.clicked()
}

/// RUSTCORD_NAV_DEMO=pills: once, the open server's first other text channel has 2 mentions and its
/// last one is unread (local state only); with `long-list` and `scroll:<px>` one is out of view
/// each way.
pub(super) fn demo(state: &mut AppState, guild_id: Id) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if ONCE.is_completed() || !nav_demo("pills") {
        return;
    }
    let texts: Vec<Id> = state
        .sidebar_channels(guild_id)
        .into_iter()
        .filter_map(|i| match i {
            SidebarItem::Channel { id } if state.channels.get(&id).is_some_and(|c| c.kind == ct::GUILD_TEXT) && state.selected_channel != Some(id) => Some(id),
            _ => None,
        })
        .collect();
    let (Some(&first), Some(&last)) = (texts.first(), texts.last()) else { return };
    ONCE.call_once(|| {
        let read = Id(1_000_000_000_000_000);
        for (ch, mentions) in [(first, 2), (last, 0)] {
            state.read_states.insert(ch, crate::model::ReadState { id: ch, last_message_id: Some(read), mention_count: mentions, ..Default::default() });
            if let Some(c) = state.channels.get_mut(&ch) {
                c.last_message_id = Some(Id(read.0 + 1));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: egui::Rangef = egui::Rangef { min: 100.0, max: 300.0 };

    #[test]
    fn rows_wholly_out_of_view_name_the_nearest_on_their_side() {
        let rows = [(Id(1), 0.0, Level::Unread), (Id(2), 40.0, Level::Unread), (Id(3), 150.0, Level::Unread), (Id(4), 320.0, Level::Unread), (Id(5), 400.0, Level::Unread)];
        let (above, below) = out_of_view(&rows, R);
        assert_eq!(above, Some(Edge { id: Id(2), mention: false }));
        assert_eq!(below, Some(Edge { id: Id(4), mention: false }));
    }

    #[test]
    fn a_row_half_in_view_is_in_view() {
        let rows = [(Id(1), 80.0, Level::Unread), (Id(2), 290.0, Level::Unread)];
        assert_eq!(out_of_view(&rows, R), (None, None));
    }

    #[test]
    fn a_mention_beats_a_nearer_unread() {
        let rows = [(Id(1), 0.0, Level::Mention), (Id(2), 60.0, Level::Unread), (Id(3), 500.0, Level::Read)];
        let (above, below) = out_of_view(&rows, R);
        assert_eq!(above, Some(Edge { id: Id(1), mention: true }));
        assert_eq!(below, None, "read rows ask for nothing");
    }

    #[test]
    fn levels_follow_mentions_unread_mute_and_the_open_channel() {
        use crate::model::{Channel, ReadState};
        let mut s = AppState::default();
        for id in 1..=4u64 {
            let ch = Channel { id: Id(id), kind: ct::GUILD_TEXT, last_message_id: Some(Id(20)), ..Default::default() };
            s.channels.insert(ch.id, ch);
            s.read_states.insert(Id(id), ReadState { id: Id(id), last_message_id: Some(Id(10)), ..Default::default() });
        }
        s.read_states.get_mut(&Id(2)).unwrap().mention_count = 2;
        s.selected_channel = Some(Id(3));
        assert_eq!(level(&s, Id(1)), Level::Unread);
        assert_eq!(level(&s, Id(2)), Level::Mention);
        assert_eq!(level(&s, Id(3)), Level::Read, "the open one");
        let voice = Channel { id: Id(9), kind: ct::GUILD_VOICE, ..Default::default() };
        s.channels.insert(voice.id, voice);
        assert_eq!(level(&s, Id(9)), Level::Read);
    }
}
