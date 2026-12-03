use super::*;

mod banner;
mod boost;
mod names;
pub(super) mod events;
mod pills;
mod pinned;
pub(super) mod reorder;
mod rows;
mod view_sync;
mod voice_info;

// Channel / DM list
// ---------------------------------------------------------------------------

/// Channel list of the selected guild, or the DM list when no guild is selected, on the card
/// `paint_card` draws. Its bottom is left free for the floating user panel.
pub fn channel_list(ui: &mut egui::Ui, cx: &mut UiCx<'_>) {
    settle_join(&ui.ctx().clone(), cx);
    let edge = line(&cx.theme.colors);
    let guild = cx.state.selected_guild;
    view_sync::sync_unlisted(ui.ctx(), cx, guild);
    let title = guild.map(|g| cx.state.guild(g).map(|g| g.name.clone()).unwrap_or_default());

    // The server's aura from its icon: a band under its name that fades out over 150 px, in the
    // card's 12 px corner (`paint_card`), the glass pane's 22 px ones.
    let card_top = ui.max_rect().top();
    let mut aura = None;
    if let Some(a) = guild.and_then(|g| super::super::aura::of_guild(ui.ctx(), cx, g)) {
        let band = ui.max_rect().with_max_y(ui.max_rect().top() + 150.0);
        let alpha = super::super::aura::alpha(cx.settings.people_colors, cx.theme.tokens().mode);
        aura = Some(a.gamma_multiply(alpha));
        let corners = if crate::theme::is_rustcord() { CornerRadius { nw: super::super::glass::PANE_R, ne: super::super::glass::PANE_R, ..Default::default() } } else { CornerRadius { nw: 12, ..Default::default() } };
        ui.painter().add(super::super::aura::ramp(ui.ctx(), band, corners, a.gamma_multiply(alpha), false));
    }
    // No fill: the card's rounded corner shows through.
    egui::Panel::top("channel_header")
        .exact_size(HEADER_H)
        .resizable(false)
        .show_separator_line(false)
        .frame(egui::Frame::new())
        .show(ui, |ui| {
            let rect = ui.max_rect();
            match guild.zip(title) {
                Some((gid, title)) => server_menu::server_header(ui, cx, gid, title, rect),
                None => dm_search(ui, cx, rect),
            }
            // Panes have no hairlines.
            if !crate::theme::is_rustcord() {
                ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, edge);
            }
        });
    // A banner starts the list at its top edge and scrolls away with it.
    let banner = guild.is_some_and(|g| banner::present(ui, cx, g));
    user_panel_space(ui, cx, "channel_list_panel_space");

    ui.spacing_mut().item_spacing.y = 2.0;
    let flat = super::super::members::flat_fades(ui, cx);
    let mut area = egui::ScrollArea::vertical()
        .id_salt(("channels", guild))
        .auto_shrink(false)
        .content_margin(egui::Margin { left: 0, right: 0, top: if banner { 0 } else { 12 }, bottom: 12 });
    if let Some(px) = nav_demo_value("scroll").and_then(|v| v.parse::<f32>().ok()) {
        area = area.vertical_scroll_offset(px);
    }
    let moved = super::super::arrival(ui.ctx(), cx.state, cx.view).guild;
    let out = super::super::motion::arriving(ui, moved, |ui| match guild {
        Some(gid) => {
            let out = area.show(ui, |ui| guild_channels(ui, cx, gid));
            pills::show(ui, cx, gid, out.inner_rect);
            Some(out)
        }
        None => dm_list(ui, cx, area.content_margin(egui::Margin { left: 0, right: 0, top: 0, bottom: 12 })),
    });
    events::dialog(ui.ctx(), cx);
    // The list fades into the card at its scrolled edges; the top one takes the server's band along.
    if let (true, Some(out)) = (flat, out) {
        let side = cx.theme.colors.sidebar.to_color32();
        let top = band_under(side, aura, out.inner_rect.top() + 10.0 - card_top);
        super::super::scroll_fades(ui, &out, out.inner_rect, (out.inner_rect.left(), out.inner_rect.right()), (top, side));
    }
}

/// The channel card's colour `from_top` px under its top: `sidebar` with the server's band (its
/// colour at full strength) blended in as it fades out over 150 px (`channel_list`).
fn band_under(sidebar: Color32, band: Option<Color32>, from_top: f32) -> Color32 {
    band.map_or(sidebar, |b| sidebar.blend(b.gamma_multiply((1.0 - from_top / 150.0).clamp(0.0, 1.0))))
}

/// DM home header: a field that filters the DM list by name.
fn dm_search(ui: &mut egui::Ui, cx: &mut UiCx<'_>, rect: Rect) {
    let c = &cx.theme.colors;
    let id = ui.make_persistent_id("dm_search");
    let rest = if c.guild_bar == c.sidebar { line(c) } else { Stroke::NONE };
    // Focused: the 2 px focus ring replaces the border (§9); the margin gives up the extra width so
    // the text stays put.
    let (stroke, give) = if ui.memory(|m| m.has_focus(id)) { (Stroke::new(2.0, cx.theme.tokens().focus), 2 - rest.width as i8) } else { (rest, 0) };
    let frame = egui::Frame::new()
        .fill(c.guild_bar.to_color32())
        .corner_radius(cx.theme.layout.corner_radius)
        .inner_margin(egui::Margin::symmetric(8 - give, 5 - give))
        .stroke(stroke);
    let edit = egui::TextEdit::singleline(&mut cx.view.dm_filter)
        .id(id)
        .hint_text("Find a conversation")
        .font(FontId::proportional(cx.theme.font.size - 1.0))
        .frame(frame)
        .desired_width(f32::INFINITY);
    ui.put(Rect::from_center_size(rect.center(), vec2(rect.width() - 20.0, 28.0)), edit);
}

/// RUSTCORD_NAV_DEMO=long-list: once, 40 local text channels "demo-1" .. "demo-40" under the open
/// server's first category (`state.channels` only; nothing is sent).
fn demo_long_list(state: &mut AppState, guild_id: Id) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if !nav_demo("long-list") {
        return;
    }
    ONCE.call_once(|| {
        let Some(SidebarItem::Category { id: parent, .. }) = state.sidebar_channels(guild_id).into_iter().find(|i| matches!(i, SidebarItem::Category { .. })) else { return };
        for n in 1..=40u64 {
            let id = Id(9_000_000_000_000_000 + n);
            let channel = crate::model::Channel { id, kind: crate::model::channel_type::GUILD_TEXT, guild_id: Some(guild_id), name: Some(format!("demo-{n}")), parent_id: Some(parent), position: 100 + n as i32, ..Default::default() };
            state.channels.insert(id, channel);
        }
    });
}

/// RUSTCORD_NAV_DEMO=unread: once, 3 s after start, the open server's last text channel (not the open
/// one) turns unread: its last message is one past its read state (local state only).
fn demo_unread(ctx: &egui::Context, state: &mut AppState, guild_id: Id) {
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !nav_demo("unread") || DONE.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let left = 3.0 - ctx.input(|i| i.time);
    if left > 0.0 {
        ctx.request_repaint_after(Duration::from_secs_f64(left));
        return;
    }
    let last = state.sidebar_channels(guild_id).into_iter().rev().find_map(|i| match i {
        SidebarItem::Channel { id } if state.channels.get(&id).is_some_and(|c| c.kind == ct::GUILD_TEXT) && state.selected_channel != Some(id) => Some(id),
        _ => None,
    });
    if let Some(ch) = last.filter(|ch| state.channels.contains_key(ch)) {
        let read = Id(1_000_000_000_000_000);
        state.read_states.insert(ch, crate::model::ReadState { id: ch, last_message_id: Some(read), ..Default::default() });
        if let Some(c) = state.channels.get_mut(&ch) {
            c.last_message_id = Some(Id(read.0 + 1));
        }
        DONE.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

fn guild_channels(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    demo_long_list(cx.state, guild_id);
    demo_unread(ui.ctx(), cx.state, guild_id);
    pills::demo(cx.state, guild_id);
    super::lift::demo_owner(cx.state, guild_id);
    reorder::demo(ui.ctx(), cx.state, guild_id);
    reorder::settle(cx, &ui.ctx().clone(), guild_id);
    let mut items = cx.state.sidebar_channels_with(guild_id, crate::plugins::sidebar::show_hidden());
    let categories: Vec<Id> = items.iter().filter_map(|i| if let SidebarItem::Category { id, .. } = i { Some(*id) } else { None }).collect();
    view_sync::sync(ui.ctx(), cx, guild_id, &categories);
    if cx.view.hide_muted.contains(&guild_id) {
        drop_muted(cx.state, &mut items);
    }
    pinned::demo(cx, &items);
    let items = pinned::arrange(items, &cx.settings.pinned_channels);
    banner::show(ui, cx, guild_id);
    boost::bar(ui, cx, guild_id);
    events::entry(ui, cx, guild_id);
    rows::guide_entry(ui, cx, guild_id);
    rows::onboarding_entry(ui, cx, guild_id);
    if items.is_empty() {
        empty_state(ui, cx, 12.0, "No visible channels");
        return;
    }
    if nav_demo("collapsed") {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            if let Some(SidebarItem::Category { id, .. }) = items.iter().find(|i| matches!(i, SidebarItem::Category { .. })) {
                cx.view.collapsed_categories.insert(*id);
            }
        });
    }
    // Parent -> its threads listed under it (threads.rs draws them).
    let threads = cx.state.sidebar_threads(guild_id);
    let mut collapsed = false;
    // Categories fold open and shut (paint only, `motion::Fold`): k is the current one's.
    let (mut fold, mut k, mut moving) = (super::super::motion::Fold::default(), 1.0, false);
    let mut plate = Plate::new(ui, egui::Id::unique(("rc_plate", guild_id.0)), crate::theme::row_h(ROW_H), ui.max_rect().top());
    // Rows that may want a "New unreads" pill: (channel, top y, level).
    let mut seen: Vec<(Id, f32, pills::Level)> = Vec::new();
    // Every drawn category header and channel row, for the drop spot of a dragged channel.
    let (mut slots, can_drag) = (Vec::<reorder::Slot>::new(), reorder::can_reorder(cx.state, guild_id));
    // The pinned channels at the top are not part of any category: no fold, no drag, no drop spot.
    let mut in_pins = false;
    for (i, item) in items.into_iter().enumerate() {
        match item {
            SidebarItem::Category { id, .. } if id == pinned::HEADER => {
                pinned::header(ui, cx);
                in_pins = true;
            }
            SidebarItem::Category { id, name } => {
                in_pins = false;
                if i > 0 {
                    ui.add_space(12.0); // + item spacing = 16 between sections
                }
                collapsed = cx.view.collapsed_categories.contains(&id);
                let top = ui.cursor().top();
                let resp = fold.row(ui, None, |ui| category_row(ui, cx, id, &name, collapsed));
                slots.push(reorder::Slot { id, top, category: true });
                resp.context_menu(|ui| super::dark::menu(ui, cx, |ui, cx| server_menu::category_menu(ui, cx, guild_id, id)));
                if resp.clicked() {
                    ui.ctx().request_repaint(); // the next frame writes the fold back (`view_sync`)
                    collapsed = !collapsed;
                    if collapsed {
                        cx.view.collapsed_categories.insert(id);
                    } else {
                        cx.view.collapsed_categories.remove(&id);
                    }
                }
                k = super::super::motion::anim(ui.ctx(), egui::Id::unique(("rc_cat_fold", id)), !collapsed, super::super::motion::BASE, super::super::motion::BASE * super::super::motion::OUT);
                moving |= k > 0.0 && k < 1.0;
            }
            SidebarItem::Channel { id } => {
                // Collapsed categories still show the open channel, channels needing attention
                // and occupied voice channels; the others fold away while k runs down.
                let occupied = cx.state.voice_states.contains_key(&id);
                let stays = in_pins || stays_listed(cx.state, id);
                let shown = !collapsed || stays || k > 0.0;
                if shown {
                    let folds = (!stays).then(|| (egui::Id::unique(("rc_fold", id)), k));
                    fold.row(ui, folds, |ui| {
                        let top = ui.cursor().top();
                        channel_row(ui, cx, id, &mut plate, can_drag && !in_pins);
                        if !in_pins {
                            slots.push(reorder::Slot { id, top, category: false });
                        }
                        seen.push((id, top, pills::level(cx.state, id)));
                        if occupied {
                            voice_info::rows(ui, cx, id);
                            voice_users(ui, cx, guild_id, id, &plate);
                        }
                        if let Some(t) = threads.get(&id) {
                            threads::sidebar_rows(ui, cx, id, t);
                        }
                    });
                    if cx.state.selected_channel == Some(id) {
                        plate.shift = fold.shift();
                    }
                }
            }
        }
    }
    fold.end(ui.ctx());
    ui.data_mut(|d| d.insert_temp(fold_moving_id(), moving));
    // A category folding moves rows each frame: the pills keep what they said.
    if !moving {
        pills::record(ui, guild_id, &seen, ui.clip_rect().y_range());
    }
    reorder::drag_pass(ui, cx, guild_id, &slots, ui.clip_rect().y_range());
    plate.finish(ui, cx);
}

fn fold_moving_id() -> egui::Id {
    egui::Id::unique("rc_fold_moving")
}

/// Whether a category folds this pass: rows whose layout spot is out of view may still be painted
/// in view (`in_view`).
pub(in crate::ui) fn folding(ui: &egui::Ui) -> bool {
    ui.data(|d| d.get_temp::<bool>(fold_moving_id())).unwrap_or(false)
}

/// What a collapsed category still lists: the open channel, an occupied voice channel, one with
/// mentions, or one that is unread and not muted.
fn stays_listed(s: &AppState, id: Id) -> bool {
    s.selected_channel == Some(id)
        || s.voice_states.contains_key(&id)
        || s.mention_count(id) > 0
        || (s.is_unread(id) && !s.is_channel_muted(id))
}

/// Channel and thread ids of a server in sidebar order, as the list shows them (voice channels
/// included; the caller filters).
/// `pinned`: the channels pinned to the top (`Settings::pinned_channels`), as the list draws them.
pub(in crate::ui) fn listed_channels(s: &AppState, view: &ViewState, guild_id: Id, pinned: &[Id]) -> Vec<Id> {
    let mut items = s.sidebar_channels(guild_id);
    if view.hide_muted.contains(&guild_id) {
        drop_muted(s, &mut items);
    }
    let items = pinned::arrange(items, pinned);
    let threads = s.sidebar_threads(guild_id);
    let mut out = Vec::new();
    let mut collapsed = false;
    for item in items {
        match item {
            SidebarItem::Category { id, .. } => collapsed = view.collapsed_categories.contains(&id),
            SidebarItem::Channel { id } if !collapsed || stays_listed(s, id) => {
                out.push(id);
                out.extend(threads.get(&id).into_iter().flatten().copied());
            }
            SidebarItem::Channel { .. } => {}
        }
    }
    out
}

fn reveal_id() -> egui::Id {
    egui::Id::unique("rc_reveal_row")
}

fn reveal_pad_id() -> egui::Id {
    egui::Id::unique("rc_reveal_pad")
}

/// `reveal` that also leaves the neighbours in view (room for the list's pills): a click on a "New
/// unreads" pill.
pub(in crate::ui) fn reveal_padded(ctx: &egui::Context, id: Id) {
    reveal(ctx, id);
    ctx.data_mut(|d| d.insert_temp(reveal_pad_id(), 44.0_f32));
}

/// Scrolls the sidebar to channel `id` once its row is drawn (the navigation keys, the quick
/// switcher). Guild channel rows only: DM rows are virtualised.
pub(in crate::ui) fn reveal(ctx: &egui::Context, id: Id) {
    ctx.data_mut(|d| d.insert_temp(reveal_id(), id));
}

/// The voice channel an age question holds back (0 = none): it is joined once the question is
/// answered with Continue (`settle_join`).
static JOIN_AFTER_GATE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// One join of a voice or stage channel, from a click: refused with the reason when I may not
/// (no Connect, a full channel), behind the age question first in an age-restricted channel or
/// server, else sent.
pub(in crate::ui) fn join_voice(cx: &mut UiCx<'_>, id: Id) {
    if let Some(why) = cx.state.join_block(id) {
        return cx.view.toast(why, true);
    }
    let Some(ch) = cx.state.channels.get(&id) else { return };
    let restricted = ch.nsfw || ch.guild_id.and_then(|g| cx.state.guild(g)).is_some_and(|g| g.age_restricted());
    if restricted {
        JOIN_AFTER_GATE.store(id.0, std::sync::atomic::Ordering::Relaxed);
        cx.state.select_channel(id);
        cx.view.settings_open = false;
    } else {
        cx.cmd.send(Command::JoinVoice { guild_id: ch.guild_id, channel_id: id });
    }
}

/// Once per pass: the join the age question held back goes ahead after Continue, and is dropped
/// when another channel is open (Go back).
fn settle_join(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    use std::sync::atomic::Ordering::Relaxed;
    let id = Id(JOIN_AFTER_GATE.load(Relaxed));
    if id.is_zero() {
        return;
    }
    if cx.state.selected_channel != Some(id) {
        return JOIN_AFTER_GATE.store(0, Relaxed);
    }
    if super::super::messages::gate::current(ctx, cx.state, id).is_some() {
        return;
    }
    JOIN_AFTER_GATE.store(0, Relaxed);
    let guild_id = cx.state.channels.get(&id).and_then(|c| c.guild_id);
    if cx.state.join_block(id).is_none() && cx.state.voice.channel_id != Some(id) {
        cx.cmd.send(Command::JoinVoice { guild_id, channel_id: id });
    }
}

/// What a click on a channel row does: join a voice or stage channel, else open it.
pub(in crate::ui) fn open_channel(cx: &mut UiCx<'_>, id: Id) {
    let Some(ch) = cx.state.channels.get(&id) else { return };
    if matches!(ch.kind, ct::GUILD_VOICE | ct::GUILD_STAGE_VOICE) && cx.state.voice.channel_id != Some(id) {
        join_voice(cx, id);
    } else {
        cx.state.select_channel(id);
        cx.view.settings_open = false;
    }
}

/// "Hide Muted Channels": muted channels and categories go, unless open or mentioning me.
fn drop_muted(s: &AppState, items: &mut Vec<SidebarItem>) {
    items.retain(|it| {
        let (SidebarItem::Category { id, .. } | SidebarItem::Channel { id }) = it;
        !s.is_channel_muted(*id) || s.selected_channel == Some(*id) || s.mention_count(*id) > 0
    });
}

/// Category header: its name in the label role (13/600) in the case given, after a 12 px
/// chevron that turns from down (open) to right (collapsed) in `FAST`.
fn category_row(ui: &mut egui::Ui, cx: &UiCx<'_>, id: Id, name: &str, collapsed: bool) -> egui::Response {
    let c = &cx.theme.colors;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    let resp = ui.interact(row, ui.make_persistent_id(("category", id)), Sense::click());
    let color = if resp.hovered() || resp.has_focus() { c.text } else { c.text_muted }.to_color32();
    let open = super::super::motion::slide(ui.ctx(), resp.id.with("open"), !collapsed, super::super::motion::FAST);
    if in_view(ui, row) {
        let turn = egui::emath::Rot2::from_angle((open - 1.0) * FRAC_PI_2);
        let center = pos2(row.left() + PAD - 2.0, row.center().y);
        let pts = [vec2(-4.0, -2.0), vec2(0.0, 2.0), vec2(4.0, -2.0)].map(|v| center + turn * v);
        ui.painter().add(Shape::line(pts.to_vec(), Stroke::new(1.5, color)));
        let left = row.left() + PAD + 8.0;
        let g = one_line(ui, name, super::super::semibold(cx.theme.font.size - 2.0), color, row.right() - PAD - left);
        ui.painter().galley(pos2(left, row.center().y - g.size().y / 2.0), g, color);
        if resp.has_focus() {
            row_focus(ui, cx, row);
        }
    }
    resp.widget_info(|| WidgetInfo::selected(Role::DisclosureTriangle, true, !collapsed, name));
    resp
}

/// Whether a row of the (not virtualized) channel list is in view. A row out of view keeps its
/// widget (focus order, menu, keyboard clicks, animations) but skips the paint, which the clip
/// would drop anyway: rows paint inside their rect, the margin covers anti-aliasing.
fn in_view(ui: &egui::Ui, row: Rect) -> bool {
    ui.is_rect_visible(row.expand(4.0)) || folding(ui)
}

/// Keyboard focus ring of a full-width list row, inset so it stays inside the card.
fn row_focus(ui: &egui::Ui, cx: &UiCx<'_>, row: Rect) {
    let pal = Pal::new(cx.theme);
    super::super::messages::focus_ring(ui, &pal, row.shrink2(vec2(ROW_INSET + 2.0, 2.0)), f32::from(pal.radius));
}

/// One gliding selection plate per list (docs/DESIGN.md §7, §9.11): the `selected` fill, with the
/// sheen line along its top on dark themes, travels from the old row to the new one over BASE. It
/// lives in the list's content space (`origin` = the content's top), so scrolling never moves it.
/// A list not drawn last pass, or a selected row not drawn, starts again in place. Rows tell it
/// which one is selected (`select`) and ask what is under their icons (`row_chrome`).
pub(super) struct Plate {
    slot: egui::layers::ShapeIdx,
    id: egui::Id,
    origin: f32,
    /// A row's height.
    h: f32,
    /// Where the plate's top is this pass (before this pass's retarget).
    now: Option<f32>,
    sel: Option<Rect>,
    /// How much higher a fold above draws the selected row.
    shift: f32,
}

impl Plate {
    pub(super) fn new(ui: &egui::Ui, id: egui::Id, h: f32, origin: f32) -> Self {
        let ctx = ui.ctx();
        let (pass, pass_id) = (ctx.cumulative_pass_nr(), id.with("pass"));
        if ctx.data(|d| d.get_temp::<u64>(pass_id)).is_none_or(|p| pass > p + 1) {
            super::super::motion::forget(ctx, id);
            ctx.data_mut(|d| d.remove::<f32>(id.with("to")));
        }
        ctx.data_mut(|d| d.insert_temp(pass_id, pass));
        let now = ctx.data(|d| d.get_temp::<f32>(id.with("to"))).map(|to| origin + super::super::motion::value(ctx, id, to, super::super::motion::BASE));
        Self { slot: ui.painter().add(Shape::Noop), id, origin, h, now, sel: None, shift: 0.0 }
    }

    /// Whether the plate lies over `row` right now (its middle is inside it).
    fn covers(&self, row: Rect) -> bool {
        self.now.is_some_and(|y| (y..y + self.h).contains(&row.center().y))
    }

    pub(super) fn select(&mut self, row: Rect) {
        self.sel = Some(row);
    }

    /// Draws the plate at its tween's place; no selected row: forgets it.
    pub(super) fn finish(self, ui: &egui::Ui, cx: &UiCx<'_>) {
        let (ctx, to_id) = (ui.ctx(), self.id.with("to"));
        let Some(r) = self.sel else {
            super::super::motion::forget(ctx, self.id);
            ctx.data_mut(|d| d.remove::<f32>(to_id));
            return;
        };
        let to = r.top() - self.shift - self.origin;
        // A trip from or to a row out of view appears in place (§7), as the rail pill does.
        if self.now.is_some_and(|now| jumps(ui.clip_rect().y_range(), now, self.origin + to)) {
            super::super::motion::set_value(ctx, self.id, to);
        }
        ctx.data_mut(|d| d.insert_temp(to_id, to));
        if folding(ui) {
            // A category folding above moves the row each frame: the plate stays on it.
            super::super::motion::set_value(ctx, self.id, to);
        }
        let y = self.origin + super::super::motion::value(ctx, self.id, to, super::super::motion::BASE);
        let (fill, tk, cr) = (row_fills(ui, &cx.theme.colors).0, crate::theme::applied_tokens(ctx), CornerRadius::from(cx.theme.layout.corner_radius));
        let rect = Rect::from_min_size(pos2(r.left(), y), r.size()).shrink2(vec2(ROW_INSET, 0.0));
        let mut shapes = vec![Shape::rect_filled(rect, cr, fill)];
        if tk.sheen.a() > 0 {
            let r = f32::from(cr.nw);
            shapes.push(Shape::hline(rect.left() + r..=rect.right() - r, rect.top() + 0.5, Stroke::new(1.0, tk.sheen)));
        }
        ui.painter().set(self.slot, Shape::Vec(shapes));
    }
}

/// Row hover and unread pill shared by channel, DM and voice-user rows (the selected fill is the
/// list's `Plate`). Hover is on at once and fades out over FAST (`trail`, keyed by `id`); the unread
/// pill grows 0 -> 8 px over FAST. Returns the opaque colour under the row's icons now: the plate's
/// where it covers the row, else the sidebar with the fading hover fill.
#[allow(clippy::too_many_arguments)]
pub(super) fn row_chrome(ui: &egui::Ui, cx: &UiCx<'_>, bg_slot: egui::layers::ShapeIdx, row: Rect, id: egui::Id, hovered: bool, unread: bool, plate: &Plate) -> Color32 {
    let c = &cx.theme.colors;
    let (selected_fill, hover_fill) = row_fills(ui, c);
    // The selected row shows the plate, not a hover fill over it.
    let hover = hover_fill.gamma_multiply(super::super::motion::trail(ui.ctx(), id.with("trail"), hovered && plate.sel != Some(row)));
    let cr = CornerRadius::from(cx.theme.layout.corner_radius);
    ui.painter().set(bg_slot, Shape::rect_filled(row.shrink2(vec2(ROW_INSET, 0.0)), cr, hover));
    let u = super::super::motion::value(ui.ctx(), id.with("unread"), if unread { 8.0 } else { 0.0 }, super::super::motion::FAST);
    if u >= 0.5 {
        let pill = Rect::from_min_size(pos2(row.left(), row.center().y - u / 2.0), vec2(4.0, u));
        ui.painter().rect_filled(pill, CornerRadius { nw: 0, sw: 0, ne: 4, se: 4 }, c.text.to_color32());
    }
    if plate.covers(row) { selected_fill } else { c.sidebar.to_color32().blend(hover) }
}

/// (selected, hovered) fills of rows: the `selected` and `hover` tokens over the sidebar colour,
/// opaque so status-dot rings and icon cut-outs can use them.
pub(in crate::ui) fn row_fills(ui: &egui::Ui, c: &ThemeColors) -> (Color32, Color32) {
    let (tk, sidebar) = (crate::theme::applied_tokens(ui.ctx()), c.sidebar.to_color32());
    (sidebar.blend(tk.selected), sidebar.blend(tk.hover))
}

/// Name color of a channel/DM row: dim when muted (45 %), bright when it wants attention.
pub(super) fn row_text_color(c: &ThemeColors, dim: bool, bright: bool) -> Color32 {
    if dim {
        c.text_muted.to_color32().gamma_multiply(0.45)
    } else if bright {
        c.text.to_color32()
    } else {
        c.text_muted.to_color32()
    }
}

/// One channel. A click on a voice/stage channel joins it (the hover chat button opens its
/// text chat); the connected one has a green bar on its left.
fn channel_row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, id: Id, plate: &mut Plate, can_drag: bool) {
    // ShowHiddenChannels: a locked, unselectable row.
    if crate::plugins::sidebar::hidden_row(ui, cx, id, crate::theme::row_h(ROW_H)) {
        return;
    }
    let Some(ch) = cx.state.channels.get(&id) else { return };
    let (kind, guild_id) = (ch.kind, ch.guild_id);
    // Forum / media channels open their post list (forum.rs).
    let supported = ch.is_text_chat() || matches!(kind, ct::GUILD_FORUM | ct::GUILD_MEDIA);
    let voice = matches!(kind, ct::GUILD_VOICE | ct::GUILD_STAGE_VOICE);
    let name = ch.name.clone().unwrap_or_else(|| cx.state.channel_name(id));
    let selected = cx.state.selected_channel == Some(id);
    let connected = voice && cx.state.voice.channel_id == Some(id);
    // A voice channel I can't join: a lock, and the reason on hover.
    let block = if voice && !connected { cx.state.join_block(id) } else { None };

    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), crate::theme::row_h(ROW_H)), Sense::hover());
    if ui.data(|d| d.get_temp::<Id>(reveal_id())) == Some(id) {
        let pad = ui.data_mut(|d| d.remove_temp::<f32>(reveal_pad_id())).unwrap_or(0.0);
        ui.scroll_to_rect(row.expand2(vec2(0.0, pad)), None);
        ui.data_mut(|d| d.remove::<Id>(reveal_id()));
    }
    if selected {
        plate.select(row);
    }
    let shown = in_view(ui, row);
    let bg_slot = shown.then(|| ui.painter().add(Shape::Noop));
    let sense = if supported && can_drag { Sense::click_and_drag() } else if supported { Sense::click() } else { Sense::hover() };
    let resp = ui.interact(row, ui.make_persistent_id(("channel", id)), sense);
    if can_drag && let Some(g) = guild_id {
        resp.dnd_set_drag_payload(reorder::ChannelDrag { guild_id: g, id });
    }
    // Also while the pointer is on the chat button (a widget on top of the row).
    let hovered = supported && ui.rect_contains_pointer(row);
    let mut open_chat = false;
    if let Some(bg_slot) = bg_slot {
        let muted = cx.state.is_channel_muted(id);
        let unread = supported && !muted && !selected && cx.state.is_unread(id);
        let mentions = if supported { cx.state.mention_count(id) } else { 0 };
        let fill = row_chrome(ui, cx, bg_slot, row, resp.id, hovered, unread, plate);

        let c = &cx.theme.colors;
        let size = cx.theme.font.size;
        if connected {
            let bar = Rect::from_min_size(pos2(row.left() + ROW_INSET, row.top() + 6.0), vec2(2.0, crate::theme::row_h(ROW_H) - 12.0));
            ui.painter().rect_filled(bar, 1, presence_color(Presence::Online, c));
        }
        let color = row_text_color(c, !supported || muted, selected || unread || hovered);
        // 20 px icon after 8 px of row padding, then the name; it follows the name's colour.
        let slot = Rect::from_center_size(pos2(row.left() + ROW_INSET + 18.0, row.center().y), Vec2::splat(20.0));
        let (icon, mark) = icons::of(&cx.state.channels[&id], cx.state);
        let mark = if block == Some(crate::state::voice::NO_CONNECT) { Some(icons::Badge::Lock) } else { mark };
        icons::paint_channel(ui.painter(), (icon, mark), slot, color, fill);
        let mut right = row.right() - ROW_INSET - 8.0;
        if voice && hovered {
            let pal = Pal::new(cx.theme);
            let r = Rect::from_center_size(pos2(right - 10.0, row.center().y), Vec2::splat(20.0));
            // Not allocated: the row already holds the space.
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r));
            open_chat = icon_button(&mut child, &pal, "💬", "Open chat", 20.0, false, pal.text).clicked();
            right -= 24.0;
        } else if mentions > 0 {
            right -= badge(ui, c, pos2(right, row.center().y), mentions, None) + 8.0;
        }
        // A stage that is live.
        if kind == ct::GUILD_STAGE_VOICE && !hovered && cx.state.stages.get(id).is_some() {
            let w = ui.painter().layout_no_wrap("Live".into(), bold(11.0), Color32::WHITE).size().x + 12.0;
            super::super::call::live_pill(ui.painter(), pos2(right - w, row.center().y), crate::theme::Tokens::new(c).danger_fill);
            right -= w + 6.0;
        }
        // A channel with a user limit and people in it: "3/5" (full ones in the danger colour).
        if kind == ct::GUILD_VOICE && !hovered && let Some(text) = limit_text(cx.state, id) {
            let full = is_full(&text);
            let tint = if full { c.danger.to_color32() } else { c.text_muted.to_color32() };
            let g = ui.painter().layout_no_wrap(text, FontId::proportional(size - 2.0), tint);
            let w = g.size().x;
            ui.painter().galley(pos2(right - w, row.center().y - g.size().y / 2.0), g, tint);
            right -= w + 6.0;
        }
        // Out of view no dots either: they would only keep the 80 ms repaint going.
        right -= crate::plugins::sidebar::typing_dots(ui, cx.state, id, pos2(right, row.center().y));
        // Body 500; unread 600 (docs/DESIGN.md §10.2).
        let font = if unread { super::super::semibold(size) } else { FontId::new(size, crate::theme::medium_family()) };
        let text_left = row.left() + ROW_INSET + 36.0;
        let g = one_line(ui, name.as_str(), font, color, right - text_left);
        ui.painter().galley(pos2(text_left, row.center().y - g.size().y / 2.0), g, color);
        if resp.has_focus() {
            row_focus(ui, cx, row);
        }
        // Its place while it is dragged: faded.
        if resp.dragged() {
            ui.painter().rect_filled(row.shrink2(vec2(ROW_INSET, 0.0)), 0, c.sidebar.to_color32().gamma_multiply(0.6));
        }
    }

    // A member dragged here from a voice row: a ring where the move is allowed.
    if let (true, Some(drag)) = (voice, resp.dnd_hover_payload::<server_menu::VoiceDrag>()) {
        if server_menu::can_drop_voice(cx.state, &drag, id) {
            row_focus(ui, cx, row);
        } else {
            ui.ctx().set_cursor_icon(egui::CursorIcon::NotAllowed);
        }
    }
    if let (true, Some(drag)) = (voice, resp.dnd_release_payload::<server_menu::VoiceDrag>()) {
        server_menu::drop_voice(cx, &drag, id);
    }
    let resp = match block {
        Some(why) => resp.on_hover_text(why),
        None => resp,
    };
    let label = format!("{name}{}", lift::lifted_hint(ui.ctx(), id));
    let was_lifted = lift::is_lifted(ui.ctx(), id);
    if let Some(g) = guild_id {
        lift::channel_keys(ui, cx, &resp, row, g, id);
    }
    resp.widget_info(|| WidgetInfo::selected(Role::Button, supported, selected || connected, &label));
    resp.context_menu(|ui| super::dark::menu(ui, cx, |ui, cx| channel_menu(ui, cx, id, guild_id, voice.then_some(connected))));
    if !supported {
        resp.on_hover_text("Rustcord can't open this channel type yet.");
    } else if open_chat {
        cx.state.select_channel(id);
        cx.view.settings_open = false;
        // The call view opens instead of the chat: show its chat column.
        cx.view.call_ui.chat |= connected;
    } else if resp.clicked() && !was_lifted {
        open_channel(cx, id);
    } else if resp.middle_clicked() && !voice {
        super::super::tabs::open(ui.ctx(), cx, id);
    }
}

/// Channel menu. `voice` = Some(connected there) for voice channels: join / disconnect and
/// their text chat.
fn channel_menu(ui: &mut egui::Ui, cx: &mut UiCx<'_>, id: Id, guild_id: Option<Id>, voice: Option<bool>) {
    menu_setup(ui);
    let c = &cx.theme.colors;
    let (text, danger) = (c.text.to_color32(), c.danger.to_color32());
    if ui.add_enabled_ui(cx.state.is_unread(id), |ui| menu_item(ui, "Mark as read", MenuIcon::Glyph("✔"), text)).inner {
        mark_read(cx, [id]);
    }
    if let Some(connected) = voice {
        ui.separator();
        if connected {
            if menu_item(ui, "Disconnect", MenuIcon::Icon(Icon::Hangup), danger) {
                cx.cmd.send(Command::LeaveVoice);
            }
        } else {
            let block = cx.state.join_block(id);
            let item = ui.add_enabled_ui(block.is_none(), |ui| menu_item(ui, "Join voice", MenuIcon::Glyph("🔊"), text));
            if let Some(why) = block {
                item.response.on_hover_text(why);
            } else if item.inner {
                join_voice(cx, id);
            }
        }
        if menu_item(ui, "Open chat", MenuIcon::Glyph("💬"), text) {
            cx.state.select_channel(id);
            cx.view.settings_open = false;
            cx.view.call_ui.chat |= connected;
        }
        names::menu_entry(ui, cx, id, text);
    }
    if guild_id.is_some() {
        pinned::menu_entry(ui, cx, id, text);
    }
    super::super::tabs::menu_items(ui, cx, id);
    server_menu::channel_menu_items(ui, cx, id);
    if let Some(g) = guild_id {
        reorder::move_menu(ui, cx, g, id);
    }
    ui.separator();
    if menu_item(ui, "Copy link", MenuIcon::Icon(Icon::Link), text) {
        let place = guild_id.map_or_else(|| "@me".to_owned(), |g| g.0.to_string());
        ui.ctx().copy_text(format!("https://discord.com/channels/{place}/{}", id.0));
    }
    if cx.state.account.settings.developer_mode() && menu_item(ui, "Copy channel ID", MenuIcon::Glyph("🆔"), text) {
        ui.ctx().copy_text(id.0.to_string());
    }
}

/// "n/limit" for a voice channel that has a user limit and someone in it.
fn limit_text(s: &AppState, id: Id) -> Option<String> {
    let limit = s.channels.get(&id)?.user_limit.filter(|l| *l > 0)?;
    let n = s.voice_states.get(&id).map_or(0, HashMap::len);
    (n > 0).then(|| format!("{n}/{limit}"))
}

/// Whether an "n/limit" text is at or over its limit (moderators can move people past it).
fn is_full(text: &str) -> bool {
    text.split_once('/').and_then(|(n, l)| Some(n.parse::<u32>().ok()? >= l.parse().ok()?)).unwrap_or(false)
}

/// Someone in a voice channel, as listed under it.
struct VoiceUser {
    id: Id,
    name: String,
    url: Option<String>,
    muted: bool,
    deaf: bool,
    /// Muted/deafened by a moderator (marks in the danger color).
    by_server: bool,
    /// Go Live / camera on.
    live: bool,
    video: bool,
}

/// The people in a voice channel, sorted by name, as 24 px avatar rows under its row. A stage
/// lists its speakers and counts the audience ("N listening": it can hold thousands).
fn voice_users(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id, channel_id: Id, plate: &Plate) {
    let Some(states) = cx.state.voice_states.get(&channel_id) else { return };
    let stage = cx.state.channels.get(&channel_id).is_some_and(|c| c.kind == crate::model::channel_type::GUILD_STAGE_VOICE);
    let listening = if stage { states.values().filter(|v| v.suppress).count() } else { 0 };
    let mut people: Vec<VoiceUser> = states
        .values()
        .filter(|v| !stage || !v.suppress)
        .map(|v| {
            let user = cx.state.users.get(&v.user_id);
            VoiceUser {
                id: v.user_id,
                name: user.map_or_else(|| "Unknown user".into(), |u| cx.state.member_display_name(Some(guild_id), u, v.member.as_ref())),
                url: user.map(|u| super::super::images::user_avatar_url(Some(guild_id), u, v.member.as_ref(), 48, false)),
                muted: v.self_mute || v.mute || v.self_deaf || v.deaf,
                deaf: v.self_deaf || v.deaf,
                by_server: v.mute || v.deaf,
                live: v.self_stream,
                video: v.self_video,
            }
        })
        .collect();
    people.sort_by_cached_key(|p| (p.name.to_lowercase(), p.id));
    if names::hidden(cx, channel_id) {
        names::folded(ui, cx, (guild_id, channel_id), &people, plate);
    } else {
        for p in &people {
            voice_user_row(ui, cx, (guild_id, channel_id), p, plate);
        }
    }
    if listening > 0 {
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), crate::theme::row_h(VOICE_ROW_H)), Sense::hover());
        let text = format!("{listening} listening");
        let g = ui.painter().layout_no_wrap(text.clone(), FontId::proportional(cx.theme.font.size - 1.0), cx.theme.colors.text_muted.to_color32());
        ui.painter().galley(pos2(row.left() + 36.0, row.center().y - g.size().y / 2.0), g, cx.theme.colors.text_muted.to_color32());
        ui.interact(row, ui.make_persistent_id(("stage_listening", channel_id)), Sense::hover()).widget_info(|| WidgetInfo::labeled(Role::Label, true, text.clone()));
    }
}

fn voice_user_row(ui: &mut egui::Ui, cx: &mut UiCx<'_>, (guild_id, channel_id): (Id, Id), u: &VoiceUser, plate: &Plate) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), crate::theme::row_h(VOICE_ROW_H)), Sense::hover());
    let bg_slot = ui.painter().add(Shape::Noop);
    let avatar = Rect::from_min_size(pos2(row.left() + 36.0, row.center().y - 12.0), Vec2::splat(24.0));
    match &u.url {
        Some(url) => user_avatar_at(ui, cx.images, url, avatar, false, 1.0, (u.id, &u.name)),
        None => paint_initial(ui.painter(), avatar, 12.0, u.id.0, &u.name, ui.visuals().dark_mode),
    }
    let who = cx.state.users.get(&u.id).or(cx.state.me.as_ref().filter(|m| m.id == u.id));
    let deco = who.and_then(|w| crate::overrides::effective_for(w, None).decoration);
    super::super::images::decoration_at(ui, cx.images, avatar, deco.as_ref(), false, 1.0);
    // Registered after the avatar widget so the whole row stays clickable.
    // A moderator drags the row onto another voice channel to move the member there.
    let draggable = server_menu::can_drag_voice(cx.state, guild_id, u.id);
    let resp = ui.interact(row, ui.make_persistent_id(("voice_user", u.id)), if draggable { Sense::click_and_drag() } else { Sense::click() });
    if draggable {
        resp.dnd_set_drag_payload(server_menu::VoiceDrag { guild_id, user_id: u.id });
        if resp.dragged() {
            server_menu::voice_drag_ghost(ui, &Pal::new(cx.theme), &u.name);
        }
    }
    let hovered = resp.hovered() && !resp.dragged();
    // The hover fill starts 8 px left of the avatar.
    let fill = row_chrome(ui, cx, bg_slot, row.with_min_x(row.left() + 20.0), resp.id, hovered, false, plate);

    let c = &cx.theme.colors;
    let size = cx.theme.font.size;
    let speak = super::super::motion::anim(ui.ctx(), resp.id.with("rc_speak"), cx.state.voice.speaking.contains(&u.id), 0.0, super::super::motion::FAST);
    if speak > 0.0 {
        ui.painter().circle_stroke(avatar.center(), 13.5, Stroke::new(2.0, presence_color(Presence::Online, c).gamma_multiply(speak)));
    }
    let bg = fill;
    let (muted, mark) = (c.text_muted.to_color32(), if u.by_server { c.danger } else { c.text_muted }.to_color32());
    let (mut right, cy) = (row.right() - ROW_INSET - 6.0, row.center().y);
    // Right to left, 4 px apart: "Live" tag, camera, deafened, muted.
    if u.live {
        let w = ui.painter().layout_no_wrap("Live".into(), bold(11.0), Color32::WHITE).size().x + 12.0;
        super::super::call::live_pill(ui.painter(), pos2(right - w, cy), crate::theme::Tokens::new(c).danger_fill);
        right -= w + 4.0;
    }
    for (on, icon, color) in [(u.video, Icon::Camera, muted), (u.deaf, Icon::Deafened, mark), (u.muted, Icon::MicOff, mark)] {
        if on {
            let r = Rect::from_min_max(pos2(right - 16.0, cy - 8.0), pos2(right, cy + 8.0));
            icons::paint(ui.painter(), icon, r, color, bg);
            right -= 20.0;
        }
    }
    let color = if hovered { c.text } else { c.text_muted }.to_color32();
    let text_left = avatar.right() + 8.0;
    let g = one_line(ui, u.name.as_str(), FontId::proportional(size - 1.0), color, right - 4.0 - text_left);
    // Their hang status, in what room the name leaves.
    let hang = crate::activity::hang::of_user(u.id).filter(|_| u.id != cx.state.me.as_ref().map_or(Id(0), |m| m.id)).or_else(|| cx.state.me.as_ref().filter(|m| m.id == u.id).and_then(|_| crate::activity::hang::current()).map(|h| h.text));
    let after = text_left + g.size().x + 8.0;
    if let Some(h) = hang.as_deref().filter(|_| right - 4.0 - after >= 40.0) {
        let hg = one_line(ui, h, FontId::proportional(size - 2.0), muted, right - 4.0 - after);
        ui.painter().galley(pos2(after, cy - hg.size().y / 2.0), hg, muted);
    }
    ui.painter().galley(pos2(text_left, cy - g.size().y / 2.0), g, color);

    let state = match (u.deaf, u.muted) {
        (true, _) => ", deafened",
        (false, true) => ", muted",
        _ => "",
    };
    let (live, video) = (if u.live { ", live" } else { "" }, if u.video { ", camera on" } else { "" });
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{}{state}{live}{video}{}", u.name, hang.as_deref().map_or(String::new(), |h| format!(", {h}")))));
    let at = (pos2(row.right() + 8.0, row.top()), Align2::LEFT_TOP);
    user_context_menu(&resp, cx, u.id, Some(guild_id), at);
    // A streamer: after the tooltip delay a thumbnail card (`voice_info::stream_card`).
    let resp = if u.live { resp.on_hover_ui(|ui| voice_info::stream_card(ui, cx, crate::voice::video::stream::stream_key(Some(guild_id), channel_id, u.id), &u.name)) } else { resp };
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        cx.view.open_profile_at(u.id, Some(guild_id), at);
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_top_fade_matches_the_band() {
        let s = Color32::from_rgb(20, 20, 30);
        let b = Color32::from_rgba_unmultiplied(200, 40, 40, 140);
        assert_eq!(band_under(s, None, 40.0), s);
        assert_eq!(band_under(s, Some(b), 0.0), s.blend(b));
        assert_eq!(band_under(s, Some(b), 150.0), s);
        assert_eq!(band_under(s, Some(b), 400.0), s);
        let mid = band_under(s, Some(b), 75.0);
        assert!(mid != s && mid != s.blend(b), "between: a weaker band");
    }

    #[test]
    fn listed_channels_follow_the_sidebar() {
        let snapshot = serde_json::from_str(include_str!("../../../tests/fixtures/home/cache/snapshot.json")).unwrap();
        let s = AppState::from_snapshot(snapshot);
        let mut view = ViewState::default();
        let rust = Id(1565443437363200006);
        let ids = |ns: &[u64]| ns.iter().map(|n| Id(1565443437363200000 + n)).collect::<Vec<_>>();
        assert_eq!(listed_channels(&s, &view, rust, &[]), ids(&[10, 11, 12, 14]));
        view.collapsed_categories.insert(Id(1565443437363200013));
        assert_eq!(listed_channels(&s, &view, rust, &[]), ids(&[10, 11, 12]));
        // A pinned channel leads the list and stays listed under a collapsed category.
        assert_eq!(listed_channels(&s, &view, rust, &ids(&[14])), ids(&[14, 10, 11, 12]));
    }

    #[test]
    fn hide_muted_keeps_the_open_channel() {
        let snap = serde_json::from_str(include_str!("../../../tests/fixtures/home/cache/snapshot.json")).unwrap();
        let mut s = AppState::from_snapshot(snap);
        let g = s.guilds[0].id;
        let ids = |s: &AppState| -> Vec<Id> {
            let mut items = s.sidebar_channels(g);
            drop_muted(s, &mut items);
            items.iter().map(|(SidebarItem::Category { id, .. } | SidebarItem::Channel { id })| *id).collect()
        };
        let all = ids(&s);
        // Mute the "Voice" category (its channel follows) and the open channel.
        let (voice_cat, open) = (Id(1565443437363200013), s.selected_channel.unwrap());
        let overrides = [voice_cat, open].map(|channel_id| crate::model::ChannelOverride { channel_id, muted: true, ..Default::default() });
        s.guild_settings.insert(Some(g), crate::model::GuildSettings { guild_id: Some(g), channel_overrides: overrides.to_vec(), ..Default::default() });
        let kept = ids(&s);
        assert!(kept.contains(&open));
        assert!(!kept.contains(&voice_cat) && !kept.contains(&Id(1565443437363200014)));
        assert_eq!(kept.len(), all.len() - 2);
    }

    #[test]
    fn a_limited_voice_channel_shows_n_over_limit_once_someone_is_in() {
        let snap = serde_json::from_str(include_str!("../../../tests/fixtures/home/cache/snapshot.json")).unwrap();
        let mut s = AppState::from_snapshot(snap);
        let lounge = Id(1565443437363200014);
        assert_eq!(limit_text(&s, lounge), None, "no limit");
        s.channels.get_mut(&lounge).unwrap().user_limit = Some(5);
        assert_eq!(limit_text(&s, lounge), None, "empty");
        s.voice_states.entry(lounge).or_default().insert(Id(7), Default::default());
        assert_eq!(limit_text(&s, lounge).as_deref(), Some("1/5"));
        assert!(!is_full("1/5") && is_full("5/5") && is_full("5/3"), "over the limit counts as full");
        s.channels.get_mut(&lounge).unwrap().user_limit = Some(0);
        assert_eq!(limit_text(&s, lounge), None, "0 = no limit");
    }
}
