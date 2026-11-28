//! An app's buttons under its message: rows of up to five, in the app's colours (primary,
//! secondary, success, danger) and link buttons. A click is one `POST /interactions` on the
//! user's click (`ChatCommand::ComponentClick`); the app answers with an edit or a new message.
//! The clicked button stays dimmed for Discord's three seconds. Nothing here moves at rest.

use super::*;
use crate::backend::{ChatCommand, Command, ComponentClick};
use crate::model::{component_type as ct, Component};
use crate::state::chat::Click;

/// Gap between buttons and between rows.
const GAP: f32 = 8.0;

/// The rows of `msg`, drawn under its other parts. No rows, no space.
pub(super) fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message) {
    for row in msg.component_rows() {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(GAP, GAP);
            for c in row.components.iter().take(5) {
                if c.kind == ct::BUTTON {
                    button_of(ui, cx, lc, msg, c);
                }
            }
        });
    }
}

/// Hash of what sets the height of the rows (the row cache).
pub(super) fn height_key(m: &Message) -> impl Hash + use<> {
    let rows = m.component_rows().count();
    let children: usize = m.component_rows().map(|r| r.components.len()).sum();
    let text: usize = m.component_rows().flat_map(|r| &r.components).map(|c| c.label.as_ref().map_or(0, String::len)).sum();
    (rows, children, text)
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
    let label = c.label.clone().unwrap_or_default();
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
    let shown = if outward { format!("{label}\u{2003}") } else { label };
    let resp = button(ui, &pal, kind, &shown, enabled);
    if outward {
        let at = Rect::from_center_size(pos2(resp.rect.right() - 16.0 - 6.0, resp.rect.center().y), Vec2::splat(16.0));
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
    if !resp.clicked() {
        return;
    }
    if link {
        if let Some(url) = c.url.as_deref().filter(|u| web_url(u)) {
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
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

/// `RUSTCORD_MSG_DEMO=components` (offline only): app messages with buttons in every style.
pub(super) fn demo(cx: &mut UiCx<'_>, ch: Id, demo: impl Fn(&str) -> bool) {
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
        row(vec![btn(5, "Open the docs", None, Some("https://doc.rust-lang.org/book/"), false), btn(1, "Already used", Some("used"), None, true), btn(6, "Get premium", None, None, false)]),
    ];
    let m = Message {
        id: Id(newest.0.0 + (1 << 22)),
        channel_id: ch,
        guild_id,
        author,
        content: "Release 0.9 is ready. What should happen with it?".into(),
        timestamp: newest.1,
        components: rows,
        ..Message::default()
    };
    list.msgs.push(m);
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
    fn the_app_is_the_application_id_or_the_bot() {
        let mut m = Message { author: crate::model::User { id: Id(3), ..Default::default() }, ..Default::default() };
        assert_eq!(app_of(&m), Id(3));
        m.application_id = Some(Id(8));
        assert_eq!(app_of(&m), Id(8));
    }
}
