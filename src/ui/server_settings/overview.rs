use super::*;

mod banner;
mod danger;
mod emoji_edit;
mod vanity;
mod safety;
mod system;

pub(super) use danger::{delete_dialog, delete_open, open_delete, open_transfer};
pub(in crate::ui) use danger::can_hand_to;
pub(super) use emoji_edit::{Edit as EmojiEdit, fetch as fetch_emoji_roles};
pub(super) use safety::safety;
pub(super) use system::{channel_combo, channels_of, demo_config, waiting_text};

pub(super) fn overview(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    // Saved: the gateway's GUILD_UPDATE carries only what the cache keeps, so read the rest again.
    if settled(cx).is_some() {
        fetch_config(cx, guild_id);
    }
    let pal = Pal::new(cx.theme);
    let Some(g) = cx.state.guild(guild_id) else { return };
    let check = cx.state.account_check(&AccountCommand::UpdateGuild { guild_id, patch: GuildPatch::default() });
    let can = check.is_ok();
    let (saved_name, saved_notify) = (g.name.clone(), g.default_message_notifications);
    let icon_url = cdn::guild_icon_url(g, 160, false);
    let theme = &*cx.theme;
    page_title(ui, theme, "Server overview");
    if let Err(why) = check {
        hint(ui, theme, why);
    }
    let s = &mut cx.view.server_settings_ui;
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(80.0), Sense::hover());
        match (&s.guild.icon, icon_url) {
            (Some(Some(_)), _) => {
                ui.painter().circle_filled(rect.center(), 40.0, pal.tk.selected);
                icons::paint(ui.painter(), Icon::Check, Rect::from_center_size(rect.center(), Vec2::splat(28.0)), pal.text, Color32::TRANSPARENT);
            }
            (None, Some(url)) => {
                let tex = cx.images.get(ui.ctx(), &url, 160, false);
                match tex {
                    Some(t) => egui::Image::from_texture(t).corner_radius(40).paint_at(ui, rect),
                    None => paint_initials(ui, rect, guild_id, &saved_name, &pal),
                }
            }
            _ => paint_initials(ui, rect, guild_id, &saved_name, &pal),
        }
        ui.add_space(12.0);
        ui.vertical(|ui| {
            hint(ui, theme, "At least 512×512 recommended.");
            ui.horizontal(|ui| {
                let picked = button(ui, &pal, Btn::Secondary, "Upload image", can).clicked();
                if picked && let Some(path) = rfd::FileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp"]).pick_file() {
                    s.guild.icon = Some(Some(path));
                }
                let has = !matches!(s.guild.icon, Some(None)) && (s.guild.icon.is_some() || g.icon.is_some());
                if has && button(ui, &pal, Btn::Ghost, "Remove", can).clicked() {
                    s.guild.icon = if g.icon.is_some() { Some(None) } else { None };
                }
            });
            if let Some(Some(p)) = &s.guild.icon {
                hint(ui, theme, &p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            }
        });
    });
    field_label(ui, theme, "Server name");
    text_field(ui, &mut s.guild.name, &saved_name, 100, 1, can);
    section(ui, theme, "Default notifications");
    ui.add_space(8.0);
    let now = s.guild.default_message_notifications.unwrap_or(saved_notify);
    for (v, label) in [(0, "All messages"), (1, "Only @mentions")] {
        if radio_row(ui, &pal, label, now == v, can).clicked() {
            set(&mut s.guild.default_message_notifications, saved_notify, v);
        }
    }
    hint(ui, theme, "For members who haven't chosen their own.");
    let retry = system::rows(ui, &pal, theme, cx.state, guild_id, s, can);
    banner::rows(ui, &pal, theme, cx.state, cx.images, guild_id, s, can);
    let dirty = s.guild != GuildPatch::default();
    let name_ok = s.guild.name.as_ref().is_none_or(|n| (2..=100).contains(&n.trim().chars().count()));
    if retry {
        fetch_config(cx, guild_id);
    }
    vanity::section_row(ui, cx, guild_id, can);
    danger::ownership(ui, cx, guild_id);
    match save_bar(ui, cx, dirty, (!name_ok).then_some("Server names are 2-100 characters.")) {
        Some(true) => {
            let mut patch = cx.view.server_settings_ui.guild.clone();
            patch.name = patch.name.map(|n| n.trim().to_owned());
            apply(cx, guild_id, vec![Act::Save(AccountCommand::UpdateGuild { guild_id, patch })]);
        }
        Some(false) => reset(cx),
        None => {}
    }
    vanity::dialog(ui.ctx(), cx, guild_id);
}

/// A server without an icon: the first letters of its words in `text` 600 on `surface` (the
/// server bar's neutral initials tiles, docs/DESIGN.md §10.1).
pub(super) fn paint_initials(ui: &egui::Ui, rect: Rect, _guild_id: Id, name: &str, pal: &Pal) {
    ui.painter().circle_filled(rect.center(), rect.width() / 2.0, pal.surface);
    let text: String = name.split_whitespace().filter_map(|w| w.chars().next()).take(3).collect();
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, super::super::semibold(rect.height() * 0.32), pal.text);
}

/// Reset in the save bar: drafts and a failed save go.
pub(super) fn reset(cx: &mut UiCx<'_>) {
    let s = &mut cx.view.server_settings_ui;
    if let Some(op) = s.op.take() {
        cx.state.account.ops.remove(&op);
    }
    (s.guild, s.role, s.channel, s.overwrite) = (GuildPatch::default(), RolePatch::default(), ChannelPatch::default(), None);
}

/// Texture size of the emoji list (32 px rows at up to 2x).
pub(super) const EMOJI_PX: u32 = 64;

/// An emoji name from a file name: `[A-Za-z0-9_]`, 2-32 characters.
pub(super) fn emoji_name(stem: &str) -> String {
    let mut n: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).take(32).collect();
    if n.len() < 2 {
        n = format!("emoji_{n}");
    }
    n
}

pub(super) fn valid_emoji_name(n: &str) -> bool {
    (2..=32).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub(super) fn emoji(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    settled(cx);
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let state = &*cx.state;
    let Some(g) = state.guild(guild_id) else { return };
    let upload_check = state.account_check(&AccountCommand::UploadEmoji { guild_id, name: String::new(), path: PathBuf::new() });
    let can_delete = state.account_check(&AccountCommand::DeleteEmoji { guild_id, emoji_id: Id(0) }).is_ok();
    let can_edit = state.account_check(&AccountCommand::UpdateEmoji { guild_id, emoji_id: Id(0), name: String::new(), roles: Vec::new() }).is_ok();
    let status = op_state(state, cx.view.server_settings_ui.op);
    let busy = matches!(status, Some(OpState::Pending));
    // Emoji only some roles may use (from the list the edit dialog reads).
    let limited: Vec<Id> = match &state.account.extras {
        x if x.guild_id == guild_id => x.emojis.iter().flatten().flatten().filter(|e| !e.roles.is_empty()).map(|e| e.id).collect(),
        _ => Vec::new(),
    };
    let images = &mut *cx.images;
    let s = &mut cx.view.server_settings_ui;
    let mut acts = Vec::new();
    page_title(ui, theme, "Emoji");
    hint(ui, theme, "PNG, JPG, GIF or WebP, resized to 128×128. Names have 2-32 letters, numbers or _.");
    ui.add_space(8.0);
    let mut b = accent_button(ui, theme, "Upload emoji", upload_check.is_ok() && s.emoji.is_none());
    if let Err(why) = upload_check {
        b = b.on_disabled_hover_text(why);
    }
    if b.clicked()
        && let Some(path) = rfd::FileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp"]).pick_file()
    {
        let name = emoji_name(&path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
        s.emoji = Some((path, name));
    }
    let mut cancel = false;
    if let Some((path, name)) = &mut s.emoji {
        egui::Frame::new().fill(pal.bg).corner_radius(pal.radius).inner_margin(8).show(ui, |ui| {
            ui.horizontal(|ui| {
                let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                ui.add(egui::Label::new(RichText::new(file).color(pal.muted)).truncate());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    cancel = vector_button(ui, &pal, Icon::Close, "Cancel", 24.0, false, pal.text).clicked() && !busy;
                    let ok = valid_emoji_name(name) && !busy;
                    if button(ui, &pal, Btn::Secondary, if busy { "Uploading…" } else { "Upload" }, ok).clicked() {
                        acts.push(Act::Save(AccountCommand::UploadEmoji { guild_id, name: name.clone(), path: path.clone() }));
                    }
                    ui.add_enabled(!busy, TextEdit::singleline(name).char_limit(32).prefix(":").suffix(":").desired_width(180.0));
                });
            });
        });
        if let Some(OpState::Failed(e)) = status {
            error_text(ui, theme, e);
        }
    }
    if cancel {
        s.emoji = None;
    }
    let slots = crate::api::guild_admin::emoji_slots(g.premium_tier);
    for animated in [false, true] {
        let list: Vec<_> = g.emojis.iter().filter(|e| e.animated == animated).collect();
        section(ui, theme, if animated { "Animated emoji" } else { "Emoji" });
        hint(ui, theme, &format!("{} of {slots} slots free", slots - list.len().min(slots)));
        ui.add_space(4.0);
        for e in list {
            let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
            if !ui.is_rect_visible(row) {
                continue;
            }
            if resp.hovered() {
                ui.painter().rect_filled(row, pal.radius, pal.tk.hover);
            }
            let icon = Rect::from_center_size(pos2(row.left() + 24.0, row.center().y), Vec2::splat(32.0));
            match images.get(ui.ctx(), &cdn::emoji_url(e.id, false, EMOJI_PX), EMOJI_PX, false) {
                Some(t) => egui::Image::from_texture(t).maintain_aspect_ratio(true).fit_to_exact_size(icon.size()).paint_at(ui, icon),
                None => {
                    ui.painter().rect_filled(icon, (pal.radius / 2).max(2), pal.tk.hover);
                }
            }
            let name = one_line(ui, format!(":{}:", e.name), FontId::proportional(pal.size), pal.text, row.width() - 120.0);
            ui.painter().galley(pos2(row.left() + 56.0, row.center().y - name.size().y / 2.0), name, pal.text);
            if limited.contains(&e.id) {
                let tag = ui.painter().layout_no_wrap("Some roles only".into(), FontId::proportional(pal.meta()), pal.muted);
                ui.painter().galley(pos2(row.right() - 84.0 - tag.size().x, row.center().y - tag.size().y / 2.0), tag, pal.muted);
            }
            if can_edit && resp.hovered() {
                let x = Rect::from_center_size(pos2(row.right() - if can_delete { 48.0 } else { 20.0 }, row.center().y), Vec2::splat(24.0));
                let edit = { let ui = &mut ui.new_child(UiBuilder::new().max_rect(x)); vector_button(ui, &pal, Icon::Edit, "Edit emoji", 24.0, false, pal.text) }.clicked();
                if edit {
                    s.emoji_edit = Some(EmojiEdit::new(e.id, &e.name));
                }
            }
            if can_delete && resp.hovered() {
                let x = Rect::from_center_size(pos2(row.right() - 20.0, row.center().y), Vec2::splat(24.0));
                let clicked = { let ui = &mut ui.new_child(UiBuilder::new().max_rect(x)); vector_button(ui, &pal, Icon::Trash, "Delete emoji", 24.0, false, pal.danger) }.clicked();
                if clicked {
                    let then = AccountCommand::DeleteEmoji { guild_id, emoji_id: e.id };
                    let body = "It disappears from every message that uses it. You can't undo this.".to_owned();
                    acts.push(Act::Ask { title: format!("Delete :{}:?", e.name), body, button: "Delete emoji", then, danger: true, watch: false });
                }
            }
            hairline(ui, &pal);
        }
    }
    apply(cx, guild_id, acts);
    emoji_edit::dialog(ui.ctx(), cx, guild_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_names_from_files() {
        assert_eq!(emoji_name("party-parrot"), "party_parrot");
        assert_eq!(emoji_name("x"), "emoji_x");
        assert!(valid_emoji_name(&emoji_name(&"a".repeat(40))));
        assert!(!valid_emoji_name("a"));
        assert!(!valid_emoji_name("no spaces"));
    }
}
