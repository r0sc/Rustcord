//! The focused text field's frame in the focus colour.
//! OWNERSHIP: theme (docs/DESIGN.md §9 Inputs).

/// The focused text field's frame in the focus colour (docs/DESIGN.md §9 Inputs). egui strokes it
/// with `selection.stroke`, which also colours selected text and selected labels, so that stays
/// `text` (theme/apply.rs) and the stroke is recoloured here, after the pass painted it. Fields
/// with their own frame (`Frame::NONE`) draw no such stroke and keep their own ring.
pub(super) fn text_field(ctx: &egui::Context) {
    let Some(field) = ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id)) else { return };
    let sel = ctx.global_style().visuals.selection.stroke;
    let focus = crate::theme::applied_tokens(ctx).focus;
    let near = |a: egui::Pos2, b: egui::Pos2| a.distance(b) < 1.0;
    ctx.graphics_mut(|g| {
        let Some(list) = g.get_mut(field.layer_id) else { return };
        let frames: Vec<usize> = list
            .all_entries()
            .enumerate()
            .filter(|(_, c)| matches!(&c.shape, egui::Shape::Rect(r) if r.stroke == sel && near(r.rect.min, field.rect.min) && near(r.rect.max, field.rect.max)))
            .map(|(i, _)| i)
            .collect();
        for i in frames {
            list.mutate_shape(egui::layers::ShapeIdx(i), |c| {
                if let egui::Shape::Rect(r) = &mut c.shape {
                    r.stroke.color = focus;
                }
            });
        }
    });
}
