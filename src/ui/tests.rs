use super::*;

#[test]
fn content_comes_from_the_side_you_went() {
    assert_eq!(side_of(Some(1), Some(3)), 1.0);
    assert_eq!(side_of(Some(3), Some(1)), -1.0);
    assert_eq!(side_of(None, Some(2)), 0.0);
    assert_eq!(side_of(Some(2), Some(2)), 0.0);
}

#[test]
fn same_widgets_ignores_empty_layers_only() {
    let layer = |name| egui::LayerId::new(egui::Order::Foreground, egui::Id::unique(name));
    let w = |id, layer_id, y: f32| {
        let rect = egui::Rect::from_min_size(egui::pos2(0.0, y), egui::vec2(10.0, 10.0));
        egui::WidgetRect { id: egui::Id::unique(id), parent_id: egui::Id::NULL, layer_id, rect, interact_rect: rect, sense: egui::Sense::click(), enabled: true, visible: true }
    };
    let rects = |ws: &[egui::WidgetRect]| {
        let mut r = egui::WidgetRects::default();
        for &x in ws {
            r.insert(x.layer_id, x, egui::InteractOptions::default());
        }
        r
    };
    let (a, b) = (w("a", layer("main"), 0.0), w("b", layer("main"), 10.0));
    let one = rects(&[a, b]);
    assert!(same_widgets(&one, &rects(&[a, b])));
    // A recycled pass keeps an empty list for a layer gone since (a closed tooltip).
    let mut recycled = rects(&[a, b, w("tip", layer("tooltip"), 0.0)]);
    recycled.clear();
    for x in [a, b] {
        recycled.insert(x.layer_id, x, egui::InteractOptions::default());
    }
    assert!(same_widgets(&one, &recycled) && same_widgets(&recycled, &one));
    // Moved, added, removed, reordered, new layer: changed.
    assert!(!same_widgets(&one, &rects(&[a, w("b", layer("main"), 12.0)])));
    assert!(!same_widgets(&one, &rects(&[a, b, w("c", layer("main"), 20.0)])));
    assert!(!same_widgets(&one, &rects(&[a])));
    assert!(!same_widgets(&one, &rects(&[b, a])));
    assert!(!same_widgets(&one, &rects(&[a, b, w("tip", layer("tooltip"), 0.0)])));
    assert!(!same_widgets(&rects(&[a, b, w("tip", layer("tooltip"), 0.0)]), &one));
}

#[test]
fn parse_window_size() {
    assert_eq!(parse_size("720x420"), Some(egui::vec2(720.0, 420.0)));
    assert_eq!(parse_size("720"), None);
    assert_eq!(parse_size("ax1"), None);
}

#[test]
fn channel_list_gives_way_to_the_message_area() {
    assert_eq!(channel_list_width(1180.0, MEMBER_LIST_W, GUILD_BAR_W, None), (303.0, 360.0));
    assert_eq!(channel_list_width(1000.0, MEMBER_LIST_W, GUILD_BAR_W, None), (214.0, 214.0));
    assert_eq!(channel_list_width(720.0, 0.0, GUILD_BAR_W, None), (198.0, 198.0));
    assert_eq!(channel_list_width(600.0, 0.0, GUILD_BAR_W, None), (192.0, 192.0));
    assert_eq!(channel_list_width(1180.0, 0.0, GUILD_BAR_W, Some(500.0)), (360.0, 360.0));
    assert_eq!(channel_list_width(1180.0, 0.0, GUILD_BAR_W, Some(100.0)).0, 192.0);
}

#[test]
fn focus_column_narrows_with_the_lists() {
    assert_eq!(focus_column_w(1200.0, 1.0), 1200.0);
    assert_eq!(focus_column_w(1200.0, 0.0), FOCUS_CHAT_W);
    assert_eq!(focus_column_w(600.0, 0.0), 600.0);
    assert_eq!(focus_column_w(600.0, 0.5), 600.0);
    let steps: Vec<f32> = (0..=10).map(|i| focus_column_w(1400.0, i as f32 / 10.0)).collect();
    assert!(steps.windows(2).all(|w| w[0] <= w[1]));
}

#[test]
fn right_column_follows_the_page() {
    let (mut view, settings, mut state) = (ViewState::default(), Settings::default(), AppState::default());
    // DM home without a DM open is the Friends page: no right column.
    assert!(friends::is_open(&state));
    view.thread_panel = Some(Id(5));
    assert_eq!(right_column_w(&view, &settings, &state, 1180.0), 0.0);
    state.selected_channel = Some(Id(4));
    assert_eq!(right_column_w(&view, &settings, &state, 1180.0), THREAD_PANEL_W);
    assert_eq!(right_column_w(&view, &settings, &state, 900.0), 0.0);
    view.settings_open = true;
    view.backdrop_asked = true;
    assert_eq!(right_column_w(&view, &settings, &state, 1180.0), 0.0);
    // A split pane takes half the room right of the lists; narrow windows give it the page.
    let (mut view, mut state) = (ViewState::default(), state);
    state.selected_channel = Some(Id(4));
    state.split_channel = Some(Id(6));
    assert_eq!(right_column_w(&view, &settings, &state, 1280.0), tabs::split_w(1280.0, GUILD_BAR_W + CHANNEL_LIST_W));
    assert_eq!(right_column_w(&view, &settings, &state, 900.0), 0.0);
    view.thread_panel = Some(Id(5));
    assert_eq!(right_column_w(&view, &settings, &state, 1280.0), THREAD_PANEL_W, "the thread panel wins");
}

#[test]
fn demo_modals_need_their_target() {
    let mut state = AppState::default();
    assert_eq!(demo_modal(&state, "join-server"), Some(Modal::JoinServer));
    assert_eq!(demo_modal(&state, "create-thread"), None);
    assert_eq!(demo_modal(&state, "nope"), None);
    state.selected_channel = Some(Id(3));
    assert_eq!(demo_modal(&state, "create-thread"), Some(Modal::CreateThread { channel_id: Id(3), from_message: None }));
}

#[test]
fn open_profile_toggles() {
    let mut v = ViewState::default();
    v.open_profile(Id(1), None, egui::Pos2::ZERO);
    assert_eq!(v.profile_card.map(|p| p.user_id), Some(Id(1)));
    v.open_profile(Id(2), Some(Id(9)), egui::Pos2::ZERO);
    assert_eq!(v.profile_card.map(|p| p.user_id), Some(Id(2)));
    v.open_profile(Id(2), Some(Id(9)), egui::Pos2::ZERO);
    assert!(v.profile_card.is_none());
    v.open_profile_at(Id(3), None, (egui::Pos2::ZERO, egui::Align2::RIGHT_TOP));
    assert_eq!(v.profile_card.map(|p| (p.user_id, p.pivot)), Some((Id(3), egui::Align2::RIGHT_TOP)));
    v.open_profile_at(Id(3), None, (egui::Pos2::ZERO, egui::Align2::RIGHT_TOP));
    assert!(v.profile_card.is_none());
    v.open_profile_above(Id(4), None, egui::Pos2::ZERO);
    assert_eq!(v.profile_card.map(|p| p.pivot), Some(egui::Align2::LEFT_BOTTOM));
}
