//! Server settings > Discovery: listing the server in Discover. The requirements checklist and
//! the listing (primary category, subcategories, keywords) are read once when the page opens
//! (`DiscoveryGet`); Enable and Disable are one request each (`DiscoveryToggle`, Disable asks
//! first), Save changes sends the edited parts of the listing (`DiscoverySave`). Everyone with
//! Manage Server sees the page and edits the listing; only the owner and administrators can turn it on or off, and Enable is
//! off while a check is unmet or still being measured. The routes and bodies are unconfirmed
//! (api/community/discovery.rs). Test hook: `RUSTCORD_DISCOVERY_DEMO=on|blocked|pending|
//! unread|failed` with `RUSTCORD_OPEN=server-settings:discovery` (offline sample).

use super::*;
use crate::api::community::{DISCOVERABLE, DiscoveryCheck, DiscoveryEdit, DiscoveryInfo, DiscoveryListing, DiscoveryRequirements, DiscoverCategory, MAX_KEYWORD, MAX_KEYWORDS, MAX_SUBCATEGORIES, discovery_problem};
use crate::backend::{CommunityCommand, DiscoverySlot, Fetch, Reply};

#[derive(Debug, Default)]
pub(super) struct State {
    /// The listing as edited (None = as saved).
    draft: Option<DiscoveryListing>,
    /// The keyword being typed.
    keyword: String,
    slot: Option<DiscoverySlot>,
    /// Save changes, and Enable / Disable, on their way.
    save: Option<Reply>,
    toggle: Option<Reply>,
    /// Offline only: whether the sample server is listed (no gateway tells the page).
    sample_on: Option<bool>,
}

fn op(guild_id: Id) -> AccountOp {
    AccountOp { kind: OpKind::UpdateGuild, target: Some(guild_id) }
}

/// May I look at the page (Manage Server)?
pub(super) fn allowed(state: &AppState, guild_id: Id) -> Result<(), &'static str> {
    CommunityCommand::DiscoveryGet { guild_id, slot: DiscoverySlot::default() }.check(state)
}

/// May I turn it on or off (Administrator)?
fn may_edit(state: &AppState, guild_id: Id) -> Result<(), &'static str> {
    CommunityCommand::DiscoveryToggle { guild_id, features: Vec::new(), on: true, reply: Reply::default() }.check(state)
}

fn is_on(cx: &UiCx<'_>, guild_id: Id) -> bool {
    cx.view.server_settings_ui.discovery.sample_on.unwrap_or_else(|| cx.state.guild(guild_id).is_some_and(|g| g.features.iter().any(|f| f == DISCOVERABLE)))
}

/// Offline sample, shaped by `RUSTCORD_DISCOVERY_DEMO`.
fn demo(hook: &str) -> Fetch<DiscoveryInfo> {
    let check = |label: &str, ok| DiscoveryCheck { label: label.to_owned(), ok };
    let met = !matches!(hook, "blocked" | "pending");
    let requirements = DiscoveryRequirements {
        checks: vec![
            check("The server is at least 8 weeks old", true),
            check("The server has at least 1,000 members", met),
            check("Members are active and come back", hook != "pending"),
            check("The server follows the Discovery guidelines", true),
            check("Moderators need two-factor authentication", met),
            check("The server has a rules channel", true),
        ],
        pending: hook == "pending",
        sufficient: None,
    };
    let categories = ["Gaming", "Music", "Education", "Science & Tech", "Entertainment", "Student hubs"].iter().zip(1..).map(|(n, id)| DiscoverCategory { id, name: (*n).to_owned(), primary: id < 6 }).collect();
    let listing = DiscoveryListing { primary: Some(4), subcategories: vec![3], keywords: vec!["rust".into(), "tools".into(), "code review".into()], cover: None };
    match hook {
        "failed" => Fetch::Failed("Couldn't reach Discord.".into()),
        "unread" => Fetch::Ready(DiscoveryInfo { requirements: None, listing: None, categories: Vec::new() }),
        _ => Fetch::Ready(DiscoveryInfo { requirements: Some(requirements), listing: Some(listing), categories }),
    }
}

/// Asks for the checklist and the listing, once; offline a sample takes their place.
pub(super) fn fetch(cx: &mut UiCx<'_>, guild_id: Id) {
    if allowed(cx.state, guild_id).is_err() {
        return;
    }
    let slot = DiscoverySlot::default();
    if crate::config::offline_mode() {
        let hook = std::env::var("RUSTCORD_DISCOVERY_DEMO").unwrap_or_default();
        *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = demo(&hook);
        if cx.view.server_settings_ui.discovery.sample_on.is_none() && hook == "on" {
            cx.view.server_settings_ui.discovery.sample_on = Some(true);
        }
    } else {
        cx.cmd.send(Command::Community(CommunityCommand::DiscoveryGet { guild_id, slot: slot.clone() }));
    }
    cx.view.server_settings_ui.discovery.slot = Some(slot);
}

/// What changed against the listing as read.
fn diff(saved: &DiscoveryListing, draft: &DiscoveryListing) -> DiscoveryEdit {
    DiscoveryEdit {
        primary: draft.primary.filter(|p| Some(*p) != saved.primary),
        keywords: (draft.keywords != saved.keywords).then(|| draft.keywords.clone()),
        add: draft.subcategories.iter().copied().filter(|c| !saved.subcategories.contains(c)).collect(),
        remove: saved.subcategories.iter().copied().filter(|c| !draft.subcategories.contains(c)).collect(),
        cover: draft.cover.clone(),
    }
}

/// A keyword as typed: trimmed, one line, lower case (Discord matches them that way).
fn clean_keyword(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// One checklist row: a tick or a cross, then what is checked.
fn check_row(ui: &mut egui::Ui, pal: &Pal, c: &DiscoveryCheck) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
        let (icon, color) = if c.ok { (Icon::Check, pal.tk.positive) } else { (Icon::Close, pal.danger) };
        icons::paint(ui.painter(), icon, r, color, Color32::TRANSPARENT);
        ui.label(RichText::new(&c.label).color(pal.text));
        ui.label(RichText::new(if c.ok { "Met" } else { "Not met" }).size(pal.meta()).color(if c.ok { pal.muted } else { pal.danger }));
    });
}

fn category_name(cats: &[DiscoverCategory], id: Option<u32>) -> Option<&str> {
    cats.iter().find(|c| Some(c.id) == id).map(|c| c.name.as_str())
}

pub(super) fn discovery(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    let answer = |r: &mut Option<Reply>| {
        let a = r.as_ref().and_then(|r| r.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone());
        if a.is_some() {
            *r = None;
        }
        a
    };
    let (saved, toggled) = {
        let s = &mut cx.view.server_settings_ui.discovery;
        (answer(&mut s.save), answer(&mut s.toggle))
    };
    if let Some(r) = saved.or(toggled) {
        cx.view.server_settings_ui.op = Some(op(guild_id));
        cx.state.account.ops.insert(op(guild_id), r.map_or_else(OpState::Failed, |()| OpState::Done(None)));
    }
    if settled(cx).is_some() {
        let s = &mut cx.view.server_settings_ui.discovery;
        s.draft = None;
        // The listing read once when the page opened is read again after a change of it.
        fetch(cx, guild_id);
    }
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let check = allowed(cx.state, guild_id);
    let edit_check = may_edit(cx.state, guild_id);
    let can = edit_check.is_ok();
    let on = is_on(cx, guild_id);
    let features: Vec<String> = cx.state.guild(guild_id).map(|g| g.features.clone()).unwrap_or_default();
    let status = op_state(cx.state, cx.view.server_settings_ui.op).cloned();
    let pending = matches!(status, Some(OpState::Pending));
    let info = cx.view.server_settings_ui.discovery.slot.as_ref().map(|s| s.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone());
    let (mut retry, mut dirty, mut toggle) = (false, false, None::<bool>);
    page_title(ui, theme, "Discovery");
    hint(ui, theme, "List your server in Discover, where people look for communities to join.");
    if let Err(why) = &check {
        hint(ui, theme, why);
    } else if let Err(why) = edit_check {
        hint(ui, theme, why);
    }
    match &info {
        None | Some(Fetch::Loading) => {
            if check.is_ok() {
                ui.add_space(8.0);
                hint(ui, theme, "Loading…");
            }
        }
        Some(Fetch::Failed(e)) => {
            ui.add_space(8.0);
            error_text(ui, theme, e);
            retry = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
        }
        Some(Fetch::Ready(info)) => {
            let blocked = info.requirements.as_ref().is_some_and(DiscoveryRequirements::blocked);
            section(ui, theme, if on { "Discovery is on" } else { "Discovery is off" });
            hint(ui, theme, if on { "People can find this server in Discover and join it." } else { "Nobody can find this server in Discover." });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if on {
                    let mut b = danger_button(ui, &pal, if pending { "Disabling…" } else { "Disable Discovery" }, can && !pending);
                    if let Err(why) = may_edit_msg(can) {
                        b = b.on_disabled_hover_text(why);
                    }
                    if b.clicked() {
                        toggle = Some(false);
                    }
                } else {
                    let enabled = can && !blocked && !pending;
                    let mut b = button(ui, &pal, Btn::Primary, if pending { "Enabling…" } else { "Enable Discovery" }, enabled);
                    if !can {
                        b = b.on_disabled_hover_text("Only the owner and administrators can turn Discovery on.");
                    } else if blocked {
                        b = b.on_disabled_hover_text("The server doesn't meet every requirement yet.");
                    }
                    if b.clicked() {
                        toggle = Some(true);
                    }
                }
            });
            if let Some(OpState::Failed(e)) = &status
                && toggle.is_none()
            {
                error_text(ui, theme, e);
            }
            section(ui, theme, "Requirements");
            match &info.requirements {
                Some(r) if r.checks.is_empty() => hint(ui, theme, "Discord listed no requirements for this server."),
                Some(r) => {
                    ui.add_space(4.0);
                    for c in &r.checks {
                        check_row(ui, &pal, c);
                    }
                    if r.pending {
                        hint(ui, theme, "Discord is still measuring how active the server is. Check back later.");
                    }
                }
                None => hint(ui, theme, "Discord didn't send the requirements, so they can't be shown here."),
            }
            section(ui, theme, "Listing");
            match &info.listing {
                None => hint(ui, theme, "Discord didn't send the listing, so it can't be changed here yet."),
                Some(saved) => {
                    let mut cur = cx.view.server_settings_ui.discovery.draft.clone().unwrap_or_else(|| saved.clone());
                    listing_form(ui, &pal, theme, &info.categories, &mut cur, &mut cx.view.server_settings_ui.discovery.keyword, (check.is_ok(), on));
                    dirty = !diff(saved, &cur).is_empty();
                    cx.view.server_settings_ui.discovery.draft = dirty.then_some(cur);
                    ui.add_space(24.0);
                }
            }
        }
    }
    if let Some(on_now) = toggle {
        let reply = Reply::default();
        let cmd = Command::Community(CommunityCommand::DiscoveryToggle { guild_id, features, on: on_now, reply: reply.clone() });
        if on_now {
            send_toggle(cx, guild_id, reply, cmd, true);
        } else {
            // Disable asks first.
            cx.view.server_settings_ui.discovery.toggle = Some(reply);
            cx.view.confirm("Disable Discovery?", "The server disappears from Discover. You can turn it on again when it meets the requirements.", "Disable Discovery", cmd);
        }
    }
    let why_not = info.as_ref().and_then(|i| match i {
        Fetch::Ready(i) => i.listing.as_ref().and_then(|l| {
            let d = cx.view.server_settings_ui.discovery.draft.as_ref()?;
            discovery_problem(&diff(l, d), l)
        }),
        _ => None,
    });
    match save_bar(ui, cx, dirty, why_not) {
        Some(true) => {
            let op = op(guild_id);
            let now = info.as_ref().and_then(|i| match i {
                Fetch::Ready(i) => i.listing.clone(),
                _ => None,
            });
            if let (Some(d), Some(now)) = (cx.view.server_settings_ui.discovery.draft.clone(), now)
                && why_not.is_none()
                && cx.state.account.begin(op)
            {
                cx.view.server_settings_ui.op = Some(op);
                if crate::config::offline_mode() {
                    // No backend offline: the sample takes the edits.
                    if let Some(slot) = &cx.view.server_settings_ui.discovery.slot
                        && let Fetch::Ready(i) = &mut *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    {
                        i.listing = Some(d);
                    }
                    cx.state.account.ops.insert(op, OpState::Done(None));
                } else {
                    let reply = Reply::default();
                    cx.view.server_settings_ui.discovery.save = Some(reply.clone());
                    cx.cmd.send(Command::Community(CommunityCommand::DiscoverySave { guild_id, edit: Box::new(diff(&now, &d)), now: Box::new(now), reply }));
                }
            }
        }
        Some(false) => {
            reset(cx);
            cx.view.server_settings_ui.discovery.draft = None;
        }
        None => {}
    }
    if retry {
        fetch(cx, guild_id);
    }
}

fn may_edit_msg(can: bool) -> Result<(), &'static str> {
    if can { Ok(()) } else { Err("Only the owner and administrators can turn Discovery off.") }
}

/// The request of Enable (Disable goes out from its question): one click, one request.
fn send_toggle(cx: &mut UiCx<'_>, guild_id: Id, reply: Reply, cmd: Command, on: bool) {
    let op = op(guild_id);
    if !cx.state.account.begin(op) {
        return;
    }
    cx.view.server_settings_ui.op = Some(op);
    if crate::config::offline_mode() {
        cx.view.server_settings_ui.discovery.sample_on = Some(on);
        cx.state.account.ops.insert(op, OpState::Done(None));
    } else {
        cx.view.server_settings_ui.discovery.toggle = Some(reply);
        cx.cmd.send(cmd);
    }
}

/// Primary category, subcategories and keywords.
#[allow(clippy::too_many_arguments)]
fn listing_form(ui: &mut egui::Ui, pal: &Pal, theme: &crate::theme::Theme, cats: &[DiscoverCategory], cur: &mut DiscoveryListing, typed: &mut String, (can, on): (bool, bool)) {
    field_label(ui, theme, "Primary category");
    hint(ui, theme, "Where the server shows up first in Discover.");
    let shown = category_name(cats, cur.primary).unwrap_or("Pick a category").to_owned();
    ui.add_enabled_ui(can && !cats.is_empty(), |ui| {
        egui::ComboBox::from_id_salt("discovery_primary").selected_text(shown).width(ui.available_width().min(400.0)).icon(super::super::user_settings::combo_icon).show_ui(ui, |ui| {
            let now = cur.primary;
            for c in cats.iter().filter(|c| c.primary || now == Some(c.id)) {
                if ui.add(egui::Button::selectable(cur.primary == Some(c.id), &c.name)).clicked() {
                    cur.primary = Some(c.id);
                    cur.subcategories.retain(|s| *s != c.id);
                }
            }
        });
    });
    if cats.is_empty() {
        hint(ui, theme, "Discord didn't send the categories.");
    }
    field_label(ui, theme, "Subcategories");
    hint(ui, theme, &format!("Up to {MAX_SUBCATEGORIES} more categories that fit."));
    ui.horizontal_wrapped(|ui| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        for c in cats.iter().filter(|c| Some(c.id) != cur.primary) {
            let on = cur.subcategories.contains(&c.id);
            let full = !on && cur.subcategories.len() >= MAX_SUBCATEGORIES;
            let mut b = button(ui, pal, if on { Btn::Primary } else { Btn::Secondary }, &c.name, can && !full);
            if full {
                b = b.on_disabled_hover_text("A listing takes at most 5 subcategories.");
            }
            if b.clicked() {
                if on {
                    cur.subcategories.retain(|s| *s != c.id);
                } else {
                    cur.subcategories.push(c.id);
                }
            }
        }
    });
    field_label(ui, theme, "Cover image");
    hint(ui, theme, "Shows on the server's card in Discover. 1920×1080 (16:9) works best. The server has to be listed to change it.");
    ui.horizontal(|ui| {
        if button(ui, pal, Btn::Secondary, "Upload image", can && on).clicked()
            && let Some(path) = rfd::FileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp"]).pick_file()
        {
            cur.cover = Some(Some(path));
        }
        if button(ui, pal, Btn::Ghost, "Remove cover", can && on && cur.cover != Some(None)).clicked() {
            cur.cover = Some(None);
        }
        match &cur.cover {
            Some(Some(p)) => hint(ui, theme, &p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
            Some(None) => hint(ui, theme, "The cover is removed when you save."),
            None => {}
        }
    });
    field_label(ui, theme, "Keywords");
    hint(ui, theme, &format!("Words people might search for ({} of {MAX_KEYWORDS}). Press Enter to add one.", cur.keywords.len()));
    let mut remove = None;
    ui.horizontal_wrapped(|ui| {
        for (i, k) in cur.keywords.iter().enumerate() {
            egui::Frame::new().fill(pal.tk.chip).corner_radius(pal.radius).inner_margin(egui::Margin { left: 8, right: 2, top: 2, bottom: 2 }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(RichText::new(k).size(pal.meta()).color(pal.text));
                if can && vector_button(ui, pal, Icon::Close, &format!("Remove {k}"), 18.0, false, pal.muted).clicked() {
                    remove = Some(i);
                }
            });
        }
    });
    if let Some(i) = remove {
        cur.keywords.remove(i);
    }
    let room = cur.keywords.len() < MAX_KEYWORDS;
    let edit = ui.add_enabled(can && room, TextEdit::singleline(typed).hint_text(if room { "Add a keyword" } else { "No more keywords fit" }).char_limit(MAX_KEYWORD).desired_width(f32::INFINITY));
    if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        let k = clean_keyword(typed);
        if !k.is_empty() && room && !cur.keywords.contains(&k) {
            cur.keywords.push(k);
        }
        typed.clear();
        edit.request_focus();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(primary: u32, subs: &[u32], words: &[&str]) -> DiscoveryListing {
        DiscoveryListing { primary: Some(primary), subcategories: subs.to_vec(), keywords: words.iter().map(|s| (*s).to_owned()).collect(), cover: None }
    }

    #[test]
    fn the_diff_names_only_what_changed() {
        let saved = listing(1, &[2, 3], &["a", "b"]);
        assert!(diff(&saved, &saved).is_empty());
        let e = diff(&saved, &listing(4, &[3, 5], &["a", "b", "c"]));
        assert_eq!((e.primary, e.add, e.remove), (Some(4), vec![5], vec![2]));
        assert_eq!(e.keywords.as_deref(), Some(&["a".to_owned(), "b".to_owned(), "c".to_owned()][..]));
        let same_primary = diff(&saved, &listing(1, &[2, 3], &["a"]));
        assert_eq!((same_primary.primary, same_primary.keywords.map(|k| k.len())), (None, Some(1)));
    }

    #[test]
    fn keywords_are_trimmed_lower_cased_and_one_line() {
        assert_eq!(clean_keyword("  Code   Review \n"), "code review");
        assert_eq!(clean_keyword("   "), "");
    }

    #[test]
    fn everyone_who_manages_sees_it_and_only_admins_edit() {
        let s = AppState::default();
        assert!(allowed(&s, Id(1)).is_err() && may_edit(&s, Id(1)).is_err());
    }

    #[test]
    fn the_sample_follows_its_hook() {
        let Fetch::Ready(met) = demo("") else { panic!("ready") };
        assert!(!met.requirements.unwrap().blocked());
        let Fetch::Ready(blocked) = demo("blocked") else { panic!("ready") };
        assert!(blocked.requirements.unwrap().blocked());
        let Fetch::Ready(pending) = demo("pending") else { panic!("ready") };
        assert!(pending.requirements.unwrap().pending);
        assert!(matches!(demo("failed"), Fetch::Failed(_)));
        let Fetch::Ready(unread) = demo("unread") else { panic!("ready") };
        assert!(unread.listing.is_none() && unread.requirements.is_none());
    }
}
