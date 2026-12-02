use super::*;
use crate::ui::threads::ARCHIVE_AFTER;

mod forum;
mod voice;

/// Slowmode presets (seconds).
pub(in crate::ui) const SLOWMODE: [(u32, &str); 14] = [
    (0, "Off"),
    (5, "5s"),
    (10, "10s"),
    (15, "15s"),
    (30, "30s"),
    (60, "1m"),
    (120, "2m"),
    (300, "5m"),
    (600, "10m"),
    (900, "15m"),
    (1800, "30m"),
    (3600, "1h"),
    (7200, "2h"),
    (21_600, "6h"),
];

/// New threads hide after three days unless the channel says otherwise (Discord's default).
const DEFAULT_ARCHIVE: u32 = 4320;

/// Whether the announcement switch is shown: on an announcement channel (to go back), or on a
/// text channel of a community server (the only ones with a rules channel).
fn announcement_switch(kind: u8, community: bool) -> bool {
    kind == ct::GUILD_ANNOUNCEMENT || (kind == ct::GUILD_TEXT && community)
}

/// Where a channel kind's permissions apply (`T` / `V` of `PERMS`); categories both.
pub(super) fn scope(kind: u8) -> u8 {
    match kind {
        ct::GUILD_VOICE | ct::GUILD_STAGE_VOICE => V,
        ct::GUILD_CATEGORY => T | V,
        _ => T,
    }
}

pub(super) fn channel_overview(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id, channel_id: Id) {
    settled(cx);
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let state = &*cx.state;
    let Some(ch) = state.channels.get(&channel_id) else { return };
    let check = state.account_check(&AccountCommand::UpdateChannel { channel_id, patch: ChannelPatch::default() });
    let can = check.is_ok();
    let category = ch.kind == ct::GUILD_CATEGORY;
    let text_like = matches!(ch.kind, ct::GUILD_TEXT | ct::GUILD_ANNOUNCEMENT | ct::GUILD_FORUM | ct::GUILD_MEDIA);
    let s = &mut cx.view.server_settings_ui;
    page_title(ui, theme, "Overview");
    if let Err(why) = check {
        hint(ui, theme, why);
    }
    let saved_name = ch.name.clone().unwrap_or_default();
    field_label(ui, theme, if category { "Category name" } else { "Channel name" });
    text_field(ui, &mut s.channel.name, &saved_name, 100, 1, can);
    if text_like && let Some(n) = s.channel.name.take() {
        // Shown as Discord stores them: lowercase, dashes.
        set(&mut s.channel.name, saved_name.clone(), n.to_lowercase().replace(' ', "-"));
    }
    if text_like {
        field_label(ui, theme, "Channel topic");
        let limit = if matches!(ch.kind, ct::GUILD_FORUM | ct::GUILD_MEDIA) { 4096 } else { 1024 };
        text_field(ui, &mut s.channel.topic, ch.topic.as_deref().unwrap_or(""), limit, 3, can);
    }
    if !category && ch.kind != ct::GUILD_ANNOUNCEMENT {
        field_label(ui, theme, "Slowmode");
        let mut v = s.channel.slowmode.unwrap_or(ch.rate_limit_per_user);
        if ui.add_enabled_ui(can, |ui| choice(ui, "rc_slowmode", &mut v, &SLOWMODE)).inner {
            set(&mut s.channel.slowmode, ch.rate_limit_per_user, v);
        }
        hint(ui, theme, "How long members wait between messages.");
    }
    if text_like {
        let forum = matches!(ch.kind, ct::GUILD_FORUM | ct::GUILD_MEDIA);
        let post = if forum { "posts" } else { "threads" };
        field_label(ui, theme, "Hide after inactivity");
        let saved = ch.default_auto_archive_duration.unwrap_or(DEFAULT_ARCHIVE);
        let mut v = s.channel.default_auto_archive_duration.unwrap_or(saved);
        if ui.add_enabled_ui(can, |ui| choice(ui, "rc_default_archive", &mut v, &ARCHIVE_AFTER)).inner {
            set(&mut s.channel.default_auto_archive_duration, saved, v);
        }
        hint(ui, theme, &format!("New {post} hide from the list after this long without messages."));
        if ch.kind != ct::GUILD_ANNOUNCEMENT {
            field_label(ui, theme, if forum { "Slowmode in posts" } else { "Slowmode in threads" });
            let saved = ch.default_thread_rate_limit_per_user.unwrap_or(0);
            let mut v = s.channel.default_thread_slowmode.unwrap_or(saved);
            if ui.add_enabled_ui(can, |ui| choice(ui, "rc_thread_slowmode", &mut v, &SLOWMODE)).inner {
                set(&mut s.channel.default_thread_slowmode, saved, v);
            }
            hint(ui, theme, &format!("How long members wait between messages in new {post}."));
        }
        if forum {
            forum::rows(ui, &pal, theme, ch, state.guild(guild_id).map_or(&[][..], |g| &g.emojis), s, can);
        }
    }
    let mut fetch_regions = false;
    if matches!(ch.kind, ct::GUILD_VOICE | ct::GUILD_STAGE_VOICE) {
        let tier = state.guild(guild_id).map_or(0, |g| g.premium_tier);
        if voice::rows(ui, theme, ch, tier, s, can) {
            fetch_regions = true;
        }
    }
    if !category {
        ui.add_space(12.0);
        hairline(ui, &pal);
        let nsfw = s.channel.nsfw.unwrap_or(ch.nsfw);
        if let Some(v) = switch_row(ui, &pal, "Age-restricted channel", "Members confirm they are of age before they can view it.", nsfw, can) {
            set(&mut s.channel.nsfw, ch.nsfw, v);
        }
        if announcement_switch(ch.kind, state.guild(guild_id).is_some_and(|g| g.rules_channel_id.is_some())) {
            let on = s.channel.kind.unwrap_or(ch.kind) == ct::GUILD_ANNOUNCEMENT;
            let tip = "Members of other servers can follow this channel to get its messages in their own.";
            if let Some(v) = switch_row(ui, &pal, "Announcement channel", tip, on, can) {
                set(&mut s.channel.kind, ch.kind, if v { ct::GUILD_ANNOUNCEMENT } else { ct::GUILD_TEXT });
            }
        }
        field_label(ui, theme, "Category");
        let mut cats: Vec<_> = state.channels.values().filter(|c| c.guild_id == Some(guild_id) && c.kind == ct::GUILD_CATEGORY).collect();
        cats.sort_by_key(|c| (c.position, c.id));
        let parent = s.channel.parent_id.unwrap_or(ch.parent_id);
        let name_of = |p: Option<Id>| p.map_or_else(|| "No category".to_owned(), |p| state.channel_name(p));
        ui.add_enabled_ui(can, |ui| {
            egui::ComboBox::from_id_salt("rc_channel_parent").selected_text(name_of(parent)).width(ui.available_width().min(400.0)).icon(super::super::user_settings::combo_icon).show_ui(ui, |ui| {
                for p in std::iter::once(None).chain(cats.iter().map(|c| Some(c.id))) {
                    if ui.selectable_label(parent == p, name_of(p)).clicked() {
                        set(&mut s.channel.parent_id, ch.parent_id, p);
                    }
                }
            });
        });
    }
    let dirty = s.channel != ChannelPatch::default();
    let name_ok = s.channel.name.as_ref().is_none_or(|n| !n.trim().is_empty());
    let patch = s.channel.clone();
    let mut acts = Vec::new();
    if fetch_regions {
        acts.push(Act::Send(AccountCommand::FetchVoiceRegions));
    }
    match save_bar(ui, cx, dirty, (!name_ok).then_some("A channel needs a name.")) {
        Some(true) => acts.push(Act::Save(AccountCommand::UpdateChannel { channel_id, patch })),
        Some(false) => reset(cx),
        None => {}
    }
    apply(cx, guild_id, acts);
}

/// Deny / inherit / allow as three joined 28×24 buttons (a 1 px `edge` around them; the picked
/// one filled: `danger_fill` deny, `selected` inherit, `positive_fill` allow; the tooltip says
/// which). Some(new) when clicked.
pub(super) fn tristate(ui: &mut egui::Ui, pal: &Pal, value: i8) -> Option<i8> {
    let (rect, resp) = ui.allocate_exact_size(vec2(84.0, 24.0), Sense::hover());
    let r = (pal.radius / 2).max(2);
    ui.painter().rect_stroke(rect, r, Stroke::new(1.0, pal.tk.edge), egui::StrokeKind::Inside);
    let mut out = None;
    for (i, (v, color, tip)) in [(-1i8, pal.danger, "Deny"), (0, pal.muted, "Inherit"), (1, pal.tk.positive_text, "Allow")].into_iter().enumerate() {
        let r = Rect::from_min_size(rect.min + vec2(28.0 * i as f32, 0.0), vec2(28.0, 24.0));
        let b = ui.interact(r, resp.id.with(i), Sense::click());
        let on = value == v;
        let fill = match (on, v) {
            (true, 0) => pal.tk.selected,
            (true, -1) => pal.tk.danger_fill,
            (true, _) => pal.tk.positive_fill,
            (false, _) if b.hovered() && ui.is_enabled() => pal.tk.hover,
            _ => Color32::TRANSPARENT,
        };
        ui.painter().rect_filled(r.shrink(1.0), 3, fill);
        let on_label = if v == -1 { pal.tk.danger_label } else { pal.tk.positive_label };
        let fg = if on && v != 0 { on_label } else if ui.is_enabled() { color } else { color.gamma_multiply(0.4) };
        // Painted: the fonts lack a matching ✕.
        let (c, st) = (r.center(), Stroke::new(1.6, fg));
        match v {
            -1 => {
                ui.painter().line_segment([c + vec2(-4.0, -4.0), c + vec2(4.0, 4.0)], st);
                ui.painter().line_segment([c + vec2(-4.0, 4.0), c + vec2(4.0, -4.0)], st);
            }
            0 => {
                ui.painter().line_segment([c + vec2(-3.0, 5.0), c + vec2(3.0, -5.0)], st);
            }
            _ => {
                ui.painter().add(egui::Shape::line(vec![c + vec2(-5.0, 0.0), c + vec2(-1.5, 3.5), c + vec2(5.0, -4.0)], st));
            }
        }
        b.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), on, tip));
        if b.on_hover_text(tip).clicked() {
            out = Some(v);
        }
    }
    out
}

/// Overwrites compared as sets: their order and all-zero entries don't count.
pub(super) fn same_overwrites(a: &[Overwrite], b: &[Overwrite]) -> bool {
    let norm = |v: &[Overwrite]| {
        let mut k: Vec<_> = v.iter().filter(|o| o.allow.0 | o.deny.0 != 0).map(|o| (o.id.0, o.kind, o.allow.0, o.deny.0)).collect();
        k.sort_unstable();
        k
    };
    norm(a) == norm(b)
}

/// Edit Channel > Permissions: the overwrite targets (@everyone, roles, members; "+" adds a
/// role) and deny / inherit / allow per permission of the selected one.
pub(super) fn channel_permissions(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id, channel_id: Id) {
    let removing = cx.view.server_settings_ui.op.is_some_and(|op| op.kind == OpKind::DeletePermissionOverwrite);
    if settled(cx).is_some() && removing {
        // Its overwrite is gone: back to @everyone.
        cx.view.server_settings_ui.target = None;
    }
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let state = &*cx.state;
    let (Some(ch), Some(g)) = (state.channels.get(&channel_id), state.guild(guild_id)) else { return };
    let manage = state.account_check(&AccountCommand::DeletePermissionOverwrite { channel_id, target_id: guild_id });
    let s = &mut cx.view.server_settings_ui;
    let mut acts = Vec::new();
    page_title(ui, theme, "Channel permissions");
    if let Err(why) = manage {
        hint(ui, theme, why);
    }
    // Under a category: does this channel still follow it?
    if ch.kind != ct::GUILD_CATEGORY
        && let Some(cat) = ch.parent_id.and_then(|p| state.channels.get(&p)).filter(|c| c.kind == ct::GUILD_CATEGORY)
    {
        let cat_name = cat.name.clone().unwrap_or_default();
        let synced = same_overwrites(&ch.permission_overwrites, &cat.permission_overwrites);
        let sync = AccountCommand::SyncChannelPermissions { channel_id, overwrites: cat.permission_overwrites.clone() };
        ui.horizontal(|ui| {
            if synced {
                hint(ui, theme, &format!("Synced with {cat_name}"));
            } else {
                hint(ui, theme, &format!("Permissions differ from {cat_name}"));
                let allowed = state.account_check(&sync);
                let mut b = button(ui, &pal, Btn::Secondary, "Sync now", allowed.is_ok());
                if let Err(why) = allowed {
                    b = b.on_disabled_hover_text(why);
                }
                if b.on_hover_text("Use the category's permissions here").clicked() {
                    let body = "This channel's own permissions are replaced by the category's.".to_owned();
                    acts.push(Act::Ask { title: format!("Sync with {cat_name}?"), body, button: "Sync now", then: sync, danger: false, watch: false });
                }
            }
        });
    }
    // Targets: @everyone, roles with an overwrite (highest first, plus a newly added one), members.
    let (target, kind) = s.target.unwrap_or((guild_id, 0));
    let mut targets: Vec<(Id, u8, String, Color32)> = vec![(guild_id, 0, "@everyone".into(), pal.muted)];
    for r in sorted_roles(&g.roles) {
        if r.id != guild_id && (ch.permission_overwrites.iter().any(|o| o.id == r.id) || target == r.id) {
            targets.push((r.id, 0, r.name.clone(), role_color(r, &pal)));
        }
    }
    for o in ch.permission_overwrites.iter().filter(|o| o.kind == 1) {
        let user = state.users.get(&o.id).or(state.me.as_ref().filter(|u| u.id == o.id));
        targets.push((o.id, 1, user.map_or_else(|| o.id.to_string(), |u| u.display_name().to_owned()), pal.text));
    }
    let existing = ch.permission_overwrites.iter().find(|o| o.id == target);
    let saved = existing.map_or((0, 0), |o| (o.allow.0, o.deny.0));
    let (allow, deny) = s.overwrite.unwrap_or(saved);
    // Menu labels: role colours readable on the menu (`raised`).
    let label = |r: &GuildRole| if r.color == 0 { pal.text } else { crate::theme::readable_on(rgb(r.color), pal.tk.raised) };
    let addable: Vec<(Id, String, Color32)> =
        sorted_roles(&g.roles).into_iter().filter(|r| r.id != guild_id && !targets.iter().any(|t| t.0 == r.id)).map(|r| (r.id, r.name.clone(), label(r))).collect();
    let list = |ui: &mut egui::Ui, s: &mut ServerSettingsUi| {
        ui.horizontal(|ui| {
            field_label(ui, theme, "Roles and members");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let plus = ui.add_enabled_ui(manage.is_ok() && !addable.is_empty(), |ui| vector_button(ui, &pal, Icon::Plus, "Add a role", 24.0, false, pal.text)).inner;
                egui::Popup::menu(&plus).show(|ui| {
                    menu_setup(ui);
                    for (id, name, color) in &addable {
                        if menu_item(ui, name, MenuIcon::Glyph(""), *color) {
                            (s.target, s.overwrite) = (Some((*id, 0)), None);
                        }
                    }
                });
            });
        });
        for (id, k, name, color) in &targets {
            let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
            let selected = *id == target;
            let fill = if selected { pal.tk.selected } else if resp.hovered() { pal.tk.hover } else { Color32::TRANSPARENT };
            ui.painter().rect_filled(row, pal.radius, fill);
            ui.painter().circle_filled(pos2(row.left() + 14.0, row.center().y), 5.0, *color);
            let label = one_line(ui, name.clone(), FontId::new(pal.ui(), crate::theme::medium_family()), pal.text, row.width() - 34.0);
            ui.painter().galley(pos2(row.left() + 26.0, row.center().y - label.size().y / 2.0), label, pal.text);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !selected {
                (s.target, s.overwrite) = (Some((*id, *k)), None);
            }
        }
    };
    let mut rows = |ui: &mut egui::Ui, s: &mut ServerSettingsUi| {
        if target != guild_id && existing.is_some() {
            let remove = button(ui, &pal, Btn::Ghost, "Remove overrides", manage.is_ok());
            if remove.on_hover_text("Remove this role's or member's overrides").clicked() {
                acts.push(Act::Save(AccountCommand::DeletePermissionOverwrite { channel_id, target_id: target }));
            }
        }
        for (title, perm_rows) in PERMS {
            let shown: Vec<&PermRow> = perm_rows.iter().filter(|r| r.3 & scope(ch.kind) != 0).collect();
            if shown.is_empty() {
                continue;
            }
            section(ui, theme, &title.replace("server", "channel"));
            for &&(bit, name, tip, _) in &shown {
                let b = 1u64 << bit;
                let label = match bit {
                    10 => "View Channel",
                    4 => "Manage Channel",
                    28 => "Manage Permissions",
                    _ => name,
                };
                let value = if allow & b != 0 { 1 } else if deny & b != 0 { -1 } else { 0 };
                // The save's own gate: may this bit change from the saved overwrite?
                let flip = Overwrite { id: target, kind, allow: Perms(saved.0 ^ b), deny: Perms(saved.1 & !b) };
                let can = state.account_check(&AccountCommand::SetPermissionOverwrite { channel_id, overwrite: flip }).is_ok();
                let (_, picked) = egui::Sides::new().height(36.0).shrink_left().show(
                    ui,
                    |ui| ui.add(egui::Label::new(RichText::new(label).color(pal.text)).wrap()).on_hover_text(tip),
                    |ui| ui.add_enabled_ui(can, |ui| tristate(ui, &pal, value)).inner,
                );
                hairline(ui, &pal);
                if let Some(v) = picked {
                    let (a, d) = match v {
                        1 => (allow | b, deny & !b),
                        -1 => (allow & !b, deny | b),
                        _ => (allow & !b, deny & !b),
                    };
                    s.overwrite = ((a, d) != saved).then_some((a, d));
                }
            }
        }
    };
    if ui.available_width() >= 560.0 {
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(190.0, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| list(ui, s));
            ui.add_space(16.0);
            ui.vertical(|ui| rows(ui, s));
        });
    } else {
        list(ui, s);
        rows(ui, s);
    }
    let dirty = s.overwrite.is_some();
    let overwrite = Overwrite { id: target, kind, allow: Perms(allow), deny: Perms(deny) };
    let cmd = AccountCommand::SetPermissionOverwrite { channel_id, overwrite };
    let why_not = state.account_check(&cmd).err();
    match save_bar(ui, cx, dirty, why_not) {
        Some(true) => acts.push(Act::Save(cmd)),
        Some(false) => reset(cx),
        None => {}
    }
    apply(cx, guild_id, acts);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_announcement_switch_needs_a_community_or_an_announcement_channel() {
        assert!(announcement_switch(ct::GUILD_TEXT, true));
        assert!(!announcement_switch(ct::GUILD_TEXT, false));
        assert!(announcement_switch(ct::GUILD_ANNOUNCEMENT, false), "to switch back");
        assert!(!announcement_switch(ct::GUILD_FORUM, true));
        assert!(!announcement_switch(ct::GUILD_VOICE, true));
    }

    fn ow(id: u64, kind: u8, allow: u64, deny: u64) -> Overwrite {
        Overwrite { id: Id(id), kind, allow: Perms(allow), deny: Perms(deny) }
    }

    #[test]
    fn a_channel_is_synced_when_its_overwrites_match_the_categorys_in_any_order() {
        let cat = [ow(1, 0, 4, 0), ow(2, 1, 0, 8)];
        assert!(same_overwrites(&[ow(2, 1, 0, 8), ow(1, 0, 4, 0)], &cat));
        assert!(same_overwrites(&[ow(2, 1, 0, 8), ow(1, 0, 4, 0), ow(9, 0, 0, 0)], &cat), "an empty overwrite counts for nothing");
        assert!(!same_overwrites(&[ow(1, 0, 4, 0)], &cat), "a missing one");
        assert!(!same_overwrites(&[ow(1, 0, 5, 0), ow(2, 1, 0, 8)], &cat), "a different bit");
        assert!(same_overwrites(&[], &[]));
    }
}
