//! The user panel's "Voice connected" popout: the voice server, ping and packet loss, and the
//! privacy section (a green lock while the call is end-to-end encrypted, the voice privacy code
//! that changes when people join or leave, and a code per Go Live). The numbers come from
//! `voice::details`: the ping is the voice heartbeat's round trip, the loss is counted from the
//! audio that arrives; nothing is sent for them. The popout repaints once a second while it is open.

use super::*;
use crate::voice::details::{self, Details, E2ee};
use egui::RichText;
use std::time::Duration;

/// How good the ping is, for the colour of its dot.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Quality {
    Good,
    Fair,
    Poor,
}

fn ping_quality(rtt: Duration) -> Quality {
    match rtt.as_millis() {
        0..=99 => Quality::Good,
        100..=249 => Quality::Fair,
        _ => Quality::Poor,
    }
}

fn loss_quality(pct: f32) -> Quality {
    if pct < 2.0 {
        Quality::Good
    } else if pct < 8.0 {
        Quality::Fair
    } else {
        Quality::Poor
    }
}

/// "38 ms"; "Measuring…" before the first heartbeat answer.
fn ping_text(rtt: Option<Duration>) -> String {
    rtt.map_or_else(|| "Measuring…".to_owned(), |r| format!("{} ms", r.as_millis()))
}

/// "0.4%", "12%"; "Measuring…" until a window of packets has arrived.
fn loss_text(pct: Option<f32>) -> String {
    match pct {
        None => "Measuring…".to_owned(),
        Some(p) if p < 10.0 => format!("{p:.1}%"),
        Some(p) => format!("{p:.0}%"),
    }
}

/// The server name without its port.
fn host(server: &str) -> &str {
    server.rsplit_once(':').map_or(server, |(h, _)| h)
}

/// A code in groups of five, as two lines of three groups (30 digits) so it fits the popout.
fn code_lines(code: &str) -> Vec<String> {
    code.split_whitespace().collect::<Vec<_>>().chunks(3).map(|g| g.join("  ")).collect()
}

/// The clickable "Voice connected" word area: opens the popout above it. `rect` covers the top line.
pub(super) fn word(ui: &mut egui::Ui, cx: &mut UiCx<'_>, rect: Rect) {
    let resp = ui.interact(rect, ui.make_persistent_id("voice_details"), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Voice connection details"));
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let owners = |key: &str| {
        crate::voice::video::stream::parse_stream_key(key)
            .and_then(|(_, _, owner)| cx.state.users.get(&owner))
            .map_or_else(|| "A stream".to_owned(), |u| format!("{}'s stream", u.display_name()))
    };
    let d = details::snapshot();
    let streams: Vec<(String, String)> = d.streams.iter().map(|(k, c)| (owners(k), c.clone())).collect();
    let tk = cx.theme.tokens();
    let colors = [tk.positive_text, tk.attention, cx.theme.colors.danger.to_color32()];
    let (text, muted) = (cx.theme.colors.text.to_color32(), cx.theme.colors.text_muted.to_color32());
    let open = egui::Popup::menu(&resp).align(egui::RectAlign::TOP_START).gap(6.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        crate::ui::messages::menu_setup(ui);
        ui.set_width(300.0);
        body(ui, &d, &streams, colors, (text, muted));
    });
    if open.is_some() {
        ui.ctx().request_repaint_after(Duration::from_secs(1));
    }
}

fn body(ui: &mut egui::Ui, d: &Details, streams: &[(String, String)], colors: [Color32; 3], (text, muted): (Color32, Color32)) {
    let dot = |q: Quality| colors[q as usize];
    section(ui, "Connection", muted);
    row(ui, "Server", &d.server.as_deref().map_or_else(|| "Connecting…".to_owned(), |s| host(s).to_owned()), None, (text, muted));
    row(ui, "Ping", &ping_text(d.rtt), d.rtt.map(|r| dot(ping_quality(r))), (text, muted));
    row(ui, "Packet loss", &loss_text(d.loss_pct), d.loss_pct.map(|p| dot(loss_quality(p))), (text, muted));
    ui.add_space(8.0);
    section(ui, "Privacy", muted);
    let (label, color) = match &d.e2ee {
        E2ee::On(_) => ("End-to-end encrypted", colors[0]),
        E2ee::Pending => ("Securing the call…", colors[1]),
        E2ee::Off => ("Not end-to-end encrypted", muted),
    };
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::hover());
        icons::paint(ui.painter(), if matches!(d.e2ee, E2ee::On(_)) { Icon::Lock } else { Icon::Unlock }, r, color, Color32::TRANSPARENT);
        ui.label(RichText::new(label).color(color).strong());
    });
    if let E2ee::On(code) = &d.e2ee {
        code_block(ui, "Voice privacy code", code, (text, muted));
    }
    for (name, code) in streams {
        code_block(ui, &format!("{name}: privacy code"), code, (text, muted));
    }
    if matches!(d.e2ee, E2ee::On(_)) {
        ui.add_space(4.0);
        // A menu's layout is justified, which would stretch the wrapped lines' spaces.
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.label(RichText::new("Everyone in the call sees the same code. It changes when someone joins or leaves. If yours is different from theirs, the call is not private.").small().color(muted));
        });
    }
}

fn section(ui: &mut egui::Ui, title: &str, muted: Color32) {
    ui.label(RichText::new(title).small().strong().color(muted));
}

fn row(ui: &mut egui::Ui, label: &str, value: &str, dot: Option<Color32>, (text, muted): (Color32, Color32)) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).color(muted));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(value).color(text));
            if let Some(c) = dot {
                let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 4.0, c);
            }
        });
    });
}

fn code_block(ui: &mut egui::Ui, title: &str, code: &str, (text, muted): (Color32, Color32)) {
    ui.add_space(4.0);
    ui.label(RichText::new(title).color(muted));
    for line in code_lines(code) {
        ui.label(RichText::new(line).monospace().size(15.0).color(text));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ping_and_loss_read_plainly_and_get_a_colour() {
        assert_eq!((ping_text(None).as_str(), ping_text(Some(Duration::from_millis(38))).as_str()), ("Measuring…", "38 ms"));
        assert_eq!((loss_text(None).as_str(), loss_text(Some(0.44)).as_str(), loss_text(Some(12.3)).as_str()), ("Measuring…", "0.4%", "12%"));
        assert_eq!([99, 100, 249, 250].map(|m| ping_quality(Duration::from_millis(m))), [Quality::Good, Quality::Fair, Quality::Fair, Quality::Poor]);
        assert_eq!([0.0, 1.9, 2.0, 7.9, 8.0].map(loss_quality), [Quality::Good, Quality::Good, Quality::Fair, Quality::Fair, Quality::Poor]);
    }

    #[test]
    fn the_server_loses_its_port_and_a_code_breaks_into_lines() {
        assert_eq!(host("c-fra.example:443"), "c-fra.example");
        assert_eq!(host("nohost"), "nohost");
        assert_eq!(code_lines("11111 22222 33333 44444 55555 66666"), ["11111  22222  33333", "44444  55555  66666"]);
    }
}
