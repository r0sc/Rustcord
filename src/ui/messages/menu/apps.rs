//! "Apps" in a message's menu: the message commands (type 3) of the apps usable in this channel,
//! the ones run most often first. It reads the command index already fetched (the composer's
//! slash list and "Edit image with apps" ask for it); opening the menu sends nothing, and with no
//! index the item offers "Load apps" (one request on the click); with an index and no command it is not shown. A click runs one command on this message.

use super::*;
use crate::ui::composer::commands as cmds;

/// The submenu, placed before the destructive items.
pub(super) fn item(ui: &mut egui::Ui, cx: &mut UiCx<'_>, lc: &Lcx, pal: &Pal, mid: Id) {
    let mut hits = cmds::message_commands(cx.state, lc.ch);
    let state = cx.state.channel_commands(lc.ch);
    if hits.is_empty() && !state.ready.is_empty() && !state.loading {
        return;
    }
    cmds::most_run_first(&mut hits, &cx.settings.command_uses);
    let (mut run, mut load) = (None, false);
    ui.menu_button("Apps", |ui| {
        menu_setup(ui);
        if !hits.is_empty() {
            ScrollArea::vertical().max_height(320.0).auto_shrink([true, true]).show(ui, |ui| {
                for h in &hits {
                    if menu_item(ui, &label(h), MenuIcon::Glyph(""), pal.text) {
                        run = Some(h.clone());
                    }
                }
            });
        } else if state.loading {
            ui.label(RichText::new("Loading apps…").color(pal.muted));
        } else if state.failed.is_some() {
            ui.label(RichText::new("Could not load apps").color(pal.muted));
            load = menu_item(ui, "Try again", MenuIcon::Glyph(""), pal.link);
        } else {
            // Nothing is asked for on hover: the click asks, once.
            load = menu_item(ui, "Load apps", MenuIcon::Glyph(""), pal.text);
        }
    });
    if load {
        cmds::fetch(cx, lc.ch, state.failed.is_some());
    }
    if let Some(h) = run {
        cmds::run_on_message(cx, lc.ch, lc.guild_id, &h, mid);
    }
}

/// "Command (App)": two apps may share a command's name.
fn label(h: &cmds::Hit) -> String {
    match h.app.as_ref().map(|a| a.name.as_str()).filter(|n| !n.is_empty()) {
        Some(app) => format!("{} ({app})", h.slash.shown[0]),
        None => h.slash.shown[0].clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{IndexApp, Slash};
    use crate::config::CommandUse;

    fn hit(id: u64, name: &str, app: &str) -> cmds::Hit {
        let slash = Slash { id: Id(id), shown: vec![name.into()], ..Default::default() };
        cmds::Hit { slash, app: Some(IndexApp { id: Id(1), name: app.into(), icon: None, bot_id: None }) }
    }

    #[test]
    fn the_most_run_command_comes_first_and_the_label_names_its_app() {
        let mut hits = vec![hit(1, "Add a caption", "Quickies"), hit(2, "Describe this image", "Helper"), hit(3, "Make it sepia", "Quickies")];
        cmds::most_run_first(&mut hits, &[CommandUse { id: Id(3), runs: 5 }, CommandUse { id: Id(2), runs: 1 }]);
        assert_eq!(hits.iter().map(|h| h.slash.id.0).collect::<Vec<_>>(), [3, 2, 1]);
        assert_eq!(label(&hits[0]), "Make it sepia (Quickies)");
        assert_eq!(label(&cmds::Hit { app: None, ..hits[0].clone() }), "Make it sepia");
    }
}
