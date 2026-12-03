use super::*;
use crate::model::{MessageReference, MessageSnapshot, Poll};

/// 2026-01-15 12:00:00 UTC.
const NOON: u64 = 1_768_478_400_000;

fn msg(unix_ms: u64, author: u64) -> Message {
    Message {
        id: Id((unix_ms - Id::DISCORD_EPOCH_MS) << 22),
        author: User { id: Id(author), ..Default::default() },
        ..Default::default()
    }
}

#[test]
fn contact_goes_under_every_frame_shadow() {
    let wide = egui::Shadow { offset: [0, 12], blur: 32, spread: 0, color: Color32::from_black_alpha(140) };
    let frame = egui::Frame::new().fill(Color32::GRAY).corner_radius(12).shadow(wide);
    let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(100.0, 50.0));
    let mut shape = frame.paint(rect);
    add_contact(&mut shape);
    let Shape::Vec(v) = &shape else { panic!("a frame with a shadow is a Vec") };
    assert_eq!(v.len(), 3);
    let (Shape::Rect(c), Shape::Rect(body)) = (&v[1], &v[2]) else { panic!("contact then body") };
    assert_eq!(c.blur_width, 3.0);
    assert_eq!(c.rect, body.rect.translate(vec2(0.0, 1.0)));
    assert!((i32::from(c.fill.a()) - i32::from(Color32::from_black_alpha(140).gamma_multiply(0.6).a())).abs() <= 1);
    add_contact(&mut shape);
    assert!(matches!(&shape, Shape::Vec(v) if v.len() == 3), "idempotent");
    let mut hc = egui::Frame::new().fill(Color32::GRAY).paint(rect);
    add_contact(&mut hc);
    assert!(matches!(hc, Shape::Rect(_)), "no shadow, nothing added");
}

#[test]
fn rises_only_into_a_calm_followed_chat() {
    assert!(rises(1, None, true, true));
    assert!(rises(1, Some(1.5), true, true));
    assert!(!rises(2, None, true, true), "a burst");
    assert!(!rises(1, Some(0.5), true, true), "not calm");
    assert!(!rises(1, None, false, true), "scrolled up");
    assert!(!rises(1, None, true, false), "window without focus");
    assert!(!rises(0, None, true, true));
}

#[test]
fn a_new_message_rises_only_when_the_chat_is_calm() {
    let arrive = |h: &mut Harness, author: u64| {
        let ch = h.state.selected_channel.unwrap();
        let last = h.state.messages[&ch].msgs.last().unwrap().clone();
        let m = Message { id: Id(last.id.0 + (60_000 << 22)), author: User { id: Id(author), ..Default::default() }, ..last };
        h.state.messages.get_mut(&ch).unwrap().msgs.push(m.clone());
        h.frame();
        m.id
    };
    let mut h = Harness::new();
    h.view.window_focused = true;
    h.frame();
    h.frame();
    assert!(h.memo().rise.is_none() && h.memo().newest.is_some());
    let first = arrive(&mut h, 9_001);
    assert_eq!(h.memo().rise.map(|r| r.0), Some(first), "calm, at the bottom, focused: it rises");
    arrive(&mut h, 9_001);
    assert_eq!(h.memo().rise.map(|r| r.0), Some(first), "a second one right after: not calm, nothing new rises");
    let mut h = Harness::new();
    h.view.window_focused = false;
    h.frame();
    h.frame();
    arrive(&mut h, 9_001);
    assert!(h.memo().rise.is_none(), "unfocused window");
}

#[test]
fn a_live_mention_of_me_is_marked() {
    let arrive = |h: &mut Harness, author: u64, mentions_me: bool| {
        let ch = h.state.selected_channel.unwrap();
        let last = h.state.messages[&ch].msgs.last().unwrap().clone();
        let me = h.state.me.clone().unwrap();
        let author = if author == 0 { me.clone() } else { User { id: Id(author), ..Default::default() } };
        let mentions = if mentions_me { vec![me] } else { Vec::new() };
        let m = Message { id: Id(last.id.0 + (60_000 << 22)), author, mentions, ..last };
        h.state.messages.get_mut(&ch).unwrap().msgs.push(m.clone());
        h.frame();
        m.id
    };
    let mut h = Harness::new();
    h.view.window_focused = true;
    h.frame();
    assert!(h.memo().mark.is_none(), "a channel's first pass only records where it ends");
    h.frame();
    arrive(&mut h, 9_001, false);
    assert!(h.memo().mark.is_none(), "no mention");
    arrive(&mut h, 0, true);
    assert!(h.memo().mark.is_none(), "my own message");
    let id = arrive(&mut h, 9_001, true);
    assert_eq!(h.memo().mark.map(|m| m.0), Some(id), "a live mention of me at the bottom");
    let mut h = Harness::new();
    h.view.window_focused = false;
    h.frame();
    h.frame();
    arrive(&mut h, 9_001, true);
    assert!(h.memo().mark.is_none(), "unfocused window");
}

#[test]
fn my_confirmed_message_settles_from_grey() {
    let mut h = Harness::new();
    let ch = h.state.selected_channel.unwrap();
    h.state.pending.push(PendingMessage { nonce: "77".into(), channel_id: ch, content: "hi".into(), failed: None, reply: None });
    h.frame();
    h.frame();
    assert_eq!(h.memo().sending, vec!["77".to_owned()]);
    let last = h.state.messages[&ch].msgs.last().unwrap().id;
    let id = Id(last.0 + (60_000 << 22));
    let me = h.state.me.clone().unwrap();
    let msg = Message { id, channel_id: ch, author: me, content: "hi".into(), nonce: Some("77".into()), ..Default::default() };
    h.state.apply_send_result(ch, "77", Ok(msg));
    h.frame();
    assert_eq!(h.memo().confirm.map(|c| c.0), Some(id), "the pending row's nonce matched");
    assert!(h.memo().rise.is_none(), "my own message never rises");
}

#[test]
fn groups_consecutive_messages() {
    let a = msg(NOON, 1);
    let b = msg(NOON + 60_000, 1);
    assert!(is_group_start(None, &a, false));
    assert!(!is_group_start(Some(&a), &b, false));
    // A new day.
    assert!(is_group_start(Some(&a), &b, true));
    // Other author.
    assert!(is_group_start(Some(&a), &msg(NOON + 60_000, 2), false));
    // 7 minutes apart.
    assert!(is_group_start(Some(&a), &msg(NOON + GROUP_GAP_MS, 1), false));
    // Reply.
    let mut reply = b.clone();
    reply.kind = 19;
    reply.message_reference = Some(MessageReference { message_id: Some(a.id), ..Default::default() });
    assert!(is_group_start(Some(&a), &reply, false));
    // System messages stand alone.
    let mut join = b.clone();
    join.kind = 7;
    assert!(is_group_start(Some(&a), &join, false));
    assert!(is_group_start(Some(&join), &msg(NOON + 120_000, 1), false));
}

#[test]
fn local_times_match_chrono_and_follow_the_zone() {
    let ctx = egui::Context::default();
    let iso = "2026-01-15T23:59:30.123000+00:00";
    let t = time_labels(&ctx, iso);
    assert_eq!((t.header.as_str(), t.full.as_str(), t.short.as_str()), (format_timestamp(iso).as_str(), full_time(iso).as_str(), short_time(iso).as_str()));
    assert_eq!(time_labels(&ctx, "not a time").header, "");
    let id = msg(NOON + 43_170_000, 1).id;
    assert_eq!(with_times(&ctx, |t| t.day(id)), local_time(id.timestamp_ms()).map(|t| t.date_naive()));
    assert_eq!(day_label(&ctx, id), local_time(id.timestamp_ms()).unwrap().format("%-d %B %Y").to_string());

    // Checked once per pass; another day or zone drops everything.
    let day = chrono::NaiveDate::from_ymd_opt(2026, 1, 15).unwrap();
    let mut times = Times::default();
    times.check(1, || (day, 3600, 3600, 7200));
    times.local(0);
    times.labels(iso);
    times.check(1, || unreachable!("same pass"));
    times.check(2, || (day, 3600, 3600, 7200));
    assert_eq!((times.local.len(), times.labels.len()), (1, 1), "same zone and day: kept");
    times.check(3, || (day, 3600, 3600, 3600));
    assert!(times.local.is_empty() && times.labels.is_empty(), "other DST rules");
    times.local(0);
    times.check(4, || (day.succ_opt().unwrap(), 3600, 3600, 3600));
    assert!(times.local.is_empty(), "past midnight: Today / Yesterday move");
}

#[test]
fn rows_off_screen_keep_recent_heights() {
    let view = Rect::from_min_max(pos2(0.0, 1000.0), pos2(800.0, 1500.0));
    let r = RowHeight { fp: 1, h: 100.0, key: 7, at: 10.0 };
    let keeps = |top: f32, key: u64, now: f64, pinned: bool| keeps_height(&r, top, view, key, now, pinned);
    // Just above and below the viewport: kept while fresh, at the same layout, unpinned.
    for top in [880.0, 1520.0] {
        assert!(keeps(top, 7, 10.1, false));
        assert!(!keeps(top, 7, 10.0 + REMEASURE_S, false), "stale");
        assert!(!keeps(top, 8, 10.1, false), "width, scale or fonts changed");
        assert!(!keeps(top, 7, 10.1, true), "focus, menu or toolbar on it");
    }
    // On screen, or within the slack around it: always laid out.
    for top in [950.0, 1200.0, 1490.0, 890.0, 1510.0] {
        assert!(!keeps(top, 7, 10.1, false), "{top}");
    }
    // Far off: kept whatever its age or layout.
    assert!(keeps(1000.0 - LAYOUT_MARGIN - 101.0, 8, 99.0, true));
    assert!(keeps(1501.0 + LAYOUT_MARGIN, 8, 99.0, true));
}

#[test]
fn fingerprint_tracks_layout_changes() {
    let a = msg(NOON, 1);
    let base = fingerprint(&a, (800u32, false));
    assert_eq!(base, fingerprint(&a.clone(), (800u32, false)));
    assert_ne!(base, fingerprint(&a, (801u32, false)));
    let mut edited = a.clone();
    edited.content = "changed".into();
    assert_ne!(base, fingerprint(&edited, (800u32, false)));
}

#[test]
fn system_texts() {
    let s = Sys { author: "ann", target: Some("bob"), target_is_author: false, guild: "Rust", in_thread: false, join_index: 3 };
    assert_eq!(system_text(0, "hi", &s), None);
    assert_eq!(system_text(19, "hi", &s), None);
    assert_eq!(system_text(7, "", &s).unwrap(), "A wild ann appeared.");
    assert_eq!(system_text(1, "", &s).unwrap(), "ann added bob to the group.");
    assert_eq!(system_text(2, "", &Sys { target_is_author: true, ..s }).unwrap(), "ann left the group.");
    assert_eq!(system_text(8, "3", &s).unwrap(), "ann just boosted the server 3 times!");
    assert_eq!(system_text(10, "", &s).unwrap(), "ann just boosted the server! Rust has achieved Level 2!");
    assert_eq!(system_text(250, "", &s), None);
}

#[test]
fn sizes() {
    assert_eq!(human_size(512), "512 B");
    assert_eq!(human_size(1536), "1.5 KB");
    assert_eq!(human_size(5 * 1024 * 1024), "5.0 MB");
    assert_eq!(fit_size(Some(vec2(840.0, 320.0)), MAX_MEDIA), vec2(420.0, 160.0));
    assert_eq!(fit_size(Some(vec2(100.0, 50.0)), MAX_MEDIA), vec2(100.0, 50.0));
    assert_eq!(fit_size(None, MAX_MEDIA), MAX_MEDIA);
    assert_eq!(natural_size(Some(0), Some(10)), None);
}

#[test]
fn previews() {
    let mut m = msg(NOON, 1);
    m.content = "\n  first line  \nsecond".into();
    assert_eq!(reply_preview(&m), "first line");
    assert_eq!(truncate_chars("héllo", 2), "hé…");
    assert_eq!(truncate_chars("hi", 5), "hi");
    m.content = "||ending:\nX dies|| ok".into();
    assert_eq!(reply_preview(&m), "[spoiler] ok");
    assert_eq!(mask_spoilers("a ||b|| c ||d|| e || f"), "a [spoiler] c [spoiler] e || f");
    assert_eq!(mask_spoilers("||||"), "[spoiler]");
    m.content.clear();
    m.attachments.push(Attachment::default());
    assert_eq!(reply_preview(&m), "Click to see attachment");
    let v2: Message = serde_json::from_str(r#"{"id":"5","content":"","flags":32768,"components":[{"type":10,"content":"\n  Layout title"},{"type":10,"content":"more"}]}"#).unwrap();
    assert_eq!(reply_preview(&v2), "Layout title", "a layout message quotes its texts");
}

#[test]
fn forwards_preview_and_placeholder() {
    let mut m = msg(NOON, 1);
    m.message_reference = Some(MessageReference { kind: 1, ..Default::default() });
    assert_eq!(placeholder(&m), Some("This forwarded message can't be shown."));
    assert_eq!(reply_preview(&m), "");
    m.message_snapshots = vec![MessageSnapshot::default()];
    assert_eq!(placeholder(&m), None);
    assert_eq!(reply_preview(&m), "Forwarded message");
    m.message_snapshots[0].message.content = "inner".into();
    assert_eq!(reply_preview(&m), "inner");
    let poll = |q: &str| Message { poll: Some(Box::new(Poll { question: crate::model::PollMedia { text: q.into(), emoji: None }, ..Default::default() })), ..msg(NOON, 1) };
    assert_eq!(reply_preview(&poll("Best?")), "Poll: Best?");
    assert_eq!(reply_preview(&poll(&"q".repeat(300))).chars().count(), 121);
    assert_eq!(placeholder(&poll("Best?")), None);
}

#[test]
fn preview_tokens() {
    let mut state = AppState::default();
    let bob = User { id: Id(5), username: "bob".into(), ..Default::default() };
    state.users.insert(bob.id, bob);
    let r = |t: &str| resolve_tokens(t, |tok| token_name(&state, None, &[], tok));
    assert_eq!(r("hi <@5> and <@!5>"), "hi @bob and @bob");
    assert_eq!(r("<@9> <:wave:123> <a:dance:7>"), "@unknown-user :wave: :dance:");
    assert_eq!(r("a < b > c <@x> <"), "a < b > c <@x> <");
}

/// Headless frames of the real view, built from the test fixture.
struct Harness {
    ctx: egui::Context,
    state: AppState,
    view: crate::ui::ViewState,
    images: images::ImageCache,
    theme: Theme,
    settings: crate::config::Settings,
    cmd: crate::backend::CommandSender,
    overrides: crate::overrides::LocalOverrides,
    _rx: tokio::sync::mpsc::UnboundedReceiver<Command>,
}

impl Harness {
    fn new() -> Self {
        let snapshot = serde_json::from_str(include_str!("../../../tests/fixtures/home/cache/snapshot.json")).unwrap();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let cmd = crate::backend::CommandSender(tx);
        let ctx = egui::Context::default();
        let theme = Theme::nightshade();
        crate::theme::ThemeApplier::default().apply(&ctx, &theme);
        Self {
            ctx,
            state: AppState::from_snapshot(snapshot),
            view: Default::default(),
            images: images::ImageCache::new(cmd.clone()),
            theme,
            settings: Default::default(),
            cmd,
            overrides: Default::default(),
            _rx: rx,
        }
    }

    fn frame(&mut self) {
        self.frame_with(Vec::new());
    }

    fn frame_with(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 600.0));
        let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        let ctx = self.ctx.clone();
        let mut out = ctx.run_ui(input, |ui| {
            let mut cx = UiCx {
                state: &mut self.state,
                view: &mut self.view,
                images: &mut self.images,
                theme: &mut self.theme,
                settings: &mut self.settings,
                cmd: &self.cmd,
                overrides: &mut self.overrides,
            };
            // Laid out first, as the shell does.
            if let Some(t) = cx.view.thread_panel.or(cx.state.split_channel) {
                egui::Panel::right("thread_panel").exact_size(400.0).show(ui, |ui| thread_chat(ui, &mut cx, t));
            }
            egui::CentralPanel::default().show(ui, |ui| show(ui, &mut cx));
            crate::ui::profile::show_popup(ui.ctx(), &mut cx);
        });
        out.textures_delta.clear();
        out
    }

    /// The text drawn by one frame.
    fn texts(&mut self) -> Vec<String> {
        let out = self.frame_with(Vec::new());
        out.shapes.iter().filter_map(|s| if let Shape::Text(t) = &s.shape { Some(t.galley.text().to_owned()) } else { None }).collect()
    }

    fn memo(&self) -> Memo {
        self.ctx.data(|d| d.get_temp(memo_id())).unwrap_or_default()
    }
}

/// An invite message in the open channel from a host who plays game 8 in session "sess".
fn invite_harness(me_host: bool) -> (Harness, Id, Id) {
    let mut h = Harness::new();
    let ch = h.state.selected_channel.unwrap();
    let me = h.state.me.as_ref().unwrap().id;
    let host = if me_host { me } else { Id(777) };
    let msg = Message { id: Id(9_999_999_999_999_999), channel_id: ch, author: User { id: host, username: "host".into(), ..Default::default() }, activity: serde_json::from_str(r#"{"type":1,"party_id":"p"}"#).unwrap(), application: serde_json::from_str(r#"{"id":"8","name":"Halo"}"#).unwrap(), ..Default::default() };
    let id = msg.id;
    h.state.messages.get_mut(&ch).unwrap().msgs.push(msg);
    let rich = crate::model::RichPresence { application_id: Some(Id(8)), session_id: Some("sess".into()), ..Default::default() };
    h.state.chat.presences.insert(Id(777), crate::model::UserPresence { activity: Some(crate::model::Activity { kind: 0, name: "Halo".into(), rich: Some(Box::new(rich)) }), ..Default::default() });
    h.state.conn = ConnState::Connected;
    h.state.rpc.sync(true, None, &h.cmd);
    h.state.rpc.apply(crate::rpc::RpcEvent::Connected { conn: 1, app: Id(8) });
    h.state.rpc.apply(crate::rpc::RpcEvent::Subscribed { conn: 1, events: vec!["ACTIVITY_JOIN"] });
    h.view.scroll_to_bottom = true;
    while h._rx.try_recv().is_ok() {}
    (h, ch, id)
}

fn sent_requests(h: &mut Harness) -> Vec<String> {
    std::iter::from_fn(|| h._rx.try_recv().ok()).filter(|c| !matches!(c, Command::LoadImage { .. })).map(|c| format!("{c:?}")).collect()
}

#[test]
fn an_invite_card_sends_one_join_on_a_click_and_nothing_on_draw() {
    let (mut h, ch, id) = invite_harness(false);
    for _ in 0..3 {
        h.frame();
    }
    let out = h.frame_with(Vec::new());
    let join = out.shapes.iter().find_map(|s| match &s.shape {
        Shape::Text(t) if t.galley.text() == "Join" => Some(t.visual_bounding_rect().center()),
        _ => None,
    });
    let texts = h.texts();
    assert!(texts.iter().any(|t| t == "host invited you to join Halo"), "{texts:?}");
    let pos = join.expect("a Join button");
    let hover = |h: &mut Harness| h.frame_with(vec![egui::Event::PointerMoved(pos)]);
    hover(&mut h);
    hover(&mut h);
    assert!(sent_requests(&mut h).is_empty(), "draw and hover send nothing");
    let btn = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    h.frame_with(vec![btn(true)]);
    h.frame_with(vec![btn(false)]);
    assert_eq!(sent_requests(&mut h), [format!("RpcRequest(Join {{ user: 777, session_id: \"sess\", app: 8, invite: Some(({}, {})) }})", ch.0, id.0)]);
    h.frame();
    assert!(sent_requests(&mut h).is_empty());
}

#[test]
fn my_own_invite_has_no_button_and_a_join_request_is_one_line() {
    let (mut h, ch, _) = invite_harness(true);
    h.frame();
    h.frame();
    let texts = h.texts();
    assert!(texts.iter().any(|t| t == "You invited people to join Halo") && !texts.iter().any(|t| t == "Join"), "{texts:?}");
    let m = h.state.messages.get_mut(&ch).unwrap().msgs.last_mut().unwrap();
    m.activity.as_mut().unwrap().kind = 5;
    h.frame();
    let texts = h.texts();
    assert!(texts.iter().any(|t| t == "You asked to join Halo"), "{texts:?}");
    assert!(sent_requests(&mut h).is_empty());
}

#[test]
fn thread_panel_beside_the_chat_keeps_its_own_state() {
    let mut h = Harness::new();
    let ch = h.state.selected_channel.unwrap();
    let thread = Id(9_000);
    let parent = h.state.channels[&ch].clone();
    h.state.channels.insert(thread, crate::model::Channel { id: thread, kind: channel_type::PUBLIC_THREAD, parent_id: Some(ch), ..parent });
    let msgs: Vec<Message> = h.state.messages[&ch].msgs.iter().map(|m| Message { channel_id: thread, ..m.clone() }).collect();
    let mid = msgs.last().unwrap().id;
    h.state.messages.insert(thread, crate::state::ChannelMessages { msgs, loaded: true, ..Default::default() });
    h.view.thread_panel = Some(thread);
    h.view.reply_to = Some((ch, mid, true));
    h.view.reaction_picker = Some((thread, mid));
    h.frame();
    assert_eq!(h.view.reply_to.map(|r| r.0), Some(ch), "the panel's box keeps the chat's reply");
    assert_eq!(h.view.reaction_picker, Some((thread, mid)), "the chat's list keeps the panel's picker");
    let panel: Memo = h.ctx.data(|d| d.get_temp(memo_id().with("thread_panel"))).unwrap_or_default();
    assert_eq!((panel.channel, h.memo().channel), (Some(thread), Some(ch)), "one list memory each");
    assert!(!panel.to_bottom, "the panel opened at its newest message");
    h.view.thread_panel = None;
    h.frame();
    assert_eq!(h.view.reaction_picker, None, "dropped with the panel");
}

#[test]
fn split_pane_beside_the_chat_keeps_its_own_memo() {
    let mut h = Harness::new();
    let ch = h.state.selected_channel.unwrap();
    let split = Id(9_100);
    let chan = h.state.channels[&ch].clone();
    h.state.channels.insert(split, crate::model::Channel { id: split, ..chan });
    let msgs: Vec<Message> = h.state.messages[&ch].msgs.iter().map(|m| Message { channel_id: split, ..m.clone() }).collect();
    h.state.messages.insert(split, crate::state::ChannelMessages { msgs, loaded: true, ..Default::default() });
    h.state.split_channel = Some(split);
    h.frame();
    let pane: Memo = h.ctx.data(|d| d.get_temp(memo_id().with("thread_panel"))).unwrap_or_default();
    assert_eq!((pane.channel, h.memo().channel), (Some(split), Some(ch)), "one list memory each");
    assert!(on_screen(&UiCx { state: &mut h.state, view: &mut h.view, images: &mut h.images, theme: &mut h.theme, settings: &mut h.settings, cmd: &h.cmd, overrides: &mut h.overrides }, split));
}

#[test]
fn prepending_history_keeps_reading_position() {
    let mut h = Harness::new();
    let ch = h.state.selected_channel.unwrap();
    let cm = h.state.messages.get_mut(&ch).unwrap();
    let older: Vec<Message> = cm.msgs.drain(..10).collect();
    (cm.has_more_before, cm.loaded, cm.loading) = (true, true, false);
    h.frame();
    assert!(h.memo().at_bottom, "opens at the bottom");

    // Read somewhere in the middle, then an older page arrives.
    h.view.scroll_to_message = Some(h.state.messages[&ch].msgs[8].id);
    h.frame();
    let before = h.memo();
    let (anchor, top) = before.anchor.unwrap();
    assert!(!before.at_bottom && before.offset > 0.0);
    h.state.messages.get_mut(&ch).unwrap().msgs.splice(0..0, older);
    h.frame();
    let after = h.memo();
    let (anchor_after, top_after) = after.anchor.unwrap();
    assert_eq!(anchor_after, anchor);
    assert!(top_after > top + 100.0, "rows were prepended above");
    let drift = (top_after - after.offset) - (top - before.offset);
    assert!(drift.abs() < 1.0, "anchor moved on screen by {drift}");

    // Back to the bottom: it sticks there when a new message arrives.
    h.view.scroll_to_bottom = true;
    h.frame();
    assert!(h.memo().at_bottom);
    let mut new = h.state.messages[&ch].msgs.last().unwrap().clone();
    new.id = Id(new.id.0 + (60_000 << 22));
    new.content = "a fresh message\nwith two lines".into();
    h.state.messages.get_mut(&ch).unwrap().msgs.push(new);
    h.frame();
    assert!(h.memo().at_bottom, "stays stuck to the bottom");
}

#[test]
fn overlays_edit_and_compact_mode_render() {
    let mut h = Harness::new();
    let ch = h.state.selected_channel.unwrap();
    let m = h.state.messages[&ch].msgs.last().unwrap().clone();
    let guild_id = h.state.channels[&ch].guild_id;
    h.view.profile_card = Some(crate::ui::ProfileTarget { user_id: m.author.id, guild_id, anchor: egui::pos2(300.0, 200.0), pivot: egui::Align2::LEFT_TOP });
    h.view.confirm_delete = Some((ch, m.id));
    h.view.reaction_picker = Some((ch, m.id));
    h.view.editing = Some((ch, m.id));
    h.view.edit_text = m.content.clone();
    h.view.reply_to = Some((ch, m.id, true));
    h.frame();
    h.frame();
    assert!(h.view.profile_card.is_some() && h.view.confirm_delete.is_some());
    assert_eq!(h.view.reaction_picker.is_some(), h.state.can_react(ch));
    assert_eq!(h.memo().edit_focus, Some(m.id));
    h.theme.layout.compact = true;
    h.frame();
    assert_eq!(h.view.editing, Some((ch, m.id)));
}

#[test]
fn rows_just_off_screen_skip_layout_without_changing_the_picture() {
    let mut h = Harness::new();
    // (text, position) of every text shape its clip rect lets through.
    let visible = |out: &egui::FullOutput| -> Vec<(String, egui::Pos2)> {
        let shown = |s: &&egui::epaint::ClippedShape| matches!(&s.shape, Shape::Text(t) if s.clip_rect.intersects(t.visual_bounding_rect()));
        out.shapes.iter().filter(shown).filter_map(|s| if let Shape::Text(t) = &s.shape { Some((t.galley.text().to_owned(), t.pos)) } else { None }).collect()
    };
    let texts = |out: &egui::FullOutput| out.shapes.iter().filter(|s| matches!(s.shape, Shape::Text(_))).count();
    h.frame();
    h.frame();
    // Measured a frame ago: the rows above the viewport keep their heights.
    let skipped = h.frame_with(Vec::new());
    // Tab walks this pass's widgets: every row in the margin is laid out for it.
    let tabbed = h.frame_with(vec![tab(true), tab(false)]);
    // A screen reader on: every row in the margin is laid out again.
    h.ctx.enable_accesskit();
    let full = h.frame_with(Vec::new());
    assert!(!visible(&full).is_empty());
    assert_eq!(visible(&skipped), visible(&full));
    assert!(texts(&skipped) < texts(&full), "rows off screen were laid out anyway");
    assert_eq!(texts(&tabbed), texts(&full), "a Tab press skipped rows");
}

fn tab(pressed: bool) -> egui::Event {
    egui::Event::Key { key: egui::Key::Tab, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE }
}

#[test]
fn focused_row_off_screen_stays_laid_out_when_history_is_prepended() {
    let mut h = Harness::new();
    let ch = h.state.selected_channel.unwrap();
    let cm = h.state.messages.get_mut(&ch).unwrap();
    let older: Vec<Message> = cm.msgs.drain(..2).collect();
    (cm.has_more_before, cm.loaded, cm.loading) = (true, true, false);
    h.frame();
    h.frame();
    // Past the composer, Tab lands in the first laid-out row: above the viewport.
    for _ in 0..40 {
        if h.memo().focus_row.is_some() {
            break;
        }
        h.frame_with(vec![tab(true), tab(false)]);
    }
    let row = h.memo().focus_row.expect("Tab reached a row");
    let at = |h: &Harness, id| h.state.messages[&ch].msgs.iter().position(|m| m.id == id);
    assert!(at(&h, row) < at(&h, h.memo().anchor.unwrap().0), "the focused row is off screen");
    h.frame();
    // Older history moves the row down, away from the focused widget's last rect; measured a
    // pass ago and still off screen, it is laid out for the focus.
    h.state.messages.get_mut(&ch).unwrap().msgs.splice(0..0, older);
    h.frame();
    assert_eq!(h.memo().heights[&row].at, h.ctx.input(|i| i.time));
}

#[test]
fn covers_follow_spoilers_and_hidden_words() {
    // (spoiler, spoilers open, hidden, revealed)
    assert!(covered(true, false, false, false));
    assert!(!covered(true, true, false, false), "open spoilers show");
    assert!(covered(false, false, true, false));
    assert!(covered(true, true, true, false), "hidden stays covered with spoilers open");
    assert!(!covered(true, false, true, true) && !covered(false, false, true, true), "revealed always shows");
    assert!(!covered(false, false, false, false));
}

#[test]
fn hidden_words_fold_and_show() {
    let mut h = Harness::new();
    let ch = h.state.selected_channel.unwrap();
    // The first three messages: alice's and bob's second mention async, bob's first doesn't.
    h.state.messages.get_mut(&ch).unwrap().msgs.truncate(3);
    h.settings.hidden_words = vec![crate::alerts::Keyword { text: "async".into(), whole_word: true }];
    h.frame();
    let texts = h.texts();
    assert_eq!(texts.iter().filter(|t| *t == "Hidden message").count(), 2, "{texts:?}");
    assert!(!texts.iter().any(|t| t.contains("async")), "{texts:?}");
    assert!(texts.iter().any(|t| t.contains("tokio")), "the other message stays: {texts:?}");
    // A click on "Show" is `memo.unhidden`: the messages draw normally again.
    let mut memo = h.memo();
    memo.unhidden = h.state.messages[&ch].msgs.iter().map(|m| m.id).collect();
    h.ctx.data_mut(|d| d.insert_temp(memo_id(), memo));
    for _ in 0..3 {
        h.frame();
    }
    let texts = h.texts();
    assert!(texts.iter().any(|t| t.contains("async")) && !texts.iter().any(|t| t == "Hidden message"), "{texts:?}");
}

#[test]
fn flagged_messages_fold_only_while_a_keyword_filter_is_on() {
    use crate::api::settings_proto::SettingValue;
    let mut h = Harness::new();
    let ch = h.state.selected_channel.unwrap();
    let me = h.state.me.as_ref().map(|u| u.id);
    let msgs = &mut h.state.messages.get_mut(&ch).unwrap().msgs;
    msgs.truncate(3);
    for m in msgs.iter_mut().filter(|m| Some(m.author.id) != me).take(1) {
        m.keyword_flagged = true;
    }
    let folded = |h: &mut Harness| {
        for _ in 0..3 {
            h.frame();
        }
        h.texts().iter().filter(|t| *t == "Hidden message").count()
    };
    assert_eq!(folded(&mut h), 0, "no filter on: a flagged message shows");
    h.state.account.settings.set_local(6, &[(vec![30, 2], SettingValue::Wrapped(1))]);
    assert_eq!(folded(&mut h), 1, "the flagged message folds with its Show line");
}

fn key(k: egui::Key, modifiers: egui::Modifiers) -> Vec<egui::Event> {
    vec![egui::Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers }]
}

#[test]
fn keyboard_mode_walks_the_messages_and_acts_on_one() {
    use egui::{Key, Modifiers as M};
    let mut h = Harness::new();
    let ch = h.state.selected_channel.unwrap();
    // My own message is the newest.
    let me = h.state.me.clone().unwrap();
    let last = h.state.messages[&ch].msgs.last().unwrap().id;
    let mine = Message { id: Id(last.0 + (1 << 22)), channel_id: ch, author: me, content: "my words".into(), ..Default::default() };
    h.state.messages.get_mut(&ch).unwrap().msgs.push(mine.clone());
    for _ in 0..3 {
        h.frame();
    }
    let ids: Vec<Id> = h.state.messages[&ch].msgs.iter().map(|m| m.id).collect();
    let n = ids.len();
    assert!(n >= 3 && h.memo().kbd.is_none());
    // The composer has the focus after opening a channel and keeps its keys, Esc included;
    // Tab moves on to the list and lands on the newest message.
    h.frame_with(key(Key::ArrowDown, M::NONE));
    assert!(h.memo().kbd.is_none());
    h.frame_with(key(Key::Escape, M::NONE));
    assert!(h.ctx.memory(|m| m.focused()).is_some(), "Esc on the empty box keeps its focus");
    h.frame_with(key(Key::Tab, M::NONE));
    h.frame();
    assert_eq!(h.memo().kbd, Some(ids[n - 1]), "Tab onto the list: the newest");
    h.frame_with(key(Key::Escape, M::NONE));
    assert_eq!(h.memo().kbd, None);
    assert!(h.ctx.memory(|m| m.focused()).is_some_and(|f| f != keys::stop_id(false)), "Esc hands the focus to the composer");
    // A click on the list (no widget focused) and Up goes in as well.
    let enter = |h: &mut Harness| {
        h.ctx.memory_mut(|m| m.focused().inspect(|f| m.surrender_focus(*f)));
        h.frame_with(key(Key::ArrowUp, M::NONE));
    };
    h.frame_with(key(Key::Escape, M::NONE));
    enter(&mut h);
    assert_eq!(h.memo().kbd, Some(ids[n - 1]), "up from nothing: the newest");
    h.frame_with(key(Key::ArrowUp, M::NONE));
    assert_eq!(h.memo().kbd, Some(ids[n - 2]));
    h.frame_with(key(Key::ArrowDown, M::NONE));
    assert_eq!(h.memo().kbd, Some(ids[n - 1]));
    // Esc leaves; Up goes back in.
    h.frame_with(key(Key::Escape, M::NONE));
    assert_eq!(h.memo().kbd, None);
    enter(&mut h);
    h.frame_with(key(Key::ArrowUp, M::NONE));
    // R replies and hands the keys to the composer.
    h.frame_with(key(Key::R, M::NONE));
    assert_eq!(h.view.reply_to.map(|r| (r.0, r.1)), Some((ch, ids[n - 2])));
    assert_eq!(h.memo().kbd, None);
    // Backspace on my message asks before deleting: nothing is requested yet. (Esc cancels the
    // reply, the box takes the focus back once the reply is gone, the next Esc lets go.)
    for _ in 0..3 {
        h.frame_with(key(Key::Escape, M::NONE));
    }
    enter(&mut h);
    h.frame_with(key(Key::Backspace, M::NONE));
    assert_eq!(h.view.confirm_delete, Some((ch, mine.id)));
    while let Ok(c) = h._rx.try_recv() {
        assert!(!matches!(c, Command::DeleteMessage { .. }), "no request without the confirmation: {c:?}");
    }
    h.view.confirm_delete = None;
    h.frame(); // the modal layer of the last pass goes
    // + opens the reaction picker for the focused message (when reactions are allowed here).
    enter(&mut h);
    h.frame_with(key(Key::Plus, M::SHIFT));
    assert_eq!(h.view.reaction_picker.is_some(), h.state.can_react(ch), "{:?}", h.view.reaction_picker);
    if let Some((c, m)) = h.view.reaction_picker {
        assert_eq!((c, m), (ch, mine.id));
        assert!(h.memo().picker.is_some(), "anchored under the row");
        h.frame_with(key(Key::Escape, M::NONE));
        assert!(h.view.reaction_picker.is_none() && h.memo().picker.is_none(), "Esc closes it");
    }
    h.frame();
    // E edits it.
    enter(&mut h);
    h.frame_with(key(Key::E, M::NONE));
    assert_eq!((h.view.editing, h.view.edit_text.as_str()), (Some((ch, mine.id)), "my words"));
    h.view.editing = None;
    // A character that is no action starts a message: the mode ends, the box is focused and the
    // draft holds that very character.
    h.frame_with(key(Key::Escape, M::NONE));
    enter(&mut h);
    assert!(h.memo().kbd.is_some());
    h.frame_with(vec![egui::Event::Text("x".into())]);
    h.frame();
    assert_eq!(h.memo().kbd, None);
    assert!(h.ctx.memory(|m| m.focused()).is_some(), "the composer is focused again");
    assert_eq!(h.view.drafts.get(&ch).map(String::as_str), Some("x"));
    // With a widget focused, the keys are not taken.
    h.frame_with(key(Key::ArrowUp, M::NONE));
    assert_eq!(h.memo().kbd, None);
}

#[test]
fn the_alt_chip_follows_with_image_descriptions() {
    let mut h = Harness::new();
    let ch = h.state.selected_channel.unwrap();
    let last = h.state.messages[&ch].msgs.last().unwrap().id;
    let pic = |n: u64, alt: Option<&str>| crate::model::Attachment { id: Id(n), filename: format!("p{n}.png"), content_type: Some("image/png".into()), width: Some(400), height: Some(300), description: alt.map(Into::into), ..Default::default() };
    let m = Message { id: Id(last.0 + (1 << 22)), channel_id: ch, author: h.state.me.clone().unwrap(), content: "two".into(), attachments: vec![pic(1, Some("hills")), pic(2, None)], ..Default::default() };
    h.state.messages.get_mut(&ch).unwrap().msgs.push(m);
    for _ in 0..3 {
        h.frame();
    }
    assert!(!h.texts().iter().any(|t| t == "ALT"), "the setting is off by default");
    // Chat > "With image descriptions" is 6.7.
    h.state.account.settings.proto.insert(6, vec![0x38, 1]);
    for _ in 0..3 {
        h.frame();
    }
    assert!(h.texts().iter().any(|t| t == "ALT"));
}

#[test]
fn blocked_messages_fold_and_show() {
    let mut h = Harness::new();
    let ch = h.state.selected_channel.unwrap();
    h.state.messages.get_mut(&ch).unwrap().msgs.truncate(3);
    let blocked = h.state.messages[&ch].msgs[0].author.id;
    let n = h.state.messages[&ch].msgs.iter().filter(|m| m.author.id == blocked).count();
    h.state.social.relationships.insert(blocked, crate::model::Relationship { id: blocked, kind: 2, ..Default::default() });
    h.frame();
    let texts = h.texts();
    assert!(texts.iter().any(|t| t.starts_with("1 blocked message") || t.starts_with(&format!("{n} blocked"))), "{texts:?}");
    // "Show" is `memo.unhidden`: the messages draw normally again.
    let mut memo = h.memo();
    memo.unhidden = h.state.messages[&ch].msgs.iter().map(|m| m.id).collect();
    h.ctx.data_mut(|d| d.insert_temp(memo_id(), memo));
    for _ in 0..3 {
        h.frame();
    }
    // Opened, the run keeps a "Hide" row above its first message and the messages show.
    let texts = h.texts();
    assert!(texts.iter().any(|t| t.starts_with("1 blocked message")) && texts.iter().any(|t| t == "Hide") && !texts.iter().any(|t| t == "Show"), "{texts:?}");
    assert!(texts.iter().any(|t| t.contains("Morning all")), "{texts:?}");
    // "Hide" is the run's ids leaving `memo.unhidden`: folded again.
    let mut memo = h.memo();
    memo.unhidden.clear();
    h.ctx.data_mut(|d| d.insert_temp(memo_id(), memo));
    for _ in 0..3 {
        h.frame();
    }
    let texts = h.texts();
    assert!(texts.iter().any(|t| t == "Show") && !texts.iter().any(|t| t.contains("Morning all")), "{texts:?}");
}

#[test]
fn text_style_sizes_are_part_of_the_layout_key() {
    // High Contrast's body size under Chat font scaling changes no fingerprint.
    let mut h = Harness::new();
    h.frame();
    let old = h.memo().heights.values().next().unwrap().key;
    h.ctx.global_style_mut(|s| {
        s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(21.0));
    });
    h.frame();
    assert!(h.memo().heights.values().any(|r| r.key != old));
}

#[test]
fn new_divider_stays_for_the_visit() {
    let mut h = Harness::new();
    let ch = h.state.selected_channel.unwrap();
    let ids: Vec<Id> = h.state.messages[&ch].msgs.iter().map(|m| m.id).collect();
    let read = ids[ids.len() - 4];
    h.state.channels.get_mut(&ch).unwrap().last_message_id = ids.last().copied();
    h.state.read_states.get_mut(&ch).unwrap().last_message_id = Some(read);
    // Reopened with unread messages: the read position is captured before any ack.
    h.state.select_channel(h.state.dm_order[0]);
    h.state.select_channel(ch);
    h.frame();
    assert_eq!(h.state.unread_marker, Some((ch, read)));
    // Acked while viewing: the divider keeps its place until the channel is left.
    h.state.mark_read(ch);
    h.frame();
    assert_eq!(h.state.unread_marker, Some((ch, read)));
}

#[test]
fn empty_dm_offline_opens_on_its_start() {
    let mut h = Harness::new();
    let dm = h.state.dm_order[0];
    h.state.select_channel(dm);
    let start = format!("This is the start of your conversation with {}.", h.state.channel_name(dm));
    let texts = h.texts();
    assert!(texts.contains(&start), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Messages load when you're connected."), "{texts:?}");
}

/// The open channel with its read state behind the newest message.
fn unread_harness() -> (Harness, Id, Id) {
    let mut h = Harness::new();
    let ch = h.state.selected_channel.unwrap();
    let ids: Vec<Id> = h.state.messages[&ch].msgs.iter().map(|m| m.id).collect();
    let (read, newest) = (ids[ids.len() - 2], *ids.last().unwrap());
    h.state.channels.get_mut(&ch).unwrap().last_message_id = Some(newest);
    h.state.read_states.get_mut(&ch).unwrap().last_message_id = Some(read);
    h.state.read_states.get_mut(&ch).unwrap().mention_count = 0;
    h.frame();
    assert!(h.state.is_unread(ch), "set up unread");
    (h, ch, newest)
}

fn esc() -> egui::Event {
    egui::Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

#[test]
fn escape_marks_the_open_channel_read() {
    let (mut h, ch, newest) = unread_harness();
    h.frame_with(vec![esc()]);
    assert_eq!(h.state.read_states[&ch].last_message_id, Some(newest));
    assert_eq!(h.view.pending_acks.get(&ch), Some(&newest));
    assert!(h.memo().bar_closed);
}

#[test]
fn escape_cancels_a_reply_before_it_reads() {
    let (mut h, ch, newest) = unread_harness();
    h.view.reply_to = Some((ch, newest, true));
    h.frame_with(vec![esc()]);
    assert!(h.state.is_unread(ch), "the first Esc only cancels the reply");
    assert!(h.view.pending_acks.is_empty());
}

#[test]
fn an_age_restricted_channel_opens_after_continue_and_a_minor_stays_out() {
    let mut h = Harness::new();
    let ch = h.state.selected_channel.unwrap();
    h.state.channels.get_mut(&ch).unwrap().nsfw = true;
    h.frame();
    let out = h.frame_with(Vec::new());
    let find = |out: &egui::FullOutput, text: &str| out.shapes.iter().find_map(|s| match &s.shape {
        Shape::Text(t) if t.galley.text() == text => Some(t.visual_bounding_rect().center()),
        _ => None,
    });
    assert!(find(&out, "This channel is age-restricted").is_some() && h.texts().iter().all(|t| !t.contains("Nice. I'm building")), "the gate stands in front of the messages");
    let pos = find(&out, "Continue").expect("a Continue button");
    let btn = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    h.frame_with(vec![egui::Event::PointerMoved(pos)]);
    h.frame_with(vec![btn(true)]);
    h.frame_with(vec![btn(false)]);
    h.frame();
    let texts = h.texts();
    assert!(texts.iter().any(|t| t.contains("Nice. I'm building")) && !texts.iter().any(|t| t == "This channel is age-restricted"), "{texts:?}");
    h.state.me.as_mut().unwrap().nsfw_allowed = Some(false);
    h.frame();
    assert!(h.texts().iter().any(|t| t == "You can't view this channel"), "an answer never lets a minor in");
}

#[test]
fn alt_click_marks_a_message_unread_and_a_plain_click_does_not() {
    let mut h = Harness::new();
    let ch = h.state.selected_channel.unwrap();
    h.frame();
    h.frame();
    let out = h.frame_with(Vec::new());
    let pos = out
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text().contains("Nice. I'm building") => Some(t.visual_bounding_rect().center()),
            _ => None,
        })
        .expect("the message text");
    let click = |h: &mut Harness, mods: egui::Modifiers| {
        let btn = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: mods };
        h.frame_with(vec![egui::Event::ModifiersChanged(mods), egui::Event::PointerMoved(pos)]);
        h.frame_with(vec![btn(true)]);
        h.frame_with(vec![btn(false)]);
    };
    let before = h.state.unread_marker;
    click(&mut h, egui::Modifiers::NONE);
    assert_eq!(h.state.unread_marker, before, "a plain click on a row marks nothing");
    click(&mut h, egui::Modifiers::ALT);
    assert!(h.state.unread_marker.is_some_and(|(c, _)| c == ch) && h.state.unread_marker != before, "Alt+click marks the message unread");
}

#[test]
fn context_menu_opens_and_closes_on_escape() {
    let mut h = Harness::new();
    let ch = h.state.selected_channel.unwrap();
    let mid = h.state.messages[&ch].msgs.last().unwrap().id;
    h.frame();
    let mut memo = h.memo();
    memo.menu = Some(MsgMenu { id: mid, anchor: Rect::from_pos(pos2(400.0, 300.0)), from_button: false, new: true });
    h.ctx.data_mut(|d| d.insert_temp(memo_id(), memo));
    h.frame();
    h.frame();
    assert!(egui::Popup::is_any_open(&h.ctx) && h.memo().menu.is_some());
    let esc = egui::Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    h.frame_with(vec![esc]);
    h.frame();
    assert!(h.memo().menu.is_none() && !egui::Popup::is_any_open(&h.ctx));
    assert!(h.view.pending_acks.is_empty(), "closing a menu does not mark the channel read");
}

#[test]
fn jump_bar_shows_when_scrolled_up() {
    let mut h = Harness::new();
    let ch = h.state.selected_channel.unwrap();
    h.frame();
    assert!(!viewing_older(&h.state, ch, &h.memo()));
    h.view.scroll_to_message = Some(h.state.messages[&ch].msgs[1].id);
    h.frame();
    h.frame();
    assert!(viewing_older(&h.state, ch, &h.memo()));
}

#[test]
fn quick_reactions_prefer_recent_ones() {
    let ctx = egui::Context::default();
    let uni = |e: &str| Emoji { id: None, name: Some(e.into()), animated: false };
    let names = |v: Vec<Emoji>| v.into_iter().map(|e| e.name.unwrap_or_default()).collect::<Vec<_>>();
    assert_eq!(names(quick_reactions(&ctx, |_| true)), ["👍", "❤️", "🔥"]);
    let foreign = Emoji { id: Some(Id(7)), name: Some("blob".into()), animated: false };
    ctx.data_mut(|d| d.insert_temp(recent_reactions_id(), vec![uni("🎉"), foreign, uni("👍")]));
    // Custom emoji of another guild are skipped; duplicates of the defaults collapse.
    assert_eq!(names(quick_reactions(&ctx, |_| false)), ["🎉", "👍", "❤️"]);
    assert_eq!(names(quick_reactions(&ctx, |id| id == Id(7))), ["🎉", "blob", "👍"]);
}

#[test]
fn emoji_without_glyph_becomes_shortcode() {
    let h = Harness::new();
    let mut got = Vec::new();
    let mut out = h.ctx.run_ui(Default::default(), |ui| {
        got = ["plain text", "ok 😀"].map(|t| missing_emoji(ui, t)).to_vec();
        // An emoji newer than every installed font (which one depends on the OS version).
        let font = FontId::proportional(20.0);
        let lacking = emojis::iter().filter(|e| e.as_str().chars().count() == 1).find(|e| {
            let c = e.as_str().chars().next().unwrap_or(' ');
            ('\u{1F400}'..='\u{1FAFF}').contains(&c) && !ui.fonts_mut(|f| f.has_glyph(&font, c))
        });
        if let Some(e) = lacking {
            let code = crate::emoji::shortcode(e).unwrap_or(e.name());
            assert_eq!(missing_emoji(ui, &format!("hi {e}!")), Some((3..3 + e.as_str().len(), code)));
        }
        // The OS color font has 🦀; egui's monochrome one does not.
        #[cfg(windows)]
        assert_eq!(missing_emoji(ui, "hi 🦀!"), None);
    });
    out.textures_delta.clear();
    assert_eq!(got, [None, None]);
}

#[test]
fn a_callout_wraps_and_grows() {
    let h = Harness::new();
    let pal = Pal::new(&Theme::nightshade());
    let mut heights = Vec::new();
    let mut out = h.ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(200.0, 800.0))), ..Default::default() }, |ui| {
        for text in ["Short.", "A much longer note that has to wrap over several lines in a narrow column."] {
            let top = ui.cursor().top();
            callout(ui, &pal, Callout::Info, text);
            heights.push(ui.min_rect().bottom() - top);
        }
    });
    out.textures_delta.clear();
    assert!(heights[0] >= 40.0 && heights[1] > heights[0] + 20.0, "{heights:?}");
}

#[test]
fn message_links() {
    assert_eq!(message_link(Some(Id(1)), Id(2), Id(3)), "https://discord.com/channels/1/2/3");
    assert_eq!(message_link(None, Id(2), Id(3)), "https://discord.com/channels/@me/2/3");
}

#[test]
fn hides_content_that_is_only_a_media_link() {
    let mut m = msg(NOON, 1);
    m.content = "https://example.com/a.png".into();
    m.embeds.push(Embed { kind: Some("image".into()), url: Some(m.content.clone()), ..Default::default() });
    assert!(content_is_media_link(&m));
    m.embeds[0].kind = Some("rich".into());
    assert!(!content_is_media_link(&m));
}

#[test]
fn compact_avatars_push_the_name_right_and_default_to_off() {
    let mut h = Harness::new();
    assert!(!h.settings.compact_avatars);
    h.theme.layout.compact = true;
    let name_x = |h: &mut Harness| {
        h.frame();
        let out = h.frame_with(Vec::new());
        out.shapes.iter().filter_map(|s| if let Shape::Text(t) = &s.shape { Some((t.galley.text().to_owned(), t.pos.x)) } else { None }).find(|(text, _)| text.ends_with(':')).map(|(_, x)| x)
    };
    let without = name_x(&mut h).expect("a compact name");
    h.settings.compact_avatars = true;
    let with = name_x(&mut h).expect("a compact name");
    assert!(with >= without + 16.0, "{without} -> {with}");
}

#[test]
fn the_rustcord_design_shows_the_time_alone_and_the_weekday_on_the_divider() {
    let t = TimeLabels { header: "Today at 14:12".into(), full: "full".into(), short: "14:12".into() };
    assert_eq!(rows::header_time_for(true, &t), "14:12");
    assert_eq!(rows::header_time_for(false, &t), "Today at 14:12");
    let at = chrono::DateTime::parse_from_rfc3339("2026-11-10T14:12:00+00:00").ok();
    assert_eq!(rows::day_text_at(at), "Tuesday, 10 November 2026");
    assert_eq!(rows::day_text_at(None), "");
}

#[test]
fn a_mention_row_is_inset_only_in_the_rustcord_design() {
    let r = Rect::from_min_size(pos2(0.0, 10.0), vec2(300.0, 40.0));
    assert_eq!(rows::mention_rect_for(false, r), r);
    assert_eq!(rows::mention_rect_for(true, r), Rect::from_min_size(pos2(8.0, 10.0), vec2(284.0, 40.0)));
}
