//! Add emoji from the emoji picker's footer: a server where I may create expressions gets an
//! "Add emoji" button there; it picks an image, the footer turns into a name field with Upload
//! (`AccountCommand::UploadEmoji`, resized to 128x128 by the upload; the new emoji arrives with
//! GUILD_EMOJIS_UPDATE and joins the grid). One request per click on Upload.

use super::*;
use crate::backend::AccountCommand;
use crate::state::account::OpState;
use std::path::PathBuf;

/// The emoji being added: the picked file and its name.
#[derive(Clone, Default)]
pub(super) struct Draft {
    path: PathBuf,
    name: String,
}

/// Emoji slots of each kind (static, animated) by boost tier.
pub(super) fn slots(premium_tier: u8) -> usize {
    [50, 100, 150, 250][usize::from(premium_tier.min(3))]
}

/// An emoji name from a file name: `[A-Za-z0-9_]`, 2-32 characters.
fn name_from(stem: &str) -> String {
    let mut n: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).take(32).collect();
    if n.len() < 2 {
        n = format!("emoji_{n}");
    }
    n
}

fn valid_name(n: &str) -> bool {
    (2..=32).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Why no emoji of this kind fits in `guild` (all slots of it taken), None while there is room.
pub(super) fn full(state: &AppState, guild: Id, animated: bool) -> Option<String> {
    let g = state.guild(guild)?;
    let (used, slots) = (g.emojis.iter().filter(|e| e.animated == animated).count(), slots(g.premium_tier));
    (used >= slots).then(|| format!("All {slots} {}emoji slots are taken. Boosts add more.", if animated { "animated " } else { "" }))
}

fn op_of(guild: Id) -> crate::backend::AccountOp {
    AccountCommand::UploadEmoji { guild_id: guild, name: String::new(), path: PathBuf::new() }.op()
}

/// What the footer shows besides the hovered emoji: the form while an emoji is being added
/// (returns true: the footer is taken), else the Add emoji button at its right end (returns false,
/// `taken` is the width it keeps, 0 without the button).
pub(super) fn footer(ui: &mut egui::Ui, cx: &mut UiCx<'_>, pal: &Pal, mem: &mut Mem, rect: Rect, guild: Option<Id>) -> (bool, f32) {
    let Some(guild) = guild else { return (false, 0.0) };
    let permitted = cx.state.account_check(&AccountCommand::UploadEmoji { guild_id: guild, name: String::new(), path: PathBuf::new() }).is_ok();
    if !permitted {
        mem.add = None;
        return (false, 0.0);
    }
    let danger = cx.theme.colors.danger.to_color32();
    let op = op_of(guild);
    // Test hook (`RUSTCORD_OFFLINE=1 RUSTCORD_MSG_DEMO=emoji,emoji-add[-failed]`): once, a file is already picked.
    static DEMO: std::sync::Once = std::sync::Once::new();
    if mem.add.is_none() && std::env::var_os("RUSTCORD_OFFLINE").is_some() && super::super::messages::demo("emoji-add") && !DEMO.is_completed() {
        DEMO.call_once(|| mem.add = Some(Draft { path: PathBuf::from("party parrot.gif"), name: "party_parrot".into() }));
        if super::super::messages::demo("emoji-add-failed") {
            cx.state.account.ops.insert(op_of(guild), OpState::Failed("Could not add the emoji: this image is too large.".into()));
        }
    }
    // The upload answered: done = the emoji is on its way into the grid; failed = say why below.
    let state = cx.state.account.ops.get(&op).cloned();
    if matches!(state, Some(OpState::Done(_))) {
        cx.state.account.ops.remove(&op);
        mem.add = None;
    }
    let inner = rect.shrink2(vec2(12.0, 8.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::right_to_left(egui::Align::Center)));
    // The picker packs its grid without gaps; the form's parts need the usual 8 px between them.
    child.spacing_mut().item_spacing.x = 8.0;
    let Some(draft) = mem.add.as_mut() else {
        let why = full(cx.state, guild, false);
        let b = button(&mut child, pal, Btn::Secondary, "Add emoji", why.is_none());
        let b = b.on_hover_text("Upload an image as a new server emoji").on_disabled_hover_text(why.unwrap_or_default());
        if b.clicked()
            && let Some(path) = rfd::FileDialog::new().set_title("Add emoji").add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp"]).pick_file()
        {
            let name = name_from(&path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
            cx.state.account.ops.remove(&op);
            mem.add = Some(Draft { path, name });
        }
        return (false, b.rect.width() + 12.0);
    };
    let busy = state == Some(OpState::Pending);
    // shortcut: a GIF goes up as a still (`animated_ok` is false for emoji), so it takes a static slot; count animated ones once the upload keeps animation.
    let room = full(cx.state, guild, false);
    let ok = valid_name(&draft.name) && !busy && room.is_none();
    let (mut upload, mut cancel) = (false, false);
    cancel |= super::super::messages::vector_button(&mut child, pal, Vector::Close, "Cancel", 28.0, false, pal.text).clicked() && !busy;
    upload |= button(&mut child, pal, Btn::Primary, if busy { "Uploading…" } else { "Upload" }, ok).on_disabled_hover_text(room.clone().unwrap_or_default()).clicked();
    let edit = TextEdit::singleline(&mut draft.name).char_limit(32).prefix(":").suffix(":").desired_width(130.0);
    let field = child.add_enabled(!busy, edit);
    upload |= field.lost_focus() && ok && child.input(|i| i.key_pressed(Key::Enter));
    // The file's name, or what went wrong, in what is left.
    let (text, color) = match (&state, &room) {
        (Some(OpState::Failed(e)), _) => (e.clone(), danger),
        (_, Some(why)) => (why.clone(), danger),
        _ => (draft.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), pal.muted),
    };
    child.add(egui::Label::new(egui::RichText::new(&text).size(pal.meta()).color(color)).truncate()).on_hover_text(&text);
    if upload && cx.state.account.begin(op) {
        let cmd = AccountCommand::UploadEmoji { guild_id: guild, name: draft.name.clone(), path: draft.path.clone() };
        cx.cmd.send(Command::Account(cmd));
    }
    if cancel {
        cx.state.account.ops.remove(&op);
        mem.add = None;
    }
    (true, 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_from_file_names() {
        assert_eq!(name_from("my cool-emoji!"), "my_cool_emoji_");
        assert_eq!(name_from("a"), "emoji_a");
        assert_eq!(name_from(&"x".repeat(40)).len(), 32);
        assert!(valid_name("pepe_2") && !valid_name("a") && !valid_name("no spaces") && !valid_name(&"x".repeat(33)));
    }

    #[test]
    fn slots_follow_the_boost_tier_per_kind() {
        assert_eq!([0, 1, 2, 3, 9].map(slots), [50, 100, 150, 250, 250]);
        let mut s = AppState::default();
        let emoji = |id, animated| CustomEmoji { id: Id(id), animated, available: true, ..Default::default() };
        s.guilds.push(crate::model::Guild { id: Id(10), emojis: (0..50).map(|i| emoji(i, false)).chain([emoji(99, true)]).collect(), ..Default::default() });
        assert!(full(&s, Id(10), false).is_some(), "50 of 50 static");
        assert!(full(&s, Id(10), true).is_none(), "animated has its own 50");
        s.guilds[0].premium_tier = 1;
        assert!(full(&s, Id(10), false).is_none(), "a boost adds room");
    }
}
