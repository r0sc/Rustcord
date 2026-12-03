use super::*;
mod overflow;
mod safety;

/// Chat header over the message area and the member list (the shell adds it before both): type
/// icon, name, topic and the toolbar at the window's right edge: threads (threads.rs), pinned
/// messages (Ctrl+P), the member-list toggle and the search box (Ctrl+F); the inbox sits in the
/// title bar. Nothing while the settings page is open or no channel is.
/// View Server As Role: a bar above the chat naming the previewed role, a switch to another
/// role and Exit. Ends by itself in another server, or when I may no longer preview.
fn view_as_bar(ui: &mut egui::Ui, cx: &mut UiCx<'_>) {
    let Some((guild, role)) = cx.state.view_as else { return };
    if cx.state.selected_guild != Some(guild) || !cx.state.can_view_as_role(guild) {
        cx.state.set_view_as(None);
        return;
    }
    let pal = Pal::new(cx.theme);
    let Some(g) = cx.state.guild(guild) else { return };
    let mut roles: Vec<(Id, String)> = g.roles.iter().map(|r| (r.id, if r.id == guild { "@everyone".to_owned() } else { r.name.clone() })).collect();
    roles.sort_by_key(|(id, _)| std::cmp::Reverse(g.roles.iter().find(|r| r.id == *id).map_or(0, |r| r.position)));
    let name = roles.iter().find(|(id, _)| *id == role).map(|(_, n)| n.clone()).unwrap_or_default();
    let (mut pick, mut exit) = (role, false);
    egui::Panel::top("rc_view_as").exact_size(44.0).resizable(false).show_separator_line(false).frame(Frame::new().fill(pal.surface).inner_margin(Margin { left: 16, right: 12, top: 0, bottom: 0 })).show(ui, |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(RichText::new(format!("Viewing {} as", g.name)).color(pal.text));
            egui::ComboBox::from_id_salt("rc_view_as_role").selected_text(name).icon(crate::ui::user_settings::combo_icon).show_ui(ui, |ui| {
                for (id, n) in &roles {
                    ui.selectable_value(&mut pick, *id, n);
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                exit = button(ui, &pal, Btn::Secondary, "Exit", true).on_hover_text("Back to your own view").clicked();
            });
        });
    });
    if exit {
        cx.state.set_view_as(None);
    } else if pick != role {
        cx.state.set_view_as(Some((guild, pick)));
    }
}

/// What the 1:1 DM header says about the other person next to their status dot: their custom
/// status or game (the DM list's line), else "In voice" while they sit in a voice channel.
fn dm_status_line(state: &crate::state::AppState, user: Id) -> Option<super::super::sidebar::StatusText> {
    super::super::sidebar::user_status_text(state, user).or_else(|| state.voice_states.values().any(|m| m.contains_key(&user)).then(|| (None, "In voice".to_owned())))
}

/// The DM header's status slot (the place a channel's topic takes): a rule, then the line,
/// one row, cut with "...". Nothing while there is no line.
fn dm_status(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, user: Id, tools_w: f32) {
    let Some(line) = dm_status_line(cx.state, user) else { return };
    let (r, _) = ui.allocate_exact_size(vec2(1.0, 20.0), Sense::hover());
    ui.painter().vline(r.center().x, r.y_range(), Stroke::new(1.0, pal.tk.rule));
    let w = (ui.available_width() - tools_w).max(0.0);
    let (slot, hover) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
    let font = FontId::proportional(pal.ui());
    let row_h = ui.fonts_mut(|f| f.row_height(&font));
    let format = egui::TextFormat { font_id: font, color: pal.muted, ..Default::default() };
    super::super::sidebar::paint_status_text(ui, cx.images, pos2(slot.left(), slot.center().y - row_h / 2.0), &line, format, 16.0, w, 1);
    let tip = super::super::sidebar::status_tooltip(ui, &line).unwrap_or_else(|| line.1.clone());
    hover.on_hover_text(tip);
}

fn topic_id() -> egui::Id {
    egui::Id::unique("rc_topic_open")
}

/// The topic dialog is open (Esc closes it and nothing else).
pub(super) fn topic_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<Id>(topic_id())).is_some()
}

/// `RUSTCORD_MSG_DEMO=topic` (offline only): the open channel gets a long topic with a link and
/// markdown, and its dialog opens (once per run).
fn topic_demo(ctx: &egui::Context, cx: &mut UiCx<'_>, ch: Id) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if !crate::config::offline_mode() || !super::demo("topic") {
        return;
    }
    ONCE.call_once(|| {
        if let Some(c) = cx.state.channels.get_mut(&ch) {
            c.topic = Some("**Welcome!** Talk about anything Rust.
Read the [book](https://doc.rust-lang.org/book/) first, rules at https://www.rust-lang.org/policies - be kind, no spoilers for the _next_ release.
- Questions go in #help
- Show-and-tell in #showcase
More lines so the dialog has to scroll: one, two, three, four, five, six, seven, eight, nine, ten, eleven, twelve, thirteen.".into());
        }
        ctx.data_mut(|d| d.insert_temp(topic_id(), ch));
    });
}

/// The whole topic of the open channel, as markdown with working links, in a dialog.
fn topic_dialog(ctx: &egui::Context, cx: &mut UiCx<'_>, ch: Id, name: &str, topic: &str) {
    if ctx.data(|d| d.get_temp::<Id>(topic_id())) != Some(ch) {
        ctx.data_mut(|d| d.remove_temp::<Id>(topic_id()));
        return;
    }
    let guild_id = cx.state.channels.get(&ch).and_then(|c| c.guild_id);
    let theme = cx.theme.clone();
    let resp = super::super::dialog(ctx, &theme, "rc_topic", 520.0, &format!("#{name}"), |ui| {
        egui::ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]).show(ui, |ui| {
            let opts = MdOpts { guild_id, mentions: &[], id_salt: Id(ch.0 ^ 0x70), color: None, highlight: &[], bg: None };
            markdown::render(ui, cx, topic, &opts);
        });
    });
    if resp.should_close() {
        ctx.data_mut(|d| d.remove_temp::<Id>(topic_id()));
        ctx.request_repaint();
    }
}

pub fn chat_header(ui: &mut egui::Ui, cx: &mut UiCx<'_>) {
    view_as_bar(ui, cx);
    let Some(ch) = cx.state.selected_channel.filter(|_| !cx.view.settings_open) else { return };
    super::super::friends::demo_wave(cx.state, ch);
    topic_demo(ui.ctx(), cx, ch);
    super::follow::demo(cx, ch);
    let Some(channel) = cx.state.channels.get(&ch) else { return };
    let (kind, topic, guild_id) = (channel.kind, channel.topic.clone().unwrap_or_default(), channel.guild_id);
    let dm_user = channel.recipient_ids.first().copied().filter(|_| kind == channel_type::DM);
    // Threads and forum posts: "parent › thread" (threads.rs).
    let parent = channel.parent_id.filter(|_| channel.is_thread());
    let header_icon = parent.and_then(|p| cx.state.channels.get(&p)).map_or_else(|| icons::of(channel, cx.state), |p| icons::of(p, cx.state));
    let name = cx.state.channel_name(ch);
    let (pal, name, topic) = (&Pal::new(cx.theme), name.as_str(), topic.as_str());
    // Results of another server or DM close with the switch.
    if cx.state.chat.search.as_ref().is_some_and(|v| Some(v.scope) != search::scope(cx.state)) {
        cx.state.chat.search = None;
    }
    let pressed = |b| super::super::user_settings::shortcut(cx.settings, b).is_some_and(|k| ui.input_mut(|i| i.consume_shortcut(&k)));
    let rustcord = crate::theme::is_rustcord();
    let (find, pins_key) = (pressed(super::super::user_settings::Bind::Search), pressed(super::super::user_settings::Bind::Pins));
    // 49 px incl. the bottom hairline, level with the channel list's header.
    let panel = egui::Panel::top("rc_chat_header")
        .exact_size(49.0)
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().fill(pal.band()).inner_margin(Margin { left: 16, right: 12, top: 0, bottom: 0 }))
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if matches!(kind, channel_type::DM | channel_type::GROUP_DM) {
                    // The other user's avatar (with their status when known) or the group's icon.
                    let (slot, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                    if super::super::sidebar::dm_avatar_at(ui, cx, ch, slot).is_some()
                        && let Some(&u) = cx.state.channels.get(&ch).and_then(|c| c.recipient_ids.first())
                    {
                        super::super::sidebar::user_dot(ui.painter(), slot, cx.state, u, &cx.theme.colors, pal.bg);
                    }
                } else {
                    // Fixed icon slot so every channel title starts at one x.
                    let (slot, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                    icons::paint_channel(ui.painter(), header_icon, slot, pal.muted, pal.bg);
                }
                if let Some(p) = parent {
                    super::super::threads::breadcrumb(ui, cx, pal, p);
                }
                // Search box width as on the web: clamp(64px, 100% - 320px, 244px), at least 96 here.
                let search_w = (ui.available_width() - 320.0).clamp(96.0, 244.0);
                // No toggle without a member list or when the window is too narrow for it anyway.
                let toggle = super::super::members::available(cx.state) && ui.ctx().content_rect().width() >= super::super::MEMBER_LIST_MIN_WINDOW_W;
                let threads = super::super::threads::has_threads(kind);
                // Pins always; threads and the member toggle when shown.
                let tools_w = search_w + 48.0 + if toggle { 40.0 } else { 0.0 } + if threads && !rustcord { 40.0 } else { 0.0 } + if crate::ui::server_menu::bell_guild(cx.state, ch).is_some() { 40.0 } else { 0.0 } + super::super::dm_call::header_w(cx.state, ch) + super::super::friends::wave_w(ui.ctx(), cx.state, ch) + super::super::friends::add_to_dm_w(cx.state, ch) + if super::follow::is_announcement(cx.state, ch) { super::follow::BUTTON_W } else { 0.0 };
                // Heading 16/600, a 1x20 rule, the topic in the ui role (docs/DESIGN.md §10.3).
                // The split pane holds the focus: this header dims (and the split's lights up).
                let tint = if cx.state.split_channel.is_some() && cx.view.tabs_ui.split_focus { pal.muted } else { pal.text };
                let title = RichText::new(name).font(FontId::new(pal.heading(), if rustcord { crate::theme::place_family() } else { crate::theme::semibold_family() })).color(tint);
                ui.scope(|ui| {
                    ui.set_max_width((ui.available_width() - tools_w).max(40.0));
                    ui.add(Label::new(title).selectable(false).truncate());
                });
                let first = topic.lines().next().unwrap_or_default().trim();
                if !first.is_empty() && ui.available_width() > tools_w + 80.0 {
                    let (r, _) = ui.allocate_exact_size(vec2(1.0, 20.0), Sense::hover());
                    ui.painter().vline(r.center().x, r.y_range(), Stroke::new(1.0, pal.tk.rule));
                    let w = (ui.available_width() - tools_w).max(0.0);
                    ui.scope(|ui| {
                        ui.set_max_width(w);
                        // The first line with its markdown drawn, as one line; a click, also on a
                        // link, reads the whole topic (`topic_dialog`).
                        let look = markdown::oneline::Look { size: pal.ui(), color: pal.muted, link: pal.link, code_bg: pal.tk.selected };
                        let text = markdown::oneline::job(ui.ctx(), cx.state, guild_id, first, look);
                        let r = ui.add(Label::new(text).selectable(false).truncate().sense(Sense::click())).on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Read the whole topic");
                        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Channel topic"));
                        if r.clicked() {
                            ui.ctx().data_mut(|d| d.insert_temp(topic_id(), ch));
                        }
                    });
                }
                if let Some(u) = dm_user.filter(|_| first.is_empty() && ui.available_width() > tools_w + 80.0) {
                    dm_status(ui, cx, pal, u, tools_w);
                }
                // Right to left: the search box rightmost.
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    // A scope: the box's text field must not move the row's cursor, so the
                    // buttons keep the 8 px gap to the whole well.
                    ui.scope(|ui| search::search_box(ui, cx, pal, search_w, find));
                    if toggle {
                        let on = cx.settings.show_member_list;
                        let hint = if on { "Hide member list" } else { "Show member list" };
                        // The shell subscribes to the member list once it is switched on.
                        if icon_button(ui, pal, "👥", hint, 32.0, on, pal.text).clicked() {
                            cx.settings.show_member_list = !on;
                            if let Err(e) = cx.settings.save() {
                                cx.view.toast(format!("Could not save settings: {e}"), true);
                            }
                            ui.ctx().request_repaint();
                        }
                    }
                    // Rustcord: pins and threads sit in the More menu, between the people toggle and the bell.
                    if rustcord {
                        overflow::button(ui, cx, pal, ch, pins_key, threads);
                    } else {
                        pins::button(ui, cx, pal, ch, pins_key);
                    }
                    crate::ui::server_menu::bell(ui, cx, pal, ch);
                    super::follow::header_button(ui, cx, pal, ch);
                    super::super::dm_call::header_buttons(ui, cx, pal, ch);
                    super::super::friends::add_to_dm_button(ui, cx, pal, ch);
                    super::super::friends::wave_button(ui, cx, pal, ch);
                    if threads && !rustcord {
                        super::super::threads::header_button(ui, cx, pal, ch);
                    }
                });
            });
        });
    let r = panel.response.rect;
    if !rustcord {
        ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, pal.tk.rule));
    }
    safety::bar(ui, cx, ch);
    topic_dialog(ui.ctx(), cx, ch, name, topic);
    super::follow::dialog(ui.ctx(), cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Presence, UserPresence, VoiceState};

    #[test]
    fn the_dm_header_names_a_voice_channel_when_there_is_no_status() {
        let mut s = crate::state::AppState::default();
        assert_eq!(dm_status_line(&s, Id(2)), None);
        s.voice_states.entry(Id(9)).or_default().insert(Id(2), VoiceState::default());
        assert_eq!(dm_status_line(&s, Id(2)).map(|l| l.1), Some("In voice".to_owned()));
        assert_eq!(dm_status_line(&s, Id(3)), None, "someone else is in there");
        let custom = crate::model::CustomStatus { text: Some("Reviewing PRs".into()), emoji: None };
        s.chat.presences.insert(Id(2), UserPresence { status: Presence::Online, custom_status: Some(custom), ..Default::default() });
        assert_eq!(dm_status_line(&s, Id(2)).map(|l| l.1), Some("Reviewing PRs".to_owned()), "a status wins over voice");
    }
}
