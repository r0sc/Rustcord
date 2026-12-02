//! An app's buttons under its message: rows of up to five, in the app's colours (primary,
//! secondary, success, danger) and link buttons. A click is one `POST /interactions` on the
//! user's click (`ChatCommand::ComponentClick`); the app answers with an edit or a new message.
//! The clicked button stays dimmed for Discord's three seconds. Nothing here moves at rest.

use super::*;
mod v2;
use crate::backend::{ChatCommand, Command, ComponentClick};
use crate::model::{component_type as ct, Component};
use crate::state::chat::Click;
use crate::ui::markdown::link_guard as guard;

/// Gap between buttons and between rows.
const GAP: f32 = 8.0;

/// The rows of `msg`, drawn under its other parts. No rows, no space.
pub(super) fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message) {
    if cx.state.take_click_failure(msg.id) {
        cx.view.toast("This interaction failed", true);
    }
    for row in msg.component_rows() {
        row_of(ui, cx, lc, msg, row);
    }
    v2::show(ui, cx, lc, msg);
}

/// One action row: up to five buttons, or a select menu.
fn row_of(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, row: &Component) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        for c in row.components.iter().take(5) {
            match c.kind {
                ct::BUTTON => button_of(ui, cx, lc, msg, c),
                ct::STRING_SELECT | ct::USER_SELECT | ct::ROLE_SELECT | ct::MENTIONABLE_SELECT | ct::CHANNEL_SELECT => select_of(ui, cx, lc, msg, c),
                _ => {}
            }
        }
    });
}

/// Hash of what sets the height of the rows (the row cache).
pub(super) fn height_key(m: &Message) -> impl Hash + use<> {
    let rows = m.component_rows().count();
    let children: usize = m.component_rows().map(|r| r.components.len()).sum();
    let text: usize = m.component_rows().flat_map(|r| &r.components).map(|c| c.label.as_ref().map_or(0, String::len)).sum();
    (rows, children, text, v2::key(m))
}

/// Whether the browser may be sent to this address: web pages only.
pub(super) fn web_url(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    u.starts_with("https://") || u.starts_with("http://")
}

/// Where a premium button leads: the app's store page on Discord's own site (no payment here).
pub(super) fn store_url(app: Id, sku: Option<Id>) -> String {
    match sku {
        Some(s) => format!("https://discord.com/application-directory/{app}/store/{s}"),
        None => format!("https://discord.com/application-directory/{app}/store"),
    }
}

/// The app a message belongs to: its `application_id`, else its bot author.
pub(super) fn app_of(m: &Message) -> Id {
    m.application_id.unwrap_or(m.author.id)
}

/// The label of a button: a unicode emoji in front, room for a custom one (painted over it).
fn label_of(ui: &egui::Ui, c: &Component) -> (String, Option<Id>) {
    // Discord's schema gives a premium button no label of its own.
    let label = c.label.clone().filter(|l| !l.is_empty() || c.style != 6).unwrap_or_else(|| if c.style == 6 { "Store".into() } else { String::new() });
    let Some(e) = &c.emoji else { return (label, None) };
    if let Some(id) = e.id {
        return (format!("\u{2003}{label}"), Some(id));
    }
    match e.name.as_deref().filter(|n| has_emoji_glyph(ui, n)) {
        Some(n) if label.is_empty() => (n.to_owned(), None),
        Some(n) => (format!("{n} {label}"), None),
        None => (label, None),
    }
}

fn button_of(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, c: &Component) {
    let pal = lc.pal;
    let waiting = c.custom_id.as_deref().and_then(|id| cx.state.click_wait_left(msg.id, id));
    if let Some(left) = waiting {
        ui.ctx().request_repaint_after(left);
    }
    let (label, custom_emoji) = label_of(ui, c);
    let enabled = !c.disabled && waiting.is_none();
    let link = c.style == 5 && c.url.is_some();
    let premium = c.style == 6;
    let kind = match c.style {
        1 => Btn::Primary,
        3 => Btn::Positive,
        4 => Btn::Danger,
        _ => Btn::Secondary,
    };
    let outward = link || premium;
    // A link leaves the app: room for the arrow icon at the right, in the same fill as the others.
    let shown = if outward { format!("{label}\u{2003}\u{2003}") } else { label };
    let resp = button(ui, &pal, kind, &shown, enabled);
    if outward {
        let at = Rect::from_center_size(pos2(resp.rect.right() - 16.0 - 8.0, resp.rect.center().y), Vec2::splat(16.0));
        icons::paint(ui.painter(), Icon::External, at, if enabled { pal.text } else { pal.muted }, Color32::TRANSPARENT);
    }
    if let Some(id) = custom_emoji
        && let Some(tex) = emoji_texture(ui, cx.images, id, None)
    {
        let at = Rect::from_center_size(pos2(resp.rect.left() + 16.0 + 9.0, resp.rect.center().y), Vec2::splat(18.0));
        Image::from_texture(tex).paint_at(ui, at);
    }
    let resp = match (link, premium, waiting.is_some()) {
        (true, _, _) => resp.on_hover_text(c.url.clone().unwrap_or_default()),
        (_, true, _) => resp.on_hover_text("Opens this app's page on Discord"),
        (_, _, true) => resp.on_hover_text(format!("Waiting for {}", msg.author.display_name())),
        _ => resp,
    };
    // A link button's label is not its address: it asks first like a masked link (markdown/link_guard.rs).
    if link {
        guard::dialog(ui.ctx(), cx);
    }
    if !resp.clicked() {
        return;
    }
    if link {
        if let Some(url) = c.url.as_deref().filter(|u| web_url(u)) {
            if guard::trusted(&cx.settings.trusted_domains, url) {
                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
            } else {
                guard::ask(ui.ctx(), url);
            }
        }
    } else if premium {
        ui.ctx().open_url(egui::OpenUrl::new_tab(store_url(app_of(msg), c.sku_id)));
    } else {
        send(cx, lc, msg, c, None);
    }
}

/// The click goes out once. `values` are a menu's choices.
pub(super) fn send(cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, c: &Component, values: Option<Vec<String>>) {
    let Some(custom_id) = c.custom_id.clone() else { return };
    let session_id = cx.state.rpc.session_id.clone();
    if session_id.is_empty() {
        cx.view.toast("Not connected", true);
        return;
    }
    let nonce = super::super::composer::new_nonce();
    let click = ComponentClick {
        guild_id: lc.guild_id,
        channel_id: lc.ch,
        message_id: msg.id,
        message_flags: msg.flags,
        application_id: app_of(msg),
        session_id,
        nonce: nonce.clone(),
        custom_id: custom_id.clone(),
        component_type: c.kind,
        values,
    };
    cx.cmd.send(Command::Chat(ChatCommand::ComponentClick(click)));
    cx.state.start_click(Click { nonce, message_id: msg.id, custom_id, since: std::time::Instant::now() });
}

// ---- select menus

/// Widest a menu grows.
const MENU_W: f32 = 420.0;
/// Entries listed at once (a big server has thousands; narrow them with the search).
const LISTED: usize = 200;
/// A list longer than this gets a search box.
const SEARCHABLE: usize = 8;

/// One entry of a menu.
struct Opt {
    value: String,
    label: String,
    desc: Option<String>,
    /// A custom emoji of the option, painted in front of the label.
    emoji: Option<Id>,
}

fn opt(value: impl ToString, label: impl Into<String>) -> Opt {
    Opt { value: value.to_string(), label: label.into(), desc: None, emoji: None }
}

/// Members the client knows of in this chat: the loaded member list, or the people of a DM.
fn member_opts(state: &crate::state::AppState, lc: &Lcx) -> Vec<Opt> {
    use crate::model::MemberListItem;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut add = |id: Id, name: &str| {
        if seen.insert(id) {
            out.push(opt(id.0, name));
        }
    };
    match lc.guild_id {
        Some(g) => {
            for it in state.member_lists.get(&g).map_or(&[][..], |l| &l.items[..]) {
                if let MemberListItem::Member { member, .. } = it
                    && let Some(u) = &member.user
                {
                    add(u.id, member.nick.as_deref().unwrap_or_else(|| u.display_name()));
                }
            }
        }
        None => {
            for id in state.channels.get(&lc.ch).map_or(&[][..], |c| &c.recipient_ids[..]) {
                if let Some(u) = state.users.get(id) {
                    add(u.id, u.display_name());
                }
            }
        }
    }
    // Who wrote here, and whom a name search found.
    for m in state.messages.get(&lc.ch).map_or(&[][..], |l| &l.msgs[..]) {
        add(m.author.id, m.member.as_ref().and_then(|m| m.nick.as_deref()).unwrap_or_else(|| m.author.display_name()));
    }
    for m in state.chat.member_search.iter().filter(|s| Some(s.guild_id) == lc.guild_id).flat_map(|s| &s.members) {
        if let Some(u) = &m.user {
            add(u.id, m.nick.as_deref().unwrap_or_else(|| u.display_name()));
        }
    }
    if let Some(me) = &state.me {
        add(me.id, me.display_name());
    }
    out
}

fn role_opts(state: &crate::state::AppState, lc: &Lcx) -> Vec<Opt> {
    let Some(g) = lc.guild_id.and_then(|g| state.guild(g)) else { return Vec::new() };
    let mut roles: Vec<_> = g.roles.iter().filter(|r| r.id != g.id).collect();
    roles.sort_by_key(|r| std::cmp::Reverse(r.position));
    roles.into_iter().map(|r| opt(r.id.0, r.name.clone())).collect()
}

fn channel_opts(state: &crate::state::AppState, lc: &Lcx, kinds: &[u8]) -> Vec<Opt> {
    use crate::state::SidebarItem;
    let Some(g) = lc.guild_id else { return Vec::new() };
    let wanted = |k: u8| kinds.is_empty() || kinds.contains(&k);
    // The sidebar's own order and its View Channel filter.
    state
        .sidebar_channels(g)
        .into_iter()
        .filter_map(|it| match it {
            SidebarItem::Category { id, name } => wanted(channel_type::GUILD_CATEGORY).then(|| opt(id.0, name)),
            SidebarItem::Channel { id } => {
                let c = state.channels.get(&id).filter(|c| wanted(c.kind))?;
                let prefix = if matches!(c.kind, channel_type::GUILD_VOICE | channel_type::GUILD_STAGE_VOICE) { "" } else { channel_prefix(c.kind) };
                Some(opt(id.0, format!("{prefix}{}", state.channel_name(id))))
            }
        })
        .collect()
}

/// What a menu lists: its own options, or what the server has.
fn options_of(ui: &egui::Ui, state: &crate::state::AppState, lc: &Lcx, c: &Component) -> Vec<Opt> {
    match c.kind {
        ct::USER_SELECT => member_opts(state, lc),
        ct::ROLE_SELECT => role_opts(state, lc),
        ct::MENTIONABLE_SELECT => {
            let mut v = role_opts(state, lc);
            v.extend(member_opts(state, lc));
            v
        }
        ct::CHANNEL_SELECT => channel_opts(state, lc, &c.channel_types),
        _ => c
            .options
            .iter()
            .map(|o| {
                // A unicode emoji goes in front of the label; a custom one is painted there.
                let glyph = o.emoji.as_ref().filter(|e| e.id.is_none()).and_then(|e| e.name.as_deref()).filter(|n| has_emoji_glyph(ui, n));
                Opt { value: o.value.clone(), label: glyph.map_or_else(|| o.label.clone(), |g| format!("{g} {}", o.label)), desc: o.description.clone().filter(|d| !d.is_empty()), emoji: o.emoji.as_ref().and_then(|e| e.id) }
            })
            .collect(),
    }
}

/// What a menu shows chosen when nobody chose yet.
fn defaults_of(c: &Component) -> Vec<String> {
    if c.kind == ct::STRING_SELECT {
        c.options.iter().filter(|o| o.default).map(|o| o.value.clone()).collect()
    } else {
        c.default_values.iter().map(|d| d.id.0.to_string()).collect()
    }
}

/// (fewest, most) values: Discord's defaults are one and one, at most 25.
pub(super) fn bounds(c: &Component) -> (usize, usize) {
    let max = c.max_values.unwrap_or(1).clamp(1, 25) as usize;
    ((c.min_values.unwrap_or(1) as usize).min(max), max)
}

/// `chosen` with `value` flipped: a menu that takes one value replaces it, one that takes
/// several adds up to `max` and removes freely.
pub(super) fn toggled(chosen: &[String], value: &str, max: usize) -> Vec<String> {
    if max == 1 {
        return vec![value.to_owned()];
    }
    if chosen.iter().any(|c| c == value) {
        return chosen.iter().filter(|c| *c != value).cloned().collect();
    }
    let mut v = chosen.to_vec();
    if v.len() < max {
        v.push(value.to_owned());
    }
    v
}

/// Do two choices hold the same values?
fn same_set(a: &[String], b: &[String]) -> bool {
    a.len() == b.len() && a.iter().all(|x| b.contains(x))
}

/// One row of an open menu: 32 px (44 with a description), a check box for menus that take
/// several values, a check mark at the right for the chosen one of the others.
fn option_row(ui: &mut egui::Ui, images: &mut images::ImageCache, pal: &Pal, o: &Opt, on: bool, multi: bool, room: bool) -> egui::Response {
    let h = if o.desc.is_some() { 44.0 } else { 32.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(200.0), h), Sense::click());
    let resp = resp.on_hover_cursor(if room || on { CursorIcon::PointingHand } else { CursorIcon::NotAllowed });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &o.label));
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let p = ui.painter();
    if resp.hovered() || resp.has_focus() {
        p.rect_filled(rect, pal.radius, pal.tk.hover);
    } else if on && !multi {
        p.rect_filled(rect, pal.radius, pal.tk.selected);
    }
    let mut x = rect.left() + 8.0;
    if multi {
        paint_checkbox(p, &pal.tk, Rect::from_min_size(pos2(x, rect.center().y - 8.0), Vec2::splat(16.0)), on, 4.0);
        x += 24.0;
    }
    let color = if room || on { pal.text } else { pal.muted };
    if let Some(id) = o.emoji {
        if let Some(tex) = emoji_texture(ui, images, id, None) {
            let at = Rect::from_center_size(pos2(x + 9.0, rect.center().y), Vec2::splat(18.0));
            Image::from_texture(tex).tint(if room || on { Color32::WHITE } else { Color32::WHITE.gamma_multiply(0.5) }).paint_at(ui, at);
        }
        x += 26.0;
    }
    let width = rect.right() - x - 28.0;
    let g = p.layout(o.label.clone(), FontId::proportional(pal.ui()), color, width);
    let top = match &o.desc {
        Some(_) => rect.top() + 4.0,
        None => rect.center().y - g.size().y / 2.0,
    };
    let below = top + g.size().y;
    p.galley(pos2(x, top), g, color);
    if let Some(d) = &o.desc {
        let g = p.layout(d.clone(), FontId::proportional(pal.meta()), pal.muted, width);
        p.galley(pos2(x, below), g, pal.muted);
    }
    if on && !multi {
        icons::paint(p, Icon::Check, Rect::from_center_size(pos2(rect.right() - 16.0, rect.center().y), Vec2::splat(16.0)), pal.text, Color32::TRANSPARENT);
    }
    resp
}

fn select_of(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message, c: &Component) {
    let Some(custom) = c.custom_id.clone() else { return };
    let pal = lc.pal;
    let waiting = cx.state.click_wait_left(msg.id, &custom);
    if let Some(left) = waiting {
        ui.ctx().request_repaint_after(left);
    }
    let opts = options_of(ui, cx.state, lc, c);
    let (min, max) = bounds(c);
    let multi = max > 1;
    let defaults = defaults_of(c);
    let key = egui::Id::unique("rc_select").with((msg.id.0, &custom));
    let open_key = key.with("open");
    // The frame it was last open in: a menu whose row was not drawn since (another channel, scrolled
    // away) was abandoned, and its choices are never sent.
    let frame = ui.ctx().cumulative_frame_nr();
    let was_open = ui.data(|d| d.get_temp::<u64>(open_key)).is_some_and(|f| frame.saturating_sub(f) <= 1);
    // What is picked lives here while the menu is open or an answer is awaited; then the app's own
    // defaults show again.
    let mut chosen: Vec<String> = if was_open || waiting.is_some() { ui.data(|d| d.get_temp(key)).unwrap_or_else(|| defaults.clone()) } else { defaults.clone() };
    // An entity not loaded (a role or member of the defaults) shows its id rather than nothing.
    let lone_emoji = (chosen.len() == 1).then(|| opts.iter().find(|o| o.value == chosen[0]).and_then(|o| o.emoji)).flatten();
    let names: Vec<&str> = chosen.iter().filter_map(|v| opts.iter().find(|o| &o.value == v).map(|o| o.label.as_str()).or((c.kind != ct::STRING_SELECT).then_some(v.as_str()))).collect();
    let text: egui::WidgetText = if names.is_empty() {
        RichText::new(c.placeholder.clone().filter(|p| !p.is_empty()).unwrap_or_else(|| "Make a selection".into())).color(pal.muted).into()
    } else if lone_emoji.is_some() {
        // A single choice with a custom emoji: 24 px of room at the left (the 18 px emoji painted
        // over it below, then a gap), so the label never runs under it.
        let mut job = egui::text::LayoutJob::simple_singleline(names.join(", "), egui::TextStyle::Button.resolve(ui.style()), pal.text);
        job.sections[0].leading_space = 24.0;
        job.into()
    } else {
        RichText::new(names.join(", ")).color(pal.text).into()
    };
    let mut send_now: Option<Vec<String>> = None;
    let mut open_now = false;
    let mut typed = String::new();
    let search_id = key.with("search");
    ui.add_enabled_ui(!c.disabled && waiting.is_none(), |ui| {
        let r = egui::ComboBox::from_id_salt(key)
            .width(MENU_W.min(ui.available_width()))
            .selected_text(text)
            .icon(super::super::user_settings::combo_icon)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                ui.set_min_width(240.0);
                let mut q: String = if opts.len() > SEARCHABLE { ui.data(|d| d.get_temp(search_id)).unwrap_or_default() } else { String::new() };
                if opts.len() > SEARCHABLE {
                    ui.add(egui::TextEdit::singleline(&mut q).hint_text("Search").desired_width(f32::INFINITY));
                    ui.data_mut(|d| d.insert_temp(search_id, q.clone()));
                }
                let q = q.trim().to_lowercase();
                typed.clone_from(&q);
                egui::ScrollArea::vertical().max_height(280.0).auto_shrink([true, true]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let shown = opts.iter().filter(|o| q.is_empty() || o.label.to_lowercase().contains(&q)).take(LISTED);
                    for o in shown {
                        let on = chosen.contains(&o.value);
                        let room = on || !multi || chosen.len() < max;
                        if option_row(ui, cx.images, &pal, o, on, multi, room).clicked() && (room || !multi) {
                            chosen = toggled(&chosen, &o.value, max);
                            if !multi {
                                send_now = Some(chosen.clone());
                                ui.close();
                            }
                        }
                    }
                    if opts.is_empty() {
                        ui.label(RichText::new("Nothing to choose from").color(pal.muted));
                    }
                });
            });
        open_now = r.inner.is_some();
        if let Some(id) = lone_emoji
            && let Some(tex) = emoji_texture(ui, cx.images, id, None)
        {
            let at = Rect::from_center_size(pos2(r.response.rect.left() + ui.spacing().button_padding.x + 9.0, r.response.rect.center().y), Vec2::splat(18.0));
            Image::from_texture(tex).paint_at(ui, at);
        }
    });
    // Beyond the loaded members: op 8 on the user's own typing, once per text.
    if let Some(g) = lc.guild_id.filter(|_| matches!(c.kind, ct::USER_SELECT | ct::MENTIONABLE_SELECT) && !typed.is_empty()) {
        let asked = key.with("asked");
        if ui.data(|d| d.get_temp::<String>(asked)).as_deref() != Some(typed.as_str()) {
            if cx.state.need_member_search(g, &typed, 25) {
                cx.cmd.send(Command::Chat(ChatCommand::SearchMembers { guild_id: g, query: typed.clone(), limit: 25 }));
            }
            ui.data_mut(|d| d.insert_temp(asked, typed.clone()));
        }
    }
    if multi && was_open && !open_now && !same_set(&chosen, &defaults) {
        if chosen.len() >= min {
            send_now = Some(chosen.clone());
        } else {
            cx.view.toast(format!("Choose at least {min}"), true);
        }
    }
    ui.data_mut(|d| {
        if open_now {
            d.insert_temp(open_key, frame);
        } else {
            d.remove_temp::<u64>(open_key);
        }
        if open_now || send_now.is_some() {
            d.insert_temp(key, chosen.clone());
        } else {
            d.remove_temp::<Vec<String>>(key);
        }
    });
    if let Some(values) = send_now {
        send(cx, lc, msg, c, Some(values));
    }
}

/// `RUSTCORD_MSG_DEMO=components` (offline only): app messages with buttons in every style.
pub(super) fn demo(cx: &mut UiCx<'_>, ch: Id, demo: impl Fn(&str) -> bool) {
    v2::demo(cx, ch, &demo);
    super::media::apps::demo(cx, ch, &demo);
    if !demo("components") || !crate::config::offline_mode() {
        return;
    }
    let author = super::super::forward::demo_author(cx.state);
    let guild_id = cx.state.channels.get(&ch).and_then(|c| c.guild_id);
    let Some(list) = cx.state.messages.get_mut(&ch) else { return };
    let Some(newest) = list.msgs.last().map(|m| (m.id, m.timestamp.clone())) else { return };
    let btn = |style: u8, label: &str, custom: Option<&str>, url: Option<&str>, disabled: bool| Component {
        kind: ct::BUTTON,
        style,
        label: Some(label.into()),
        custom_id: custom.map(Into::into),
        url: url.map(Into::into),
        disabled,
        ..Default::default()
    };
    let row = |children: Vec<Component>| Component { kind: ct::ACTION_ROW, components: children, ..Default::default() };
    let mut with_emoji = btn(2, "Celebrate", Some("party"), None, false);
    with_emoji.emoji = Some(crate::model::Emoji { name: Some("🎉".into()), ..Default::default() });
    let rows = vec![
        row(vec![btn(1, "Approve", Some("approve"), None, false), btn(2, "Later", Some("later"), None, false), btn(3, "Ship it", Some("ship"), None, false), btn(4, "Reject", Some("reject"), None, false), with_emoji]),
        row(vec![btn(5, "Open the docs", None, Some("https://doc.rust-lang.org/book/"), false), btn(1, "Already used", Some("used"), None, true), Component { label: None, ..btn(6, "", None, None, false) }]),
    ];
    let m = Message {
        id: Id(newest.0.0 + (1 << 22)),
        channel_id: ch,
        guild_id,
        author,
        content: "Release 0.9 is ready. What should happen with it?".into(),
        timestamp: newest.1.clone(),
        components: rows,
        ..Message::default()
    };
    let (id, author) = (Id(m.id.0 + (1 << 22)), m.author.clone());
    list.msgs.push(m);
    let sopt = |label: &str, value: &str, desc: Option<&str>, default: bool| crate::model::SelectOption { label: label.into(), value: value.into(), description: desc.map(Into::into), default, ..Default::default() };
    let menu = |kind: u8, custom: &str, placeholder: &str, max: u32| Component { kind, custom_id: Some(custom.into()), placeholder: Some(placeholder.into()), max_values: Some(max), ..Default::default() };
    let mut colour = menu(ct::STRING_SELECT, "colour", "Pick a colour", 1);
    colour.options = vec![sopt("Orange", "o", Some("Like the crab"), true), sopt("Blue", "b", None, false), sopt("Green", "g", Some("Go"), false)];
    // A custom emoji (offline it has no picture: the room for it shows).
    colour.options[0].emoji = Some(crate::model::Emoji { id: Some(Id(7_700_000_000_000_001)), name: Some("ferris".into()), ..Default::default() });
    let mut tags = menu(ct::STRING_SELECT, "tags", "Choose up to three tags", 3);
    tags.options = vec![sopt("Bug", "bug", None, true), sopt("Idea", "idea", None, false), sopt("Question", "q", Some("Needs an answer"), false), sopt("Docs", "docs", None, false)];
    let rows = vec![row(vec![colour]), row(vec![tags]), row(vec![menu(ct::ROLE_SELECT, "role", "Pick a role", 1)]), row(vec![menu(ct::CHANNEL_SELECT, "chan", "Pick a channel", 1)]), row(vec![menu(ct::USER_SELECT, "who", "Pick people", 2)])];
    list.msgs.push(Message { id, channel_id: ch, guild_id, author, content: "A few questions:".into(), timestamp: newest.1.clone(), components: rows, ..Message::default() });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_pages_open() {
        assert!(web_url("https://example.com/a"));
        assert!(web_url("  HTTP://example.com"));
        assert!(!web_url("file:///c:/windows"));
        assert!(!web_url("javascript:alert(1)"));
        assert!(!web_url("discord://-/channels/1"));
    }

    #[test]
    fn a_premium_button_leads_to_the_stores_page_on_discord() {
        assert_eq!(store_url(Id(5), None), "https://discord.com/application-directory/5/store");
        assert_eq!(store_url(Id(5), Some(Id(9))), "https://discord.com/application-directory/5/store/9");
    }

    #[test]
    fn a_menu_takes_one_value_or_up_to_its_maximum() {
        let none: Vec<String> = Vec::new();
        assert_eq!(toggled(&["a".into()], "b", 1), vec!["b"], "one value is replaced");
        assert_eq!(toggled(&none, "a", 2), vec!["a"]);
        assert_eq!(toggled(&["a".into()], "b", 2), vec!["a", "b"]);
        assert_eq!(toggled(&["a".into(), "b".into()], "c", 2), vec!["a", "b"], "no more than the maximum");
        assert_eq!(toggled(&["a".into(), "b".into()], "a", 2), vec!["b"], "a chosen one can always go");
    }

    #[test]
    fn bounds_follow_discords_defaults_and_cap() {
        let c = |min, max| Component { min_values: min, max_values: max, ..Default::default() };
        assert_eq!(bounds(&c(None, None)), (1, 1));
        assert_eq!(bounds(&c(Some(0), Some(5))), (0, 5));
        assert_eq!(bounds(&c(Some(9), Some(3))), (3, 3), "never more required than allowed");
        assert_eq!(bounds(&c(None, Some(99))), (1, 25));
    }

    #[test]
    fn defaults_come_from_the_options_or_the_default_values() {
        let mut c = Component { kind: ct::STRING_SELECT, options: vec![crate::model::SelectOption { value: "a".into(), default: true, ..Default::default() }, crate::model::SelectOption { value: "b".into(), ..Default::default() }], ..Default::default() };
        assert_eq!(defaults_of(&c), vec!["a"]);
        c.kind = ct::ROLE_SELECT;
        c.default_values = vec![crate::model::DefaultValue { id: Id(7), kind: "role".into() }];
        assert_eq!(defaults_of(&c), vec!["7"]);
        assert!(same_set(&["a".into(), "b".into()], &["b".into(), "a".into()]));
        assert!(!same_set(&["a".into()], &["b".into()]));
    }

    #[test]
    fn the_app_is_the_application_id_or_the_bot() {
        let mut m = Message { author: crate::model::User { id: Id(3), ..Default::default() }, ..Default::default() };
        assert_eq!(app_of(&m), Id(3));
        m.application_id = Some(Id(8));
        assert_eq!(app_of(&m), Id(8));
    }
}
