//! Add a server > Start from a template (servers-001): Discord's built-in starters and "Join with a
//! template link" (`discord.new/<code>` or a bare code). Continue asks for the template's preview
//! (`ResolveTemplate`), Next opens the name and icon form, Create makes the server
//! (`CreateGuildFromTemplate`); nothing is asked or made before those clicks.

use super::join::{back_and, big_choice, stat};
use super::*;
use crate::api::guild_admin::template_code;
use crate::model::{TemplateChannel, TemplatePreview};

/// Discord's built-in starters: name, what it sets up, and the template code its card makes the
/// server from. The official dialog's codes cannot be read offline, so a starter without a
/// confirmed code is not offered (live-only: add the codes once the dialog's `POST /guilds`
/// requests have been captured).
const STARTERS: [(&str, &str, Option<&str>); 6] = [
    ("Gaming", "Voice channels and a place for game news and clips", None),
    ("School club", "Announcements, events and a channel per team", None),
    ("Study group", "Homework help, resources and quiet study rooms", None),
    ("Friends", "A home for chatting, plans and memes", None),
    ("Artists and creators", "Share work, get feedback and hang out", None),
    ("Local community", "Announcements, meet-ups and local help", None),
];

/// The starters Rustcord can offer: those with a code.
fn starters() -> Vec<(&'static str, &'static str, &'static str)> {
    STARTERS.iter().filter_map(|(name, about, code)| Some((*name, *about, (*code)?))).collect()
}

/// The code of the template the dialog is about: the link field's, once Continue asked for it.
fn shown_code(cx: &UiCx<'_>) -> Option<String> {
    let code = template_code(&cx.view.server_menu_ui.text)?;
    cx.state.account.template_for(code).map(|t| t.code.clone())
}

pub(super) fn template_screen(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    let pal = Pal::new(cx.theme);
    let typed = template_code(&cx.view.server_menu_ui.text).map(str::to_owned);
    let shown = shown_code(cx);
    let entry = shown.as_deref().and_then(|c| cx.state.account.template_for(c));
    let preview = entry.and_then(|t| t.result.as_ref()?.as_ref().ok()).cloned();
    let loading = entry.is_some_and(|t| t.loading);
    let failed = entry.and_then(|t| t.result.as_ref()?.as_ref().err()).cloned();
    let theme = &*cx.theme;
    let m = &mut cx.view.server_menu_ui;
    let mut starter = None;
    let resp = dialog(ctx, theme, "rc_template_server", 442.0, "Start from a template", |ui| {
        let list = starters();
        let intro = if list.is_empty() { "Paste a template link to see what it sets up before you create the server." } else { "Pick a starter, or paste a template link to see what it sets up before you create the server." };
        dialog_text(ui, theme, intro);
        if !list.is_empty() {
            ui.add_space(8.0);
            for (name, about, code) in list {
                if big_choice(ui, &pal, Icon::Copy, name).on_hover_text(about).clicked() {
                    starter = Some(code);
                }
                ui.add_space(8.0);
            }
        }
        field_label(ui, theme, "Template link");
        ui.add_enabled(!loading, TextEdit::singleline(&mut m.text).hint_text("https://discord.new/hTKzmak").desired_width(f32::INFINITY));
        super::super::hint(ui, theme, "Template links look like hTKzmak or https://discord.new/hTKzmak");
        match (&preview, loading, &failed) {
            (Some(p), ..) => {
                ui.add_space(8.0);
                preview_card(ui, &pal, p);
            }
            (_, true, _) => {
                ui.add_space(8.0);
                ui.add(egui::Spinner::new().size(16.0).color(pal.muted));
            }
            (_, _, Some(e)) => error_text(ui, theme, e),
            _ => {}
        }
        let action = if preview.is_some() { "Next" } else { "Continue" };
        back_and(ui, &pal, action, !loading && (preview.is_some() || typed.is_some()))
    });
    if let Some(code) = starter {
        m.text = code.to_owned();
        ask(cx, code);
        return;
    }
    match resp.inner {
        Some(true) => match (preview, typed) {
            (Some(p), _) => {
                let m = &mut cx.view.server_menu_ui;
                m.template = Some(p.code.clone());
                m.text = format!("{}'s server", cx.state.me.as_ref().map(|u| u.display_name().to_owned()).unwrap_or_default());
                m.step = Step::Create;
            }
            (None, Some(code)) => ask(cx, &code),
            _ => {}
        },
        Some(false) => super::join::back_to_start(cx),
        None if resp.should_close() => close(cx),
        None => {}
    }
}

/// A template link in chat (`discord.new/<code>`, `discord.com/template/<code>`) opens this dialog on that
/// template instead of the browser, and asks for its preview (the click on the link is the user's own).
/// False for any other link. Creating the server still waits for Next and Create.
pub fn open_link(cx: &mut UiCx<'_>, url: &str) -> bool {
    let Some(code) = template_code(url).map(str::to_owned) else { return false };
    super::open(cx, Modal::JoinServer);
    let m = &mut cx.view.server_menu_ui;
    (m.step, m.text) = (Step::Template, format!("https://discord.new/{code}"));
    ask(cx, &code);
    true
}

/// Continue: one `ResolveTemplate` for `code`, unless it is loading or already answered.
fn ask(cx: &mut UiCx<'_>, code: &str) {
    if cx.state.account.request_template(code) {
        cx.cmd.send(Command::Account(AccountCommand::ResolveTemplate { code: code.to_owned() }));
    }
}

/// The template: its name, description, who made it, how often it was used, what it sets up.
fn preview_card(ui: &mut egui::Ui, pal: &Pal, p: &TemplatePreview) {
    egui::Frame::new().fill(pal.bg).corner_radius(pal.card_radius()).inner_margin(12).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(&p.name).font(super::super::semibold(pal.heading())).color(pal.text));
        if let Some(d) = &p.description {
            ui.add(egui::Label::new(RichText::new(d).size(pal.meta()).color(pal.muted)).wrap());
        }
        let used = match p.usage_count {
            1 => "Used once".to_owned(),
            n => format!("Used {n} times"),
        };
        let by = p.creator.as_ref().map(|c| format!(" · by {c}")).unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            stat(ui, pal, pal.muted, &format!("{used}{by}"));
        });
        let channels = format!("{} text and {} voice channels, {} roles", p.text_channels(), p.voice_channels(), p.roles);
        ui.label(RichText::new(channels).size(pal.meta()).color(pal.muted));
        if !p.channels.is_empty() {
            ui.add_space(6.0);
            egui::ScrollArea::vertical().id_salt("rc_template_channels").max_height(132.0).auto_shrink([false, true]).show(ui, |ui| {
                for c in &p.channels {
                    channel_line(ui, pal, c);
                }
            });
        }
    });
}

fn channel_line(ui: &mut egui::Ui, pal: &Pal, c: &TemplateChannel) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
    let x = rect.left() + if c.nested { 14.0 } else { 0.0 };
    if c.kind == 4 {
        let font = super::super::semibold(pal.meta());
        ui.painter().text(pos2(x, rect.center().y), Align2::LEFT_CENTER, &c.name, font, pal.muted);
        return;
    }
    let icon = if matches!(c.kind, 2 | 13) { Icon::Voice } else { Icon::Text };
    icons::paint(ui.painter(), icon, Rect::from_center_size(pos2(x + 8.0, rect.center().y), Vec2::splat(14.0)), pal.muted, Color32::TRANSPARENT);
    ui.painter().text(pos2(x + 22.0, rect.center().y), Align2::LEFT_CENTER, &c.name, egui::FontId::proportional(pal.meta() + 1.0), pal.text);
}

/// `RUSTCORD_OFFLINE=1 RUSTCORD_OPEN=modal:join-server RUSTCORD_ADD_SERVER_DEMO=<step>`: once, the
/// dialog opens at `template` (the link field; starters show only once their codes are known), `preview` (a made-up template shown) or
/// `create` (the form of that template). Local state only; nothing is asked or sent.
pub(super) fn demo(cx: &mut UiCx<'_>) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let Some(step) = crate::config::offline_mode().then(|| std::env::var("RUSTCORD_ADD_SERVER_DEMO").ok()).flatten() else { return };
    ONCE.call_once(|| {
        if step == "template" {
            return;
        }
        let channel = |name: &str, kind, nested| TemplateChannel { name: name.into(), kind, nested };
        let preview = TemplatePreview {
            code: "hTKzmak".into(),
            name: "Study group".into(),
            description: Some("Homework help, resources and quiet study rooms.".into()),
            usage_count: 1204,
            creator: Some("Ana".into()),
            roles: 2,
            channels: vec![
                channel("welcome", 0, false),
                channel("Text channels", 4, false),
                channel("general", 0, true),
                channel("homework-help", 0, true),
                channel("Voice channels", 4, false),
                channel("Study room", 2, true),
            ],
        };
        let m = &mut cx.view.server_menu_ui;
        m.text = "https://discord.new/hTKzmak".into();
        m.step = Step::Template;
        cx.state.account.template = Some(crate::state::account::TemplateEntry { code: "hTKzmak".into(), loading: false, result: Some(Ok(preview)) });
        if step == "create" {
            m.template = Some("hTKzmak".into());
            m.text = "Ferris's server".into();
            m.step = Step::Create;
        }
    });
    if step == "template" && cx.view.server_menu_ui.step == Step::Start {
        cx.view.server_menu_ui.step = Step::Template;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_template_links_open_the_dialog() {
        for link in ["https://discord.new/hTKzmak", "https://discord.com/template/hTKzmak?x=1", "http://www.discordapp.com/template/ab-c_d"] {
            assert!(template_code(link).is_some(), "{link}");
        }
        for other in ["https://discord.gg/hTKzmak", "https://example.com/template/hTKzmak", "https://discord.new.evil.example/hTKzmak", "https://discord.new/"] {
            assert!(template_code(other).is_none(), "{other}");
        }
    }

    #[test]
    fn only_starters_with_a_known_code_are_offered() {
        assert!(starters().iter().all(|(_, _, code)| template_code(code).is_some()));
        assert_eq!(starters().len(), STARTERS.iter().filter(|s| s.2.is_some()).count());
        assert!(STARTERS.iter().all(|(name, about, _)| !name.is_empty() && !about.is_empty()));
    }
}
