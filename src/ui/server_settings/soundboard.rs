//! Server settings > Soundboard: the server's sounds with their slots (8, and 24, 36 or 48 at
//! boost levels 1, 2 and 3), an upload form (an MP3 or Ogg file of at most 512 KB and 5.2 s, a
//! name, a volume and an emoji) and edit or delete for each. The list is the soundboard store the
//! call picker uses (`voice::soundboard`): it is fetched once as the page opens, the gateway's
//! sound events keep it current, and the page asks again after each write. Uploading needs Create
//! or Manage Expressions, editing and deleting Manage Expressions. Nothing here plays a sound.

use super::*;
use crate::api::guild_admin::{SoundFile, read_sound, sound_name_problem, soundboard_slots};
use crate::voice::soundboard::{self, Sound, SoundEmoji, Source};

/// A sound being added or edited: `id` None = a new one from `path`.
#[derive(Debug, Default)]
pub(super) struct Draft {
    open: bool,
    id: Option<Id>,
    path: Option<PathBuf>,
    /// The picked file as checked: what it is, or why it can't be used.
    file: Option<Result<SoundFile, String>>,
    name: String,
    /// 0-100.
    volume: u32,
    emoji: String,
    /// An edited sound's emoji as it was: a custom emoji has an id and no typed text.
    emoji_id: Option<Id>,
    emoji_was: String,
    /// The custom emoji is to go.
    clear_custom: bool,
}

impl Draft {
    fn new_sound(path: PathBuf) -> Draft {
        let file = read_sound(&path).map(|(_, info)| info);
        let name = name_from_file(&path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        Draft { open: true, path: Some(path), file: Some(file), name, volume: 100, ..Draft::default() }
    }

    fn edit(s: &Sound) -> Draft {
        let emoji = s.emoji.as_ref().and_then(|e| e.name.clone()).unwrap_or_default();
        let emoji_id = s.emoji.as_ref().and_then(|e| e.id);
        Draft { open: true, id: Some(s.id), name: s.name.clone(), volume: (s.volume * 100.0).round() as u32, emoji_was: emoji.clone(), emoji, emoji_id, ..Draft::default() }
    }

    fn problem(&self) -> Option<String> {
        if self.id.is_none() {
            match &self.file {
                None => return Some("Choose a file first.".into()),
                Some(Err(e)) => return Some(e.clone()),
                Some(Ok(_)) => {}
            }
        }
        if let Some(why) = sound_name_problem(&self.name) {
            return Some(why.into());
        }
        (!self.emoji.trim().is_empty() && !super::roles::valid_role_emoji(&self.emoji)).then(|| "Use a single emoji, or leave it empty.".into())
    }

    fn command(&self, guild_id: Id) -> Option<AccountCommand> {
        let (name, volume) = (self.name.trim().to_owned(), self.volume.min(100) as f32 / 100.0);
        let emoji = Some(self.emoji.trim().to_owned()).filter(|e| !e.is_empty());
        // The emoji goes only when it was touched: a custom emoji has no text to send back.
        let touched = self.clear_custom || self.emoji.trim() != self.emoji_was.trim();
        Some(match (self.id, &self.path) {
            (Some(sound_id), _) => AccountCommand::UpdateSound { guild_id, sound_id, name, volume, emoji: touched.then_some(emoji) },
            (None, Some(path)) => AccountCommand::UploadSound { guild_id, name, path: path.clone(), volume, emoji },
            (None, None) => return None,
        })
    }
}

/// A name from a file name: at most 32 characters, "sound" when too short.
fn name_from_file(stem: &str) -> String {
    let n: String = stem.chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '_' | '-')).take(32).collect();
    let n = n.trim().to_owned();
    if n.chars().count() < 2 { "sound".to_owned() } else { n }
}

/// May I see the page and add sounds?
pub(super) fn allowed(state: &AppState, guild_id: Id) -> Result<(), &'static str> {
    if state.guild_permissions(guild_id) & (perm::CREATE_GUILD_EXPRESSIONS | perm::MANAGE_GUILD_EXPRESSIONS) != 0 {
        Ok(())
    } else {
        Err("You need the Create Expressions or Manage Expressions permission.")
    }
}

/// May I edit and delete sounds? (A creator's own sounds are not told apart, as with emoji.)
fn can_manage(state: &AppState, guild_id: Id) -> bool {
    state.guild_permissions(guild_id) & perm::MANAGE_GUILD_EXPRESSIONS != 0
}

/// Asks for the list once; offline a sample takes its place.
pub(super) fn fetch(cx: &mut UiCx<'_>, guild_id: Id) {
    if allowed(cx.state, guild_id).is_err() {
        return;
    }
    let src = Source::Guild(guild_id);
    if crate::config::offline_mode() {
        soundboard::store(|s| s.answered(src, Ok(demo(guild_id))));
        // `RUSTCORD_SOUNDBOARD_DEMO=edit` (offline only): the edit form of the first sound is open.
        if std::env::var("RUSTCORD_SOUNDBOARD_DEMO").is_ok_and(|v| v == "edit") {
            let first = demo(guild_id).remove(0);
            cx.view.server_settings_ui.sound = Draft::edit(&first);
        }
        return;
    }
    if soundboard::store(|s| s.want(src)) {
        cx.cmd.send(Command::LoadSounds(src));
    }
}

/// Offline sample.
fn demo(guild_id: Id) -> Vec<Sound> {
    let sound = |id, name: &str, volume, emoji: Option<&str>, available| Sound {
        id: Id(id),
        name: name.into(),
        volume,
        emoji: emoji.map(|e| SoundEmoji { id: None, name: Some(e.into()) }),
        guild_id: Some(guild_id),
        available,
    };
    vec![sound(1, "Airhorn", 1.0, Some("📣"), true), sound(2, "Applause", 0.6, Some("👏"), true), sound(3, "Rimshot", 0.8, None, true), sound(4, "Old jingle", 1.0, None, false)]
}

pub(super) fn soundboard(ui: &mut egui::Ui, cx: &mut UiCx<'_>, guild_id: Id) {
    if settled(cx).is_some() {
        cx.view.server_settings_ui.sound = Draft::default();
        // The gateway's sound events should have updated the list; ask again in case they did not.
        let src = Source::Guild(guild_id);
        if !crate::config::offline_mode() {
            cx.cmd.send(Command::LoadSounds(src));
        }
    }
    let pal = Pal::new(cx.theme);
    let theme = &*cx.theme;
    let state = &*cx.state;
    let images = &mut *cx.images;
    let Some(g) = state.guild(guild_id) else { return };
    let check = allowed(state, guild_id);
    let manage = can_manage(state, guild_id);
    let slots = soundboard_slots(g.premium_tier, &g.features);
    let status = op_state(state, cx.view.server_settings_ui.op).cloned();
    let busy = matches!(status, Some(OpState::Pending));
    let src = Source::Guild(guild_id);
    let (list, error) = soundboard::store(|s| (s.guilds.get(&guild_id).cloned(), s.errors.get(&src).cloned()));
    let s = &mut cx.view.server_settings_ui;
    let (mut acts, mut retry, mut cancel) = (Vec::new(), false, false);
    page_title(ui, theme, "Soundboard");
    hint(ui, theme, "MP3 or Ogg files up to 512 KB and 5.2 seconds. Members with Use Soundboard can play them in voice channels.");
    if let Err(why) = check {
        hint(ui, theme, why);
    }
    ui.add_space(8.0);
    let full = list.as_ref().is_some_and(|l| l.len() >= slots);
    let mut b = accent_button(ui, theme, "Upload sound", check.is_ok() && !s.sound.open && !busy && !full);
    if let Err(why) = check {
        b = b.on_disabled_hover_text(why);
    } else if full {
        b = b.on_disabled_hover_text(format!("All {slots} slots are used. Delete a sound or boost the server for more."));
    }
    if b.clicked()
        && let Some(path) = rfd::FileDialog::new().add_filter("Sounds", &["mp3", "ogg"]).pick_file()
    {
        s.sound = Draft::new_sound(path);
    }
    if s.sound.open {
        let d = &mut s.sound;
        egui::Frame::new().fill(pal.bg).corner_radius(pal.radius).inner_margin(12).show(ui, |ui| {
            ui.add_enabled_ui(!busy, |ui| {
                if let Some(path) = &d.path {
                    let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let detail = match &d.file {
                        Some(Ok(f)) => format!("{file} · {:.1} s · {} KB", f.secs, f.bytes.div_ceil(1024)),
                        _ => file,
                    };
                    ui.add(egui::Label::new(RichText::new(detail).color(pal.muted)).truncate());
                }
                field_label(ui, theme, "Name");
                let name = ui.add(TextEdit::singleline(&mut d.name).char_limit(32).desired_width(f32::INFINITY));
                field_label(ui, theme, "Volume");
                ui.add(egui::Slider::new(&mut d.volume, 0..=100).suffix(" %"));
                field_label(ui, theme, "Emoji (optional)");
                ui.add(TextEdit::singleline(&mut d.emoji).char_limit(8).desired_width(120.0));
                if d.emoji_id.is_some() && !d.clear_custom && d.emoji.trim().is_empty() {
                    ui.horizontal(|ui| {
                        hint(ui, theme, "This sound has a custom emoji. It stays unless you type another or remove it.");
                        d.clear_custom = button(ui, &pal, Btn::Ghost, "Remove emoji", true).clicked();
                    });
                }
                let problem = d.problem();
                if let Some(why) = &problem
                    && (d.id.is_some() || d.file.is_some())
                {
                    error_text(ui, theme, why);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let label = match (busy, d.id.is_some()) {
                        (true, _) => "Saving…",
                        (_, true) => "Save",
                        _ => "Upload",
                    };
                    let mut go = button(ui, &pal, Btn::Primary, label, problem.is_none() && !busy);
                    if let Some(why) = &problem {
                        go = go.on_disabled_hover_text(why);
                    }
                    let enter = name.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (go.clicked() || (enter && problem.is_none())) && !busy {
                        acts.extend(d.command(guild_id).map(Act::Save));
                    }
                    cancel = button(ui, &pal, Btn::Ghost, "Cancel", !busy).clicked();
                });
            });
            if let Some(OpState::Failed(e)) = &status {
                error_text(ui, theme, e);
            }
        });
    } else if let Some(OpState::Failed(e)) = &status {
        error_text(ui, theme, e);
    }
    match (&list, &error) {
        (None, None) => {
            ui.add_space(12.0);
            hint(ui, theme, "Loading…");
        }
        (None, Some(e)) => {
            ui.add_space(12.0);
            error_text(ui, theme, e);
            retry = button(ui, &pal, Btn::Secondary, "Try again", true).clicked();
        }
        (Some(list), _) => {
            section_count(ui, theme, "Sounds", list.len());
            hint(ui, theme, &format!("{} of {slots} slots free", slots.saturating_sub(list.len())));
            ui.add_space(4.0);
            if list.is_empty() {
                empty(ui, &pal, "No sounds yet. Upload one for your members to play.");
            }
            for sound in list {
                let (mut edit, mut delete) = (false, false);
                egui::Sides::new().height(52.0).shrink_left().show(
                    ui,
                    |ui| {
                        let (icon, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                        ui.painter().rect_filled(icon, pal.radius, pal.tk.hover);
                        let custom = sound.emoji.as_ref().and_then(|e| e.id).and_then(|id| images.get(ui.ctx(), &cdn::emoji_url(id, false, 64), 64, false));
                        match (custom, sound.emoji.as_ref().and_then(|e| e.name.as_deref())) {
                            (Some(t), _) => egui::Image::from_texture(t).fit_to_exact_size(Vec2::splat(24.0)).paint_at(ui, Rect::from_center_size(icon.center(), Vec2::splat(24.0))),
                            (None, Some(e)) => drop(ui.painter().text(icon.center(), Align2::CENTER_CENTER, e, FontId::proportional(pal.heading()), pal.text)),
                            (None, None) => icons::paint(ui.painter(), Icon::Soundboard, Rect::from_center_size(icon.center(), Vec2::splat(20.0)), pal.muted, Color32::TRANSPARENT),
                        }
                        ui.allocate_ui_with_layout(vec2(ui.available_width(), 40.0), egui::Layout::top_down(egui::Align::Min).with_main_align(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.add(egui::Label::new(RichText::new(&sound.name).font(FontId::new(pal.ui(), crate::theme::medium_family())).color(pal.text)).truncate());
                            let sub = if sound.available { format!("Volume {} %", (sound.volume * 100.0).round()) } else { "Locked: this server lost the boost level that unlocked the slot".to_owned() };
                            ui.add(egui::Label::new(RichText::new(sub).size(pal.meta()).color(if sound.available { pal.muted } else { pal.danger })).truncate());
                        });
                    },
                    |ui| {
                        if manage {
                            delete = vector_button(ui, &pal, Icon::Trash, "Delete sound", 28.0, false, pal.danger).clicked();
                            edit = vector_button(ui, &pal, Icon::Edit, "Edit sound", 28.0, false, pal.text).clicked();
                        }
                    },
                );
                if edit {
                    s.sound = Draft::edit(sound);
                }
                if delete {
                    let then = AccountCommand::DeleteSound { guild_id, sound_id: sound.id };
                    let body = "Members can't play it any more. This can't be undone.".to_owned();
                    acts.push(Act::Ask { title: format!("Delete {}?", sound.name), body, button: "Delete sound", then, danger: true, watch: true });
                }
                hairline(ui, &pal);
            }
        }
    }
    if cancel {
        s.sound = Draft::default();
        if let Some(op) = s.op.take() {
            cx.state.account.ops.remove(&op);
        }
    }
    apply(cx, guild_id, acts);
    if retry {
        soundboard::store(|st| {
            st.requested.remove(&src);
            st.errors.remove(&src);
        });
        fetch(cx, guild_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picked(secs: f32) -> Draft {
        Draft { open: true, path: Some("a.mp3".into()), file: Some(Ok(SoundFile { mime: "audio/mpeg", secs, bytes: 1000 })), name: "Quack".into(), volume: 100, ..Draft::default() }
    }

    #[test]
    fn a_new_sound_needs_a_good_file_and_a_name() {
        assert_eq!(Draft::default().problem().as_deref(), Some("Choose a file first."));
        let mut d = picked(2.0);
        assert_eq!(d.problem(), None);
        d.name = "x".into();
        assert!(d.problem().is_some());
        d.name = "Quack".into();
        d.file = Some(Err("Sounds are MP3 or Ogg files.".into()));
        assert_eq!(d.problem().as_deref(), Some("Sounds are MP3 or Ogg files."));
    }

    #[test]
    fn the_emoji_is_one_emoji_or_nothing() {
        let mut d = picked(1.0);
        d.emoji = "📣".into();
        assert_eq!(d.problem(), None);
        d.emoji = "abc".into();
        assert!(d.problem().is_some());
        d.emoji = "  ".into();
        assert_eq!(d.problem(), None, "blank is none");
    }

    #[test]
    fn the_form_builds_an_upload_or_an_update() {
        let d = Draft { emoji: " 📣 ".into(), volume: 60, ..picked(1.0) };
        assert!(matches!(d.command(Id(1)), Some(AccountCommand::UploadSound { guild_id: Id(1), ref name, volume, emoji: Some(ref e), .. }) if name == "Quack" && (volume - 0.6).abs() < 1e-6 && e == "📣"));
        let edit = Draft::edit(&demo(Id(1))[1]);
        assert!(matches!(edit.command(Id(1)), Some(AccountCommand::UpdateSound { sound_id: Id(2), emoji: None, .. })), "an untouched emoji is not sent");
        let mut changed = Draft::edit(&demo(Id(1))[1]);
        changed.emoji = "🎉".into();
        assert!(matches!(changed.command(Id(1)), Some(AccountCommand::UpdateSound { emoji: Some(Some(ref e)), .. }) if e == "🎉"));
        changed.emoji.clear();
        assert!(matches!(changed.command(Id(1)), Some(AccountCommand::UpdateSound { emoji: Some(None), .. })), "emptied clears");
        assert_eq!(edit.problem(), None, "an edit needs no file");
        assert!(Draft::default().command(Id(1)).is_none());
    }

    #[test]
    fn renaming_a_sound_with_a_custom_emoji_keeps_the_emoji() {
        let s = Sound { id: Id(9), name: "Cheer".into(), volume: 1.0, emoji: Some(SoundEmoji { id: Some(Id(5)), name: None }), guild_id: Some(Id(1)), available: true };
        let mut d = Draft::edit(&s);
        d.name = "Cheers".into();
        assert!(matches!(d.command(Id(1)), Some(AccountCommand::UpdateSound { emoji: None, .. })));
        d.clear_custom = true;
        assert!(matches!(d.command(Id(1)), Some(AccountCommand::UpdateSound { emoji: Some(None), .. })));
    }

    #[test]
    fn names_come_from_the_file() {
        assert_eq!(name_from_file("air horn!!"), "air horn");
        assert_eq!(name_from_file("x"), "sound");
        assert_eq!(name_from_file(&"a".repeat(40)).len(), 32);
    }

    #[test]
    fn a_picked_file_that_is_not_a_sound_is_told_so() {
        let p = std::env::temp_dir().join("rc-soundboard-test.txt");
        std::fs::write(&p, b"hello").unwrap();
        let d = Draft::new_sound(p.clone());
        let _ = std::fs::remove_file(&p);
        assert!(d.problem().is_some_and(|w| w.contains("MP3 or Ogg")));
    }

    #[test]
    fn only_expression_roles_may_look() {
        assert!(allowed(&AppState::default(), Id(1)).is_err() && !can_manage(&AppState::default(), Id(1)));
    }
}
