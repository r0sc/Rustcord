//! The gate before a channel opens, in place of its messages and composer: an age-restricted
//! channel asks first (once per session), an account Discord does not allow adult content for
//! is blocked. A thread follows its parent. Age assurance itself is Discord's own service and
//! is not built: a blocked account is told to use Discord's apps.

use super::*;
use crate::model::Channel;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::ui) enum Gate {
    /// The account may not see adult content.
    Blocked,
    /// Asks "continue?" before the first look.
    Age,
    /// A spoiler channel: its name and topic, once, before the first look.
    Spoiler,
}

/// The channel a gate depends on: `ch`, or a thread's parent.
fn source<'a>(state: &'a AppState, ch: &'a Channel) -> &'a Channel {
    ch.parent_id.filter(|_| ch.is_thread()).and_then(|p| state.channels.get(&p)).unwrap_or(ch)
}

/// Whether the server of `src` is 18+: then the age question is about the server, asked once for
/// all its channels.
fn server_restricted(state: &AppState, src: &Channel) -> bool {
    src.guild_id.and_then(|g| state.guild(g)).is_some_and(|g| g.age_restricted())
}

/// What an answer to `gate` is remembered for: the server for the age question of an 18+ server,
/// else the channel.
fn ack_key(state: &AppState, src: &Channel, gate: Gate) -> Id {
    match src.guild_id.filter(|_| gate == Gate::Age && server_restricted(state, src)) {
        Some(g) => g,
        None => src.id,
    }
}

/// Which gate stands in front of `src` for an account that is (`minor`) or is not allowed adult
/// content, given what was already acknowledged. `server`: its server is 18+. DMs have none.
pub(super) fn needed(src: &Channel, server: bool, minor: bool, acked: impl Fn(Gate) -> bool) -> Option<Gate> {
    src.guild_id?;
    if src.nsfw || server {
        if minor {
            return Some(Gate::Blocked);
        }
        if !acked(Gate::Age) {
            return Some(Gate::Age);
        }
    }
    if src.is_spoiler() && !acked(Gate::Spoiler) {
        return Some(Gate::Spoiler);
    }
    None
}

fn acked_id() -> egui::Id {
    egui::Id::unique("rc_gate_acked")
}

fn is_acked(ctx: &egui::Context, ch: Id, gate: Gate) -> bool {
    ctx.data(|d| d.get_temp::<HashSet<(Id, Gate)>>(acked_id())).is_some_and(|s| s.contains(&(ch, gate)))
}

/// The gate in front of `ch` this pass, if any. While one stands, the channel's history is not
/// fetched and it is not marked read (ui/mod.rs `selection_effects`).
pub(in crate::ui) fn current(ctx: &egui::Context, state: &AppState, ch: Id) -> Option<Gate> {
    let src = source(state, state.channels.get(&ch)?);
    let minor = state.me.as_ref().is_some_and(|me| me.age_blocked());
    needed(src, server_restricted(state, src), minor, |g| is_acked(ctx, ack_key(state, src, g), g))
}

/// Draws the gate; "Continue" remembers the answer for this channel until Rustcord closes.
pub(in crate::ui) fn show(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, ch: Id, gate: Gate) {
    let src_channel = cx.state.channels.get(&ch).map(|c| source(cx.state, c));
    let src = src_channel.map_or(ch, |c| c.id);
    let server = src_channel.is_some_and(|c| server_restricted(cx.state, c));
    let what = if server { "server" } else { "channel" };
    let (icon, title, body) = match gate {
        Gate::Blocked => (Icon::Lock, format!("You can't view this {what}"), "It is age-restricted, and your account isn't allowed to see adult content. Discord decides this from your age; you can check it in Discord's own apps."),
        Gate::Age => (Icon::Shield, format!("This {what} is age-restricted"), "It may contain content that isn't suitable for everyone. You have to be an adult to continue."),
        Gate::Spoiler => (Icon::EyeOff, "This is a spoiler channel".to_owned(), "What is said here may spoil something for you. Its name and topic are below."),
    };
    let (mut go, mut leave) = (false, false);
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.5 - 130.0).max(24.0));
        ui.set_max_width(420.0);
        let (r, _) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::hover());
        icons::paint(ui.painter(), icon, r, if gate == Gate::Blocked { pal.danger } else { pal.muted }, pal.bg);
        ui.add_space(8.0);
        ui.label(RichText::new(title).family(bold_family()).size(pal.size + 6.0).color(pal.text));
        ui.add_space(4.0);
        ui.label(RichText::new(body).color(pal.muted));
        if gate == Gate::Spoiler {
            ui.add_space(12.0);
            ui.label(RichText::new(format!("#{}", cx.state.channel_name(src))).family(bold_family()).color(pal.text));
            if let Some(topic) = cx.state.channels.get(&src).and_then(|c| c.topic.as_deref()).map(str::trim).filter(|t| !t.is_empty()) {
                ui.label(RichText::new(truncate_chars(topic, 300)).color(pal.muted));
            }
        }
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            // Centred by hand: the row is as wide as its two buttons.
            let w = if gate == Gate::Blocked { 80.0 } else { 170.0 };
            ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
            if gate != Gate::Blocked {
                let r = button(ui, pal, Btn::Primary, "Continue", true);
                // The default key answer is the one that does nothing irreversible.
                go = r.clicked();
            }
            leave = button(ui, pal, Btn::Secondary, "Go back", true).clicked();
        });
    });
    if go {
        let key = src_channel.map_or(src, |c| ack_key(cx.state, c, gate));
        ui.ctx().data_mut(|d| d.get_temp_mut_or_default::<HashSet<(Id, Gate)>>(acked_id()).insert((key, gate)));
        ui.ctx().request_repaint();
    }
    if leave {
        go_back(cx, ch);
    }
}

/// "Go back": the first channel of the server that has no gate of its own, else the DMs (an 18+
/// server has none: always the DMs).
fn go_back(cx: &mut UiCx<'_>, from: Id) {
    let Some(guild) = cx.state.channels.get(&from).and_then(|c| c.guild_id) else { return };
    if cx.state.guild(guild).is_some_and(|g| g.age_restricted()) {
        cx.state.select_guild(None);
        return;
    }
    let open = cx.state.sidebar_channels(guild).into_iter().find_map(|it| match it {
        crate::state::SidebarItem::Channel { id } if id != from => cx.state.channels.get(&id).filter(|c| c.is_text_chat() && !c.nsfw).map(|c| c.id),
        _ => None,
    });
    match open {
        Some(c) => cx.state.select_channel(c),
        None => cx.state.select_guild(None),
    }
}

/// `RUSTCORD_MSG_DEMO=spoiler` makes the open channel a spoiler channel with a topic. /// `RUSTCORD_MSG_DEMO=age` (offline only) makes the open channel age-restricted, `age-teen` also
/// an account that may not see adult content: the gate shows (once per run). `age-server` makes the
/// whole server 18+ instead.
pub(super) fn demo(cx: &mut UiCx<'_>, ch: Id) {
    if !crate::config::offline_mode() || !(demo_flag("age") || demo_flag("age-teen") || demo_flag("age-server") || demo_flag("spoiler")) {
        return;
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // `age-server`: the whole server is 18+, the channel itself is not.
        if demo_flag("age-server") && let Some(g) = cx.state.channels.get(&ch).and_then(|c| c.guild_id) && let Some(g) = cx.state.guilds.iter_mut().find(|x| x.id == g) {
            g.nsfw_level = 3;
        }
        if let Some(c) = cx.state.channels.get_mut(&ch) {
            c.nsfw = !demo_flag("spoiler") && !demo_flag("age-server");
            if demo_flag("spoiler") {
                c.flags |= crate::model::SPOILER_FLAG;
                c.topic.get_or_insert_with(|| "The season finale, plot twists and all".into());
            }
        }
        if demo_flag("age-teen") && let Some(me) = cx.state.me.as_mut() {
            me.nsfw_allowed = Some(false);
        }
    });
}

fn demo_flag(flag: &str) -> bool {
    super::demo(flag)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel(guild: Option<u64>, nsfw: bool) -> Channel {
        Channel { id: Id(5), guild_id: guild.map(Id), nsfw, ..Default::default() }
    }

    #[test]
    fn an_age_restricted_channel_asks_once_and_a_minor_is_blocked() {
        let none = |_: Gate| false;
        assert_eq!(needed(&channel(Some(1), false), false, false, none), None);
        assert_eq!(needed(&channel(Some(1), true), false, false, none), Some(Gate::Age));
        assert_eq!(needed(&channel(Some(1), true), false, false, |g| g == Gate::Age), None, "answered");
        assert_eq!(needed(&channel(Some(1), true), false, true, |g| g == Gate::Age), Some(Gate::Blocked), "an answer never lets a minor in");
        assert_eq!(needed(&channel(None, true), false, true, none), None, "DMs have no gate");
        let spoiler = Channel { flags: crate::model::SPOILER_FLAG, ..channel(Some(1), false) };
        assert_eq!(needed(&spoiler, false, false, none), Some(Gate::Spoiler));
        assert_eq!(needed(&spoiler, false, false, |g| g == Gate::Spoiler), None, "told once");
        assert_eq!(needed(&spoiler, false, true, none), Some(Gate::Spoiler), "no age check, a minor reads spoilers too");
        let both = Channel { nsfw: true, ..spoiler };
        assert_eq!(needed(&both, false, false, |g| g == Gate::Age), Some(Gate::Spoiler), "the age question comes first, then the notice");
    }

    #[test]
    fn an_age_restricted_server_gates_all_its_channels_once() {
        let none = |_: Gate| false;
        let plain = channel(Some(1), false);
        assert_eq!(needed(&plain, true, false, none), Some(Gate::Age), "a plain channel of an 18+ server");
        assert_eq!(needed(&plain, true, false, |g| g == Gate::Age), None, "answered for the server");
        assert_eq!(needed(&plain, true, true, |g| g == Gate::Age), Some(Gate::Blocked));
        assert_eq!(needed(&channel(None, false), true, false, none), None, "DMs never");
        let mut state = AppState::default();
        state.guilds.push(crate::model::Guild { id: Id(1), nsfw_level: 3, ..Default::default() });
        state.guilds.push(crate::model::Guild { id: Id(2), nsfw_level: 2, ..Default::default() });
        assert!(server_restricted(&state, &plain) && !server_restricted(&state, &channel(Some(2), false)) && !server_restricted(&state, &channel(None, false)));
        assert_eq!(ack_key(&state, &plain, Gate::Age), Id(1), "the answer is the server's");
        assert_eq!(ack_key(&state, &plain, Gate::Spoiler), Id(5), "a spoiler notice stays per channel");
        assert_eq!(ack_key(&state, &channel(Some(2), true), Gate::Age), Id(5), "a safe server's restricted channel asks for itself");
    }

    #[test]
    fn a_thread_takes_its_parents_gate() {
        let mut state = AppState::default();
        let parent = Channel { id: Id(10), guild_id: Some(Id(1)), nsfw: true, ..Default::default() };
        let thread = Channel { id: Id(11), kind: crate::model::channel_type::PUBLIC_THREAD, guild_id: Some(Id(1)), parent_id: Some(Id(10)), ..Default::default() };
        state.channels.insert(parent.id, parent);
        assert_eq!(source(&state, &thread).id, Id(10));
        assert_eq!(source(&state, &Channel { kind: 0, parent_id: Some(Id(10)), ..thread.clone() }).id, Id(11), "a category child is not a thread");
    }
}
