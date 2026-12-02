//! Key helpers of the navigation keys.
//! OWNERSHIP: navigation (docs/ARCHITECTURE.md).

/// Consumes every press of `k` this pass, repeats too (a focused text field never sees them), with
/// exactly its modifiers (Alt+Right is not Ctrl+Alt+Right); true when one was a new press.
pub(super) fn press(ctx: &egui::Context, k: &egui::KeyboardShortcut) -> bool {
    ctx.input_mut(|i| {
        let mut new = false;
        i.events.retain(|e| match e {
            egui::Event::Key { key, pressed: true, repeat, modifiers, .. } if *key == k.logical_key && modifiers.matches_exact(k.modifiers) => {
                new |= !repeat;
                false
            }
            _ => true,
        });
        new
    })
}

/// A shortcut is being recorded on the Keybinds page (`user_settings::keybinds`): it gets the key.
pub(super) fn recording(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<usize>(egui::Id::unique("rc_keybind_recording"))).is_some()
}
