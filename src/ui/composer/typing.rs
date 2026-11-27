//! The line under the composer: who is typing, and the slowmode countdown.

use super::*;

/// "A is typing…" with three pulsing dots under the box, and while slowmode / a send cooldown
/// holds (`wait_ms`) a clock with the m:ss countdown on the right; the space is always
/// reserved, like Discord's. Repaints only while someone types (dot steps, then the prune
/// deadline) or the countdown runs.
pub(super) fn typing_line(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, ch: Id, wait_ms: u64) {
    let now = Instant::now();
    if !cx.state.chat.typing.is_empty()
        && let Some(next) = cx.state.prune_typing(now)
    {
        ui.ctx().request_repaint_after(next);
    }
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), TYPING_H), Sense::hover());
    let size = pal.meta() - 0.5;
    if wait_ms > 0 {
        let s = wait_ms.div_ceil(1000);
        let g = ui.painter().layout_no_wrap(format!("{}:{:02}", s / 60, s % 60), FontId::proportional(size), pal.muted);
        let text_pos = pos2(rect.right() - 8.0 - g.size().x, rect.center().y - g.size().y / 2.0);
        let clock = pos2(text_pos.x - 10.0, rect.center().y);
        super::super::icons::paint(ui.painter(), super::super::icons::Icon::Clock, Rect::from_center_size(clock, Vec2::splat(14.0)), pal.muted, Color32::TRANSPARENT);
        let hit = Rect::from_min_max(pos2(clock.x - 7.0, rect.top()), pos2(rect.right() - 8.0, rect.bottom()));
        ui.painter().galley(text_pos, g, pal.muted);
        ui.interact(hit, ui.make_persistent_id("rc_slowmode"), Sense::hover()).on_hover_text(format!("You can send again in {s} s"));
        ui.ctx().request_repaint_after(Duration::from_millis(wait_ms.min(1000)));
    }
    let Some(text) = cx.state.typing_text(ch, now) else { return };
    let names = cx.state.typing_users(ch, now);
    let p = ui.painter();
    // Reduced motion: the dots stand still at one alpha and nothing repaints for them.
    let still = super::super::motion::secs(ui.ctx(), 1.0) == 0.0;
    let t = ui.input(|i| i.time) * 3.0;
    let step = t as usize % 3;
    for i in 0..3 {
        let alpha = if still { 0.6 } else if i == step { 1.0 } else { 0.35 };
        p.circle_filled(pos2(rect.left() + 12.0 + i as f32 * 6.0, rect.center().y), 2.2, pal.text.gamma_multiply(alpha));
    }
    if !still {
        ui.ctx().request_repaint_after(Duration::from_secs_f64((1.0 - t.fract()) / 3.0));
    }
    let mut job = typing_job(&text, &names, FontId::proportional(size), FontId::new(size, bold_family()), pal.muted, pal.text);
    // TypingTweaks: avatars before the text, role colours on the names.
    crate::plugins::chat::tint_typing_names(cx.state, cx.theme, ch, &mut job, pal.bg);
    let x = rect.left() + 32.0 + crate::plugins::chat::typing_avatars(ui, cx, ch, pos2(rect.left() + 32.0, rect.center().y));
    let g = ui.painter().layout_job(job);
    ui.painter().galley(pos2(x, rect.center().y - g.size().y / 2.0), g, pal.muted);
}

/// The typing text with the names in bold.
pub(super) fn typing_job(text: &str, names: &[String], font: FontId, bold: FontId, color: Color32, strong: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut rest = text;
    for name in names {
        let Some(i) = rest.find(name.as_str()) else { break };
        job.append(&rest[..i], 0.0, TextFormat::simple(font.clone(), color));
        job.append(name, 0.0, TextFormat::simple(bold.clone(), strong));
        rest = &rest[i + name.len()..];
    }
    job.append(rest, 0.0, TextFormat::simple(font, color));
    job
}
