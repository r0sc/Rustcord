//! AutoMod in chat: the alert card of a type 24 message (who wrote what, which rule caught it)
//! and the notice under a send Discord refused (blocked by AutoMod, could not be delivered).

use super::*;
use crate::api::{AUTOMOD_BLOCKED, NOT_DELIVERED};

/// `type` of the embed in an AutoMod alert message.
const ALERT_EMBED: &str = "auto_moderation_message";

/// Why a send failed, when it deserves a notice of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    AutoMod,
    NotDelivered,
}

/// The failure behind a pending message's error text (`api::error_from` words them from
/// Discord's error codes 200000, 200001 and 50007).
pub(super) fn failure(err: &str) -> Option<Failure> {
    match err {
        AUTOMOD_BLOCKED => Some(Failure::AutoMod),
        NOT_DELIVERED => Some(Failure::NotDelivered),
        _ => None,
    }
}

/// The notice above the "Not sent" chip: an icon, what happened and that only I see it.
pub(super) fn notice(ui: &mut egui::Ui, pal: &Pal, f: Failure) {
    let (icon, text) = match f {
        Failure::AutoMod => (Icon::Shield, AUTOMOD_BLOCKED),
        Failure::NotDelivered => (Icon::Info, NOT_DELIVERED),
    };
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
        icons::paint(ui.painter(), icon, r.translate(vec2(0.0, 2.0)), pal.danger, pal.bg);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(RichText::new(text).color(pal.text));
            ui.label(RichText::new("Only you can see this.").size(pal.meta()).color(pal.muted));
        });
    });
}

/// Whether `e` is the embed of an AutoMod alert.
pub(super) fn is_alert(e: &Embed) -> bool {
    e.kind.as_deref() == Some(ALERT_EMBED)
}

/// What an alert embed says. The fields are the ones Discord names: `rule_name`, `channel_id`,
/// `keyword` and `keyword_matched_content`; the text is the embed's description.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Alert {
    pub text: String,
    pub rule: Option<String>,
    pub channel: Option<Id>,
    pub keyword: Option<String>,
}

pub(super) fn parse(e: &Embed, content: &str) -> Alert {
    let field = |name: &str| e.fields.iter().find(|f| f.name == name).map(|f| f.value.trim()).filter(|v| !v.is_empty());
    Alert {
        text: e.description.clone().filter(|d| !d.is_empty()).unwrap_or_else(|| content.to_owned()),
        rule: field("rule_name").map(str::to_owned),
        channel: field("channel_id").and_then(|c| c.parse().ok()).map(Id),
        // What matched, as the author wrote it, beats the rule's pattern.
        keyword: field("keyword_matched_content").or_else(|| field("keyword")).map(str::to_owned),
    }
}

/// The alert card: a left edge in `danger`, who was caught where, the text, then the rule and what matched.
pub(super) fn card(ui: &mut egui::Ui, cx: &UiCx<'_>, lc: &Lcx, msg: &Message, e: &Embed) {
    let pal = lc.pal;
    let a = parse(e, &msg.content);
    let author = cx.state.member_display_name(lc.guild_id, &msg.author, msg.member.as_ref());
    let place = a.channel.filter(|c| cx.state.channels.contains_key(c)).map(|c| format!(" in #{}", cx.state.channel_name(c))).unwrap_or_default();
    let bg = ui.painter().add(Shape::Noop);
    let rect = Frame::new()
        .inner_margin(Margin { left: 16, right: 12, top: 10, bottom: 10 })
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width().min(520.0));
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                icons::paint(ui.painter(), Icon::Shield, r, pal.danger, pal.surface);
                ui.label(RichText::new(format!("AutoMod flagged a message{place}")).family(bold_family()).color(pal.text));
            });
            ui.label(RichText::new(format!("From {author}")).size(pal.meta()).color(pal.muted));
            if !a.text.is_empty() {
                Frame::new().fill(pal.bg).corner_radius(pal.radius).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(truncate_chars(&a.text, 600)).color(pal.text));
                });
            }
            let mut meta = Vec::new();
            meta.extend(a.rule.as_ref().map(|r| format!("Rule: {r}")));
            meta.extend(a.keyword.as_ref().map(|k| format!("Matched: {k}")));
            if !meta.is_empty() {
                ui.label(RichText::new(meta.join("  ·  ")).size(pal.meta()).color(pal.muted));
            }
        })
        .response
        .rect;
    // The surface card with a 4 px edge, like an embed's (`embed_card`).
    let r = pal.radius;
    let inner = Rect::from_min_max(pos2(rect.left() + 4.0, rect.top()), rect.max);
    let card = CornerRadius { nw: r.saturating_sub(1), sw: r.saturating_sub(1), ne: r, se: r };
    ui.painter().set(bg, Shape::Vec(vec![Shape::rect_filled(rect, r, pal.bg.blend(pal.danger)), Shape::rect_filled(inner, card, pal.surface)]));
}

/// `RUSTCORD_MSG_DEMO=automod` (offline only): under the newest message an AutoMod alert card (rule,
/// channel, what matched), a thin alert without them, and the notices of a send blocked by
/// AutoMod and of a DM that could not be delivered.
pub(super) fn demo(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, msg: &Message) {
    if !crate::config::offline_mode() || !super::demo("automod") || cx.state.messages.get(&lc.ch).and_then(|c| c.msgs.last()).is_none_or(|m| m.id != msg.id) {
        return;
    }
    let field = |name: &str, value: String| crate::model::EmbedField { name: name.into(), value, inline: false };
    let full = Embed {
        kind: Some(ALERT_EMBED.into()),
        description: Some("free gift cards at totally-legit.example, click now".into()),
        fields: vec![field("rule_name", "Block spam links".into()), field("channel_id", lc.ch.0.to_string()), field("keyword", "*gift cards*".into()), field("keyword_matched_content", "gift cards".into())],
        ..Default::default()
    };
    let thin = Embed { kind: Some(ALERT_EMBED.into()), description: Some("a flagged message".into()), ..Default::default() };
    for e in [full, thin] {
        card(ui, cx, lc, msg, &e);
        ui.add_space(4.0);
    }
    notice(ui, &lc.pal, Failure::AutoMod);
    ui.add_space(8.0);
    notice(ui, &lc.pal, Failure::NotDelivered);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::EmbedField;

    fn field(name: &str, value: &str) -> EmbedField {
        EmbedField { name: name.into(), value: value.into(), inline: false }
    }

    #[test]
    fn an_alert_embed_gives_its_rule_channel_and_what_matched() {
        let e = Embed {
            kind: Some(ALERT_EMBED.into()),
            description: Some("buy my coins".into()),
            fields: vec![field("rule_name", "No spam"), field("channel_id", "42"), field("keyword", "coins*"), field("keyword_matched_content", "coins")],
            ..Default::default()
        };
        assert!(is_alert(&e) && !is_alert(&Embed::default()));
        assert_eq!(parse(&e, "ignored"), Alert { text: "buy my coins".into(), rule: Some("No spam".into()), channel: Some(Id(42)), keyword: Some("coins".into()) });
    }

    #[test]
    fn a_thin_alert_falls_back_to_the_content_and_skips_what_it_lacks() {
        let e = Embed { fields: vec![field("keyword", "x*"), field("channel_id", "not a number"), field("rule_name", " ")], ..Default::default() };
        assert_eq!(parse(&e, "the text"), Alert { text: "the text".into(), rule: None, channel: None, keyword: Some("x*".into()) });
    }

    #[test]
    fn refused_sends_are_told_apart_by_the_words_the_api_gives_them() {
        assert_eq!(failure(AUTOMOD_BLOCKED), Some(Failure::AutoMod));
        assert_eq!(failure(NOT_DELIVERED), Some(Failure::NotDelivered));
        assert_eq!(failure("Not allowed: Missing Access"), None);
    }
}
