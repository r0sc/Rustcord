//! Add a server (create or join by invite link), and Apply to join / accept the rules
//! (docs/GUILD_CARD_NOTES.md). Moved out of `server_menu.rs` unchanged.

use super::*;

/// The code of an invite link or a bare code ("hTKzmak").
fn parse_code(text: &str) -> Option<String> {
    let t = text.trim();
    let bare = (2..=64).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    crate::api::guild_admin::invite_code(t).or(bare.then_some(t)).map(str::to_owned)
}

/// `Modal::JoinServer` (Add a server): Create my own (name, icon) or Join a server (link ->
/// Continue resolves its preview -> Join server accepts it).
pub fn join_server_modal(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    super::templates::demo(cx);
    let status = op_state(cx.state, cx.view.server_menu_ui.op).cloned();
    // Created / joined: the state opens the server once its GUILD_CREATE arrives.
    if let Some(OpState::Done(_)) = status {
        return close(cx);
    }
    match cx.view.server_menu_ui.step {
        Step::Start => start_screen(ctx, cx),
        Step::Create => create_screen(ctx, cx, status),
        Step::Join => join_screen(ctx, cx, status),
        Step::Template => super::templates::template_screen(ctx, cx),
    }
}

fn start_screen(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let mut next = None;
    let resp = dialog(ctx, theme, "rc_add_server", 442.0, "Create a server", |ui| {
        dialog_text(ui, theme, "Your server is where you and your friends hang out.");
        ui.add_space(8.0);
        if big_choice(ui, &pal, Icon::Plus, "Create my own").clicked() {
            next = Some(Step::Create);
        }
        ui.add_space(8.0);
        if big_choice(ui, &pal, Icon::Copy, "Start from a template").clicked() {
            next = Some(Step::Template);
        }
        ui.add_space(16.0);
        ui.vertical_centered(|ui| ui.label(RichText::new("Have an invite already?").font(super::super::semibold(pal.heading())).color(pal.text)));
        if ui.vertical_centered(|ui| button(ui, &pal, Btn::Secondary, "Join a server", true)).inner.clicked() {
            next = Some(Step::Join);
        }
    });
    if let Some(step) = next {
        let m = &mut cx.view.server_menu_ui;
        m.step = step;
        if step == Step::Create {
            m.text = cx.state.me.as_ref().map(|u| format!("{}'s server", u.display_name())).unwrap_or_default();
        }
    }
    if resp.should_close() {
        close(cx);
    }
}

/// 56 px full-width choice row: icon, label (heading 16/600), chevron; a `rule` outline
/// (it is a button among text), the `hover` fill on hover.
pub(super) fn big_choice(ui: &mut egui::Ui, pal: &Pal, icon: Icon, label: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::click());
    let hot = resp.hovered() || resp.has_focus();
    ui.painter().rect(rect, pal.radius, if resp.hovered() { pal.tk.hover } else { Color32::TRANSPARENT }, Stroke::new(1.0, pal.tk.rule), egui::StrokeKind::Inside);
    if resp.has_focus() {
        super::super::messages::focus_ring(ui, pal, rect, f32::from(pal.radius));
    }
    let bg = ui.visuals().window_fill;
    icons::paint(ui.painter(), icon, Rect::from_center_size(pos2(rect.left() + 28.0, rect.center().y), Vec2::splat(24.0)), if hot { pal.text } else { pal.muted }, bg);
    ui.painter().text(pos2(rect.left() + 56.0, rect.center().y), Align2::LEFT_CENTER, label, super::super::semibold(pal.heading()), pal.text);
    icons::paint(ui.painter(), Icon::ChevronRight, Rect::from_center_size(pos2(rect.right() - 18.0, rect.center().y), Vec2::splat(20.0)), pal.muted, bg);
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Back (left, ghost) and the action (right, the primary). Some(true) = action, Some(false) = Back.
pub(super) fn back_and(ui: &mut egui::Ui, pal: &Pal, action: &str, enabled: bool) -> Option<bool> {
    ui.add_space(8.0);
    // The dialog's pinned last row; Back first (left), so it comes first in the Tab order.
    super::super::dialog_footer(ui, |ui| {
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let back = button(ui, pal, Btn::Ghost, "Back", true).clicked();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if button(ui, pal, Btn::Primary, action, enabled).clicked() { Some(true) } else { back.then_some(false) }
            })
            .inner
        })
        .inner
    })
}

fn create_screen(ctx: &egui::Context, cx: &mut UiCx<'_>, status: Option<OpState>) {
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let m = &mut cx.view.server_menu_ui;
    let busy = matches!(status, Some(OpState::Pending));
    let resp = dialog(ctx, theme, "rc_create_server", 442.0, "Customize your server", |ui| {
        dialog_text(ui, theme, "Give it a name and an icon. You can change both later.");
        ui.add_space(8.0);
        ui.vertical_centered(|ui| {
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(80.0), Sense::click());
            let hot = resp.hovered() || resp.has_focus();
            let stroke = Stroke::new(2.0, if hot { pal.text } else { pal.muted });
            match &m.icon {
                Some(_) => {
                    ui.painter().circle_filled(rect.center(), 40.0, pal.tk.selected);
                    icons::paint(ui.painter(), Icon::Check, Rect::from_center_size(rect.center(), Vec2::splat(28.0)), pal.text, Color32::TRANSPARENT);
                }
                None => {
                    // Dashed ring with a camera and "Upload", like the official dialog.
                    for i in 0..24 {
                        let a = std::f32::consts::TAU * i as f32 / 24.0;
                        ui.painter().line_segment([rect.center() + 39.0 * Vec2::angled(a), rect.center() + 39.0 * Vec2::angled(a + 0.15)], stroke);
                    }
                    icons::paint(ui.painter(), Icon::Camera, Rect::from_center_size(rect.center() - vec2(0.0, 8.0), Vec2::splat(20.0)), stroke.color, Color32::TRANSPARENT);
                    ui.painter().text(rect.center() + vec2(0.0, 14.0), Align2::CENTER_CENTER, "Upload", super::super::semibold(pal.badge()), stroke.color);
                }
            }
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Upload an icon"));
            let tip = m.icon.as_ref().and_then(|p| p.file_name()).map_or_else(|| "Upload an icon".to_owned(), |n| n.to_string_lossy().into_owned());
            if resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                && let Some(path) = rfd::FileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp"]).pick_file()
            {
                m.icon = Some(path);
            }
        });
        field_label(ui, theme, "Server name");
        ui.add_enabled(!busy, TextEdit::singleline(&mut m.text).char_limit(100).desired_width(f32::INFINITY));
        if let Some(OpState::Failed(e)) = &status {
            error_text(ui, theme, e);
        }
        let len = m.text.trim().chars().count();
        back_and(ui, &pal, if busy { "Creating…" } else { "Create" }, !busy && (2..=100).contains(&len))
    });
    match resp.inner {
        Some(true) => {
            let m = &cx.view.server_menu_ui;
            let (name, icon) = (m.text.trim().to_owned(), m.icon.clone());
            let cmd = match m.template.clone() {
                Some(code) => AccountCommand::CreateGuildFromTemplate { code, name, icon },
                None => AccountCommand::CreateGuild { name, icon },
            };
            send_tracked(cx, cmd);
        }
        // Back from a template's form returns to its preview.
        Some(false) if cx.view.server_menu_ui.template.is_some() => {
            if let Some(op) = cx.view.server_menu_ui.op.take() {
                cx.state.account.ops.remove(&op);
            }
            let m = &mut cx.view.server_menu_ui;
            (m.step, m.icon) = (Step::Template, None);
            m.text = format!("https://discord.new/{}", m.template.take().unwrap_or_default());
        }
        Some(false) => back_to_start(cx),
        None if resp.should_close() => close(cx),
        None => {}
    }
}

pub(super) fn back_to_start(cx: &mut UiCx<'_>) {
    if let Some(op) = cx.view.server_menu_ui.op.take() {
        cx.state.account.ops.remove(&op);
    }
    cx.view.server_menu_ui = ServerMenuUi::default();
}

fn join_screen(ctx: &egui::Context, cx: &mut UiCx<'_>, status: Option<OpState>) {
    let pal = Pal::new(cx.theme);
    let busy = matches!(status, Some(OpState::Pending));
    let code = parse_code(&cx.view.server_menu_ui.text);
    // The preview shown: the one asked for with Continue, while the field still names it.
    let shown = code.as_ref().filter(|c| cx.view.server_menu_ui.code.as_ref() == Some(*c));
    let preview = shown.and_then(|c| cx.state.invite_preview(c));
    let resolved = preview.and_then(|p| p.result.as_ref()?.as_ref().ok());
    let known = resolved.and_then(|i| i.guild.as_ref()).map(|g| g.id).filter(|g| cx.state.guild(*g).is_some());
    let online = super::super::presence_color(crate::model::Presence::Online, &cx.theme.colors);
    let theme = &*cx.theme;
    let images = &mut *cx.images;
    let m = &mut cx.view.server_menu_ui;
    let mut edited = false;
    let resp = dialog(ctx, theme, "rc_join_server", 442.0, "Join a server", |ui| {
        dialog_text(ui, theme, "Paste an invite to join a server that already exists.");
        field_label(ui, theme, "Invite link");
        let field = ui.add_enabled(!busy, TextEdit::singleline(&mut m.text).hint_text("https://discord.gg/hTKzmak").desired_width(f32::INFINITY));
        edited = field.changed();
        super::super::hint(ui, theme, "Invites look like hTKzmak or https://discord.gg/cool-people");
        if let Some(p) = preview {
            match &p.result {
                Some(Ok(invite)) => invite_card(ui, &pal, images, invite, online),
                Some(Err(e)) => error_text(ui, theme, e),
                None => {
                    ui.add(egui::Spinner::new().size(16.0).color(pal.muted));
                }
            }
        }
        if let Some(OpState::Failed(e)) = &status {
            error_text(ui, theme, e);
        }
        let action = match (busy, known, resolved) {
            (true, ..) => "Joining…",
            (_, Some(_), _) => "Open server",
            (_, _, Some(_)) => "Join server",
            _ => "Continue",
        };
        let loading = preview.is_some_and(|p| p.loading);
        back_and(ui, &pal, action, !busy && code.is_some() && !loading)
    });
    match resp.inner {
        Some(true) => match (known, resolved, code) {
            (Some(g), ..) => {
                cx.state.select_guild(Some(g));
                close(cx);
            }
            (_, Some(invite), Some(code)) => {
                let cmd = AccountCommand::AcceptInvite {
                    code,
                    guild_id: invite.guild.as_ref().map(|g| g.id),
                    channel_id: invite.channel.as_ref().map(|c| c.id),
                    channel_type: invite.channel.as_ref().map(|c| c.kind),
                };
                cx.view.server_menu_ui.op = Some(cmd.op());
                super::super::join_guard::ask(cx, cmd);
            }
            (_, _, Some(code)) => {
                if cx.state.request_invite(&code, std::time::Instant::now()) {
                    cx.cmd.send(Command::Account(AccountCommand::ResolveInvite { code: code.clone() }));
                }
                let m = &mut cx.view.server_menu_ui;
                if let Some(op) = m.op.take() {
                    cx.state.account.ops.remove(&op);
                }
                m.code = Some(code);
            }
            _ => {}
        },
        Some(false) => back_to_start(cx),
        None if resp.should_close() => close(cx),
        // Another link: a failed join's error no longer applies.
        None if edited && !busy => {
            if let Some(op) = cx.view.server_menu_ui.op.take() {
                cx.state.account.ops.remove(&op);
            }
        }
        None => {}
    }
}

/// Resolved invite: server icon, name, online / member counts (or a group DM's name).
fn invite_card(ui: &mut egui::Ui, pal: &Pal, images: &mut super::super::images::ImageCache, invite: &crate::model::Invite, online: Color32) {
    egui::Frame::new().fill(pal.bg).corner_radius(pal.card_radius()).inner_margin(12).show(ui, |ui| {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::hover());
            let guild = invite.guild.as_ref();
            let name = guild.map(|g| g.name.clone()).or_else(|| invite.channel.as_ref().and_then(|c| c.name.clone())).unwrap_or_default();
            let url = guild.and_then(|g| crate::api::cdn::guild_icon_url(g, 96, false));
            let tex = url.and_then(|u| images.get(ui.ctx(), &u, 96, false));
            match tex {
                Some(t) => egui::Image::from_texture(t).corner_radius(14).paint_at(ui, rect),
                None => super::super::images::paint_initial(ui.painter(), rect, 14.0, guild.map_or(0, |g| g.id.0), &name, pal.dark),
            }
            ui.vertical(|ui| {
                ui.label(RichText::new(name).font(super::super::semibold(pal.heading())).color(pal.text));
                ui.horizontal(|ui| {
                    if let Some(n) = invite.approximate_presence_count {
                        stat(ui, pal, online, &format!("{n} online"));
                    }
                    if let Some(n) = invite.approximate_member_count {
                        stat(ui, pal, pal.muted, &format!("{n} members"));
                    }
                });
            });
        });
    });
}

pub(super) fn stat(ui: &mut egui::Ui, pal: &Pal, dot: Color32, text: &str) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 4.0, dot);
    ui.label(RichText::new(text).size(pal.meta()).color(pal.muted));
}

// ---------------------------------------------------------------------------
// Apply to join / accept the rules (docs/GUILD_CARD_NOTES.md)
// ---------------------------------------------------------------------------

/// One answer of the join form, by field (`ServerMenuUi::apply`).
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Terms(bool),
    Text(String),
    Choice(Option<usize>),
}

/// Character limits of the two text field kinds.
fn text_limit(kind: &str) -> usize {
    if kind == "PARAGRAPH" { 1000 } else { 150 }
}

fn field_kind(f: &serde_json::Value) -> &str {
    f.get("field_type").and_then(serde_json::Value::as_str).unwrap_or_default()
}

/// The form fields to send: each field object as received plus its `response` (TERMS `true`,
/// text trimmed and cut to its limit, MULTIPLE_CHOICE the choice's index). None while a
/// required field is unanswered or a field is of a kind Rustcord can't show.
// UNCONFIRMED: an unanswered optional field is sent with `"response": null`.
fn filled(fields: &[serde_json::Value], answers: &[Answer]) -> Option<Vec<serde_json::Value>> {
    use serde_json::{Value, json};
    fields
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let required = f.get("required").and_then(Value::as_bool).unwrap_or(false);
            let choices = f.get("choices").and_then(Value::as_array).map_or(0, Vec::len);
            let kind = field_kind(f);
            let response = match (kind, answers.get(i)) {
                ("TERMS", Some(Answer::Terms(true))) => json!(true),
                ("TEXT_INPUT" | "PARAGRAPH", Some(Answer::Text(t))) if !t.trim().is_empty() => json!(t.trim().chars().take(text_limit(kind)).collect::<String>()),
                ("MULTIPLE_CHOICE", Some(Answer::Choice(Some(c)))) if *c < choices => json!(c),
                ("TERMS" | "TEXT_INPUT" | "PARAGRAPH" | "MULTIPLE_CHOICE", _) if !required => Value::Null,
                _ => return None,
            };
            let mut f = f.clone();
            f.as_object_mut()?.insert("response".into(), response);
            Some(f)
        })
        .collect()
}

/// "Apply to join" on a tag card, or the rules after a join: the form, asked for as it opens.
pub(in crate::ui) fn open_application(cx: &mut UiCx<'_>, guild_id: Id) {
    cx.state.account.verification = None;
    open(cx, Modal::JoinApplication { guild_id });
}

/// `Modal::JoinApplication`: the server's rules (a checkbox) and questions, then Submit
/// application (`SubmitJoinRequest`); a rules-only form is "Accept the rules of …". The
/// questions are fetched once as it opens (`FetchMemberVerification`); closing forgets them.
pub fn join_application_modal(ctx: &egui::Context, cx: &mut UiCx<'_>, guild_id: Id) {
    let name = (cx.state.guild_profile(guild_id).map(|p| p.name.clone()).filter(|n| !n.is_empty()))
        .or_else(|| cx.state.guild(guild_id).map(|g| g.name.clone()))
        .unwrap_or_else(|| "this server".into());
    if cx.state.account.verification.as_ref().is_none_or(|(g, _)| *g != guild_id) {
        let demo = demo_verification();
        cx.state.account.verification = Some((guild_id, demo.clone().map(Ok)));
        if demo.is_none() {
            cx.cmd.send(Command::Account(AccountCommand::FetchMemberVerification { guild_id }));
        }
    }
    let status = op_state(cx.state, cx.view.server_menu_ui.op).cloned();
    let rules_only = |v: &crate::model::MemberVerification| !v.form_fields.is_empty() && v.form_fields.iter().all(|f| field_kind(f) == "TERMS");
    if let Some(OpState::Done(joined)) = status {
        let rules = matches!(&cx.state.account.verification, Some((_, Some(Ok(v)))) if rules_only(v));
        let text = match joined {
            Some(_) if rules => format!("You can now talk in {name}."),
            Some(_) => format!("You joined {name}."),
            None => format!("Application sent to {name}."),
        };
        cx.view.toast(text, false);
        // The tag card keeps showing "Application sent" (its `ops` entry stays).
        cx.view.server_menu_ui.op = None;
        cx.state.account.verification = None;
        return close(cx);
    }
    let busy = matches!(status, Some(OpState::Pending));
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let loaded = match &cx.state.account.verification {
        Some((_, Some(r))) => Some(r.clone()),
        _ => None,
    };
    let m = &mut cx.view.server_menu_ui;
    if let Some(Ok(v)) = &loaded
        && m.apply.len() != v.form_fields.len()
    {
        m.apply = v.form_fields.iter().map(|f| match field_kind(f) {
            "TERMS" => Answer::Terms(false),
            "MULTIPLE_CHOICE" => Answer::Choice(None),
            _ => Answer::Text(String::new()),
        }).collect();
    }
    let rules = matches!(&loaded, Some(Ok(v)) if rules_only(v));
    let title = if rules { format!("Accept the rules of {name}") } else { format!("Apply to join {name}") };
    let mut retry = false;
    let resp = dialog(ctx, theme, "rc_join_application", 520.0, &title, |ui| {
        match &loaded {
            None => {
                ui.label(RichText::new("Loading the questions…").size(pal.meta()).color(pal.muted));
                None
            }
            Some(Err(_)) => {
                error_text(ui, theme, "Couldn't load the questions. Check your connection, then try again.");
                retry = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
                dialog_buttons(ui, theme, "Submit application", false, false)
            }
            Some(Ok(v)) => {
                let about = v.description.as_deref().map(str::trim).filter(|d| !d.is_empty());
                match about {
                    Some(d) => dialog_text(ui, theme, d),
                    None if !rules => dialog_text(ui, theme, "The server's moderators read every application."),
                    None => {}
                }
                let mut unknown = false;
                for (i, f) in v.form_fields.iter().enumerate() {
                    unknown |= !form_field(ui, &pal, theme, f, &mut m.apply[i], !busy, i);
                }
                if unknown {
                    error_text(ui, theme, "This server asks something Rustcord can't show yet. Apply in the official app.");
                }
                if let Some(OpState::Failed(e)) = &status {
                    error_text(ui, theme, e);
                }
                let ready = filled(&v.form_fields, &m.apply).is_some();
                let action = if busy { "Sending…" } else if rules { "Accept rules" } else { "Submit application" };
                dialog_buttons(ui, theme, action, false, ready && !busy)
            }
        }
    });
    if retry {
        cx.state.account.verification = None;
    }
    match resp.inner {
        Some(true) => {
            if let Some(Ok(v)) = loaded
                && let Some(form_fields) = filled(&v.form_fields, &cx.view.server_menu_ui.apply)
            {
                send_tracked(cx, AccountCommand::SubmitJoinRequest { guild_id, version: v.version, form_fields });
            }
        }
        Some(false) if !busy => {
            cx.state.account.verification = None;
            close(cx);
        }
        None if resp.should_close() && !busy => {
            cx.state.account.verification = None;
            close(cx);
        }
        _ => {}
    }
}

/// One field of the join form; false = a kind Rustcord can't show.
fn form_field(ui: &mut egui::Ui, pal: &Pal, theme: &crate::theme::Theme, f: &serde_json::Value, answer: &mut Answer, enabled: bool, i: usize) -> bool {
    use serde_json::Value;
    let text = |key: &str| f.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    let required = f.get("required").and_then(Value::as_bool).unwrap_or(false);
    let kind = field_kind(f);
    let label = text("label");
    let heading = |ui: &mut egui::Ui, label: &str| {
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(RichText::new(label).font(super::super::semibold(pal.label())).color(pal.text));
            if !required {
                ui.label(RichText::new("Optional").size(pal.meta()).color(pal.muted));
            }
        });
    };
    match (kind, answer) {
        ("TERMS", Answer::Terms(on)) => {
            heading(ui, "Server rules");
            let rules: Vec<&str> = f.get("values").and_then(Value::as_array).map(|v| v.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            for (n, rule) in rules.iter().enumerate() {
                ui.add(egui::Label::new(RichText::new(format!("{}. {rule}", n + 1)).size(pal.ui()).color(pal.text)).wrap());
            }
            check_row(ui, pal, "I've read and agree to the rules", on, enabled);
        }
        ("TEXT_INPUT" | "PARAGRAPH", Answer::Text(t)) => {
            heading(ui, &label);
            let limit = text_limit(kind);
            let edit = if kind == "PARAGRAPH" { TextEdit::multiline(t).desired_rows(4) } else { TextEdit::singleline(t) };
            let hint = text("placeholder");
            ui.add_enabled(enabled, edit.char_limit(limit).hint_text(hint).desired_width(f32::INFINITY));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                ui.label(RichText::new(format!("{}/{limit}", t.chars().count())).size(pal.meta()).color(pal.muted));
            });
        }
        ("MULTIPLE_CHOICE", Answer::Choice(pick)) => {
            heading(ui, &label);
            let choices: Vec<&str> = f.get("choices").and_then(Value::as_array).map(|v| v.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            for (c, choice) in choices.iter().enumerate() {
                if radio_row(ui, pal, choice, *pick == Some(c), enabled, (i, c)) {
                    *pick = Some(c);
                }
            }
        }
        _ => {
            if !label.is_empty() {
                field_label(ui, theme, &label);
            }
            return false;
        }
    }
    true
}

/// A §9 checkbox row (20 px box, label ui 14).
pub(in crate::ui) fn check_row(ui: &mut egui::Ui, pal: &Pal, label: &str, on: &mut bool, enabled: bool) {
    let font = egui::FontId::proportional(pal.ui());
    let w = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), pal.text).size().x;
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0 + w, 32.0), if enabled { Sense::click() } else { Sense::hover() });
    if enabled && resp.clicked() {
        *on = !*on;
    }
    let radius = f32::from((pal.radius / 2).max(2));
    let check = Rect::from_center_size(pos2(rect.left() + 10.0, rect.center().y), Vec2::splat(20.0));
    super::super::messages::paint_checkbox(ui.painter(), &pal.tk, check, *on, radius);
    ui.painter().text(pos2(check.right() + 8.0, rect.center().y), Align2::LEFT_CENTER, label, font, if enabled { pal.text } else { pal.muted });
    if resp.has_focus() {
        super::super::messages::focus_ring(ui, pal, rect, radius);
    }
    resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, *on, label));
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
}

/// A 32 px radio row (§9: the radio left of its label). True when picked.
fn radio_row(ui: &mut egui::Ui, pal: &Pal, label: &str, on: bool, enabled: bool, salt: (usize, usize)) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    let resp = ui.interact(rect, ui.make_persistent_id(("rc_apply_choice", salt)), if enabled { Sense::click() } else { Sense::hover() });
    if resp.hovered() && enabled {
        ui.painter().rect_filled(rect, pal.radius, pal.tk.hover);
    }
    paint_radio(ui.painter(), pal, Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), Vec2::splat(20.0)), on);
    let g = one_line(ui, label, egui::FontId::proportional(pal.ui()), pal.text, rect.width() - 44.0);
    ui.painter().galley(pos2(rect.left() + 36.0, rect.center().y - g.size().y / 2.0), g, pal.text);
    if resp.has_focus() {
        super::super::messages::focus_ring(ui, pal, rect.shrink(2.0), f32::from(pal.radius));
    }
    resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, enabled, on, label));
    enabled && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Test hook `RUSTCORD_OPEN=modal:apply` / `modal:apply-rules`: sample questions (rules, a
/// line, a paragraph, a choice) / only the rules, instead of a fetch.
fn demo_verification() -> Option<crate::model::MemberVerification> {
    let open = std::env::var("RUSTCORD_OPEN").unwrap_or_default();
    let has = |n: &str| open.split(',').any(|s| s.trim() == n);
    let rules_only = has("modal:apply-rules");
    if !rules_only && !has("modal:apply") {
        return None;
    }
    let terms = serde_json::json!({"field_type":"TERMS","label":"Read and agree to the server rules","values":["Be kind to each other.","No spam or self-promotion.","Keep it about building things."],"required":true,"description":null,"automations":null});
    let mut form_fields = vec![terms];
    if !rules_only {
        form_fields.extend([
            serde_json::json!({"field_type":"TEXT_INPUT","label":"What do you build with Rust?","placeholder":"A game, a CLI, a chat client…","required":true,"description":null,"automations":null}),
            serde_json::json!({"field_type":"PARAGRAPH","label":"Anything else we should know?","required":false,"description":null,"automations":null}),
            serde_json::json!({"field_type":"MULTIPLE_CHOICE","label":"How did you find us?","choices":["A friend","Server discovery","Somewhere else"],"required":true,"description":null,"automations":null}),
        ]);
    }
    let description = (!rules_only).then(|| "Tell us a bit about you. A moderator reads every application.".to_owned());
    Some(crate::model::MemberVerification { version: Some("2026-11-01T12:00:00+00:00".into()), description, form_fields })
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invite_codes_from_links_and_bare_codes() {
        assert_eq!(parse_code(" https://discord.gg/cool-people ").as_deref(), Some("cool-people"));
        assert_eq!(parse_code("discord.com/invite/hTKzmak").as_deref(), Some("hTKzmak"));
        assert_eq!(parse_code("hTKzmak").as_deref(), Some("hTKzmak"));
        assert_eq!(parse_code("not a code"), None);
        assert_eq!(parse_code("x"), None);
    }


    #[test]
    fn join_form_answers_fill_every_field() {
        use serde_json::json;
        let fields = vec![
            json!({"field_type":"TERMS","label":"Rules","values":["Be kind."],"required":true,"automations":null,"extra":7}),
            json!({"field_type":"TEXT_INPUT","label":"Why?","required":true}),
            json!({"field_type":"PARAGRAPH","label":"More","required":false}),
            json!({"field_type":"MULTIPLE_CHOICE","label":"From","choices":["A","B"],"required":true}),
        ];
        let answers = |terms, text: &str, choice| vec![Answer::Terms(terms), Answer::Text(text.into()), Answer::Text(String::new()), Answer::Choice(choice)];
        let out = filled(&fields, &answers(true, "  Tools  ", Some(1))).expect("all required answered");
        assert_eq!(out[0]["response"], json!(true));
        assert_eq!(out[0]["extra"], json!(7), "unknown keys go back unchanged");
        assert_eq!(out[1]["response"], json!("Tools"), "trimmed");
        assert_eq!(out[2]["response"], serde_json::Value::Null, "optional, unanswered");
        assert_eq!(out[3]["response"], json!(1), "the choice's index");
        assert_eq!(filled(&fields, &answers(false, "x", Some(0))), None, "rules not accepted");
        assert_eq!(filled(&fields, &answers(true, "   ", Some(0))), None, "blank text");
        assert_eq!(filled(&fields, &answers(true, "x", None)), None, "no choice");
        assert_eq!(filled(&fields, &answers(true, "x", Some(2))), None, "no such choice");
        let long = filled(&fields, &answers(true, &"a".repeat(400), Some(0))).unwrap();
        assert_eq!(long[1]["response"].as_str().map(str::len), Some(150));
        let odd = vec![json!({"field_type":"VERIFICATION","label":"?","required":false})];
        assert_eq!(filled(&odd, &[Answer::Text(String::new())]), None, "a kind Rustcord can't show");
    }

}
