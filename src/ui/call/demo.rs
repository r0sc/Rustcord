//! The call view's test hooks (`RUSTCORD_CALL_DEMO`, offline only), moved out of `call.rs`.

use super::{Modal, ShareForm, screen_share, stream_key, tiles};
use crate::ui::UiCx;
use crate::model::{Id, VoiceState};
use crate::voice::video::{MonitorInfo, ScreenSource, VideoFrames, VideoKey, WindowInfo};
use std::sync::OnceLock;
use std::time::Instant;

/// Test hook `RUSTCORD_CALL_DEMO=<comma list>`, with `RUSTCORD_OPEN=voice:<id>,channel:<id>`
/// (applied once I am in that call): call states offline mode can't reach. No request is sent
/// (the visible videos go to the local voice task like any shown tile). `people` (the cached
/// users join: one speaking, one muted, one deafened and live, one with the camera on),
/// `video` (their camera as a 4:3 test picture, my camera on, the live stream watched),
/// `share` (I share my screen), `focus` (the first tile expanded), `chat` (text chat open),
/// `hidevoice` / `hidestrip` (the header menu's two switches on), `connecting` (still joining), `picker` (the screen share picker with sample sources; `picker-windows` and `picker-devices` open the other tabs; with `share`, `picker-switch` opens it as "Change what you stream" while the window "main.rs" streams at 720p and 15 fps),
/// `stream:<picture>` (with `people`: the third user's stream, watched, showing that local PNG /
/// JPEG instead of `video`'s test desktop; README screenshots), `connect` (joining for the first
/// 2 s after start, then connected: the island's dot and width; local state only), `speak` (with
/// `people`: the first person speaks from 2 s to 4 s, `demo_speak`), `verify` (everyone has keys:
/// View verification code in their menus; `verify-open` also opens the first person's dialog), `preview` (half a second
/// in, two messages arrive in the call's channel: the new message previews), `details` (made-up ping, loss and privacy codes for the user panel's Voice connected popout; with `people`).
/// `hang` (with `people`: hang statuses for me and the first three; my chip shows mine), `silence` (the silence notice after 0.4 s instead of 15 s), `rooms` (two more voice rooms: one locked, one
/// full), `denied` (the connected channel takes Speak, Video and Use Voice Activity from everyone).
/// `RUSTCORD_CALL_DEMO` lists `flag` (offline demos only).
pub(in crate::ui) fn demo_wants(flag: &str) -> bool {
    flags().split(',').any(|x| x.trim() == flag)
}

/// `popout-embedded`: the pop-out window is drawn inside the root window.
pub(super) fn wants_embedded() -> bool {
    demo_wants("popout-embedded")
}

/// `RUSTCORD_CALL_DEMO`, read once; empty unless `RUSTCORD_OFFLINE` is set too.
fn flags() -> &'static str {
    static FLAGS: OnceLock<String> = OnceLock::new();
    FLAGS.get_or_init(|| if std::env::var_os("RUSTCORD_OFFLINE").is_some() { std::env::var("RUSTCORD_CALL_DEMO").unwrap_or_default() } else { String::new() })
}

pub(in crate::ui) fn demo(cx: &mut UiCx<'_>) {
    let flags = flags();
    if cx.state.voice.channel_id.is_some() && flags.split(',').any(|f| f.trim() == "connect") {
        static START: OnceLock<Instant> = OnceLock::new();
        cx.state.voice.connected = START.get_or_init(Instant::now).elapsed().as_secs_f32() > 2.0;
    }
    if flags.is_empty() || cx.view.call_ui.demo_done {
        return;
    }
    let (Some(ch), Some(me), Some(frames)) = (cx.state.voice.channel_id, cx.state.me.as_ref().map(|u| u.id), cx.view.call_ui.frames.clone()) else { return };
    cx.view.call_ui.demo_done = true;
    let guild_id = cx.state.channels.get(&ch).and_then(|c| c.guild_id);
    let mut others: Vec<Id> = cx.state.users.keys().copied().filter(|&u| u != me).collect();
    others.sort_unstable();
    for flag in flags.split(',').map(str::trim) {
        match flag {
            // The voice panel's details popout gets made-up numbers and codes (the third person streams).
            "details" => crate::voice::details::demo(ch, &crate::voice::video::stream::stream_key(guild_id, ch, others.get(2).copied().unwrap_or(me))),
            "people" => {
                let states = cx.state.voice_states.entry(ch).or_default();
                for (i, &user_id) in others.iter().take(4).enumerate() {
                    let mut vs = VoiceState { guild_id, channel_id: Some(ch), user_id, ..Default::default() };
                    match i {
                        // `speak` starts them silent (`demo_speak`).
                        0 if flags.split(',').any(|f| f.trim() == "speak") => {}
                        0 => _ = cx.state.voice.speaking.insert(user_id),
                        1 => vs.self_mute = true,
                        2 => (vs.self_mute, vs.self_deaf, vs.self_stream) = (true, true, true),
                        _ => vs.self_video = true,
                    }
                    states.insert(user_id, vs);
                }
            }
            // Hang statuses: mine (a preset, as if picked) and the first three people's; I am online.
            "hang" => {
                crate::activity::hang::set(crate::activity::hang::Hang::preset(crate::activity::hang::Preset::Focusing));
                cx.state.chat.my_status.get_or_insert(crate::model::UserStatus::Online);
                for (&u, t) in others.iter().zip(["Gaming", "Brb", "touching grass"]) {
                    crate::activity::hang::note(u, Some(t.to_owned()));
                }
            }
            // The channel is a stage: two speakers and an audience of three, one with a hand up,
            // me among them. `stage-off` has no live stage; `stage-mod` gives me the moderator permissions (they combine).
            "stage" | "stage-off" | "stage-mod" => {
                if let Some(c) = cx.state.channels.get_mut(&ch) {
                    c.kind = crate::model::channel_type::GUILD_STAGE_VOICE;
                }
                let has = |f: &str| flags.split(',').any(|x| x.trim() == f);
                if !has("stage-off") {
                    let topic = "Rust 2027: what do you want next?".to_owned();
                    cx.state.stages.upsert(crate::model::StageInstance { id: ch, guild_id: guild_id.unwrap_or_default(), channel_id: ch, topic, privacy_level: 2 });
                }
                if has("stage-mod") && let Some(g) = guild_id.and_then(|g| cx.state.guilds.iter_mut().find(|x| x.id == g)) {
                    let bits = crate::model::perm::MANAGE_CHANNELS | crate::model::perm::MUTE_MEMBERS | crate::model::perm::MOVE_MEMBERS;
                    let everyone = g.id;
                    if let Some(r) = g.roles.iter_mut().find(|r| r.id == everyone) {
                        r.permissions.0 |= bits | crate::model::perm::VIEW_CHANNEL;
                    }
                }
                let hand = Some("2026-01-01T10:00:00+00:00".to_owned());
                let states = cx.state.voice_states.entry(ch).or_default();
                for (i, &user_id) in others.iter().take(5).enumerate() {
                    let vs = VoiceState { guild_id, channel_id: Some(ch), user_id, suppress: i >= 2, request_to_speak_timestamp: if i == 3 { hand.clone() } else { None }, ..Default::default() };
                    states.insert(user_id, vs);
                }
                states.insert(me, VoiceState { guild_id, channel_id: Some(ch), user_id: me, suppress: true, ..Default::default() });
            }
            // The connected channel takes Speak, Video and Use Voice Activity from everyone.
            "denied" => {
                let bits = crate::model::perm::SPEAK | crate::model::perm::STREAM | crate::model::perm::USE_VAD;
                if let (Some(c), Some(g)) = (cx.state.channels.get_mut(&ch), guild_id) {
                    c.permission_overwrites.push(crate::model::Overwrite { id: g, kind: 0, allow: crate::model::Perms(0), deny: crate::model::Perms(bits) });
                }
            }
            // Two more voice rooms in this server: one I may not join (a lock), one full (limit 2, two inside).
            "rooms" => {
                let parent = cx.state.channels.get(&ch).and_then(|c| c.parent_id);
                let room = |n: u64, name: &str, limit: Option<u32>, deny: u64| crate::model::Channel {
                    id: Id(ch.0 + n),
                    kind: crate::model::channel_type::GUILD_VOICE,
                    guild_id,
                    parent_id: parent,
                    name: Some(name.into()),
                    position: n as i32 + 5,
                    user_limit: limit,
                    permission_overwrites: guild_id.map(|g| crate::model::Overwrite { id: g, kind: 0, allow: crate::model::Perms(0), deny: crate::model::Perms(deny) }).into_iter().collect(),
                    ..Default::default()
                };
                let (locked, full) = (room(1, "Staff room", None, crate::model::perm::CONNECT), room(2, "Small room", Some(2), 0));
                cx.state.channels.extend([(locked.id, locked), (full.id, full.clone())]);
                let states = cx.state.voice_states.entry(full.id).or_default();
                for &user_id in others.iter().take(2) {
                    states.insert(user_id, VoiceState { guild_id, channel_id: Some(full.id), user_id, ..Default::default() });
                }
            }
            "video" => {
                let v = &mut cx.state.voice.video;
                v.camera_on = true;
                demo_frame(&frames, VideoKey::User(me), (1280, 720), false);
                if let Some(&cam) = others.get(3) {
                    v.remote.insert(VideoKey::User(cam), (640, 480));
                    demo_frame(&frames, VideoKey::User(cam), (640, 480), false);
                }
                if let Some(&streamer) = others.get(2) {
                    let key = stream_key(guild_id, ch, streamer);
                    v.remote.insert(VideoKey::Stream(key.clone()), (1280, 720));
                    demo_frame(&frames, VideoKey::Stream(key.clone()), (1280, 720), true);
                    cx.view.call_ui.watching.insert(key, Some(Instant::now()));
                }
            }
            // The watched stream zoomed 3 times, off centre (with `video`).
            "zoom" => {
                if let Some(&streamer) = others.get(2) {
                    cx.view.call_ui.zoom.insert(VideoKey::Stream(stream_key(guild_id, ch, streamer)), super::zoom::Zoom { scale: 3.0, pan: egui::vec2(-120.0, 40.0) });
                }
            }
            "share" => {
                let key = stream_key(guild_id, ch, me);
                demo_frame(&frames, VideoKey::Stream(key.clone()), (1280, 720), true);
                cx.state.voice.video.screen_share = Some(key);
                if let Some(vs) = cx.state.voice_states.get_mut(&ch).and_then(|m| m.get_mut(&me)) {
                    vs.self_stream = true;
                }
            }
            "focus" => cx.view.call_ui.focus = tiles(cx, ch).first().map(|t| t.key.clone()),
            // The small video: the third person's stream is kept, as if the call view had shown it (with `video`).
            "pip" => cx.view.call_ui.pip.demo(VideoKey::Stream(stream_key(guild_id, ch, others.get(2).copied().unwrap_or(me)))),
            "chat" => cx.view.call_ui.chat = true,
            // The call in its own window (`popout.rs`); `popout-embedded` draws that window inside the root so a screenshot shows it.
            "popout" | "popout-embedded" => cx.view.call_ui.popout.on = true,
            "verify" => crate::voice::dave::demo_peers(me, &others),
            // The "Always preview video" dialog with a synthetic picture (no camera is opened).
            "camtest" => demo_frame(&frames, VideoKey::User(me), (1280, 720), false),
            "campreview" => {
                cx.view.call_ui.cam_preview = true;
                demo_frame(&frames, VideoKey::User(me), (1280, 720), false);
            }
            // The fourth person's camera turned off for me.
            "videooff" => cx.view.call_ui.video_off.extend(others.get(3)),
            "hidevoice" => cx.view.call_ui.hide_voice_only = true,
            "hidestrip" => cx.view.call_ui.hide_strip = true,
            "connecting" => cx.state.voice.connected = false,
            // The soundboard picker open with fixture sounds (`soundboard::demo_open`).
            "soundboard" | "soundboard-nitro" => super::soundboard::demo_open(cx, flag == "soundboard-nitro", ""),
            // No Nitro, the other servers' groups open and the list at its end (FakeNitro's sounds).
            "soundboard-end" => {
                super::soundboard::demo_open(cx, false, "");
                cx.view.call_ui.sounds.demo_end = true;
            }
            // Open with an empty store: the sound lists are asked for and fail ("Not connected").
            "soundboard-failed" => cx.view.call_ui.sounds.demo_open = true,
            s if s.starts_with("soundboard-search:") => super::soundboard::demo_open(cx, true, &s["soundboard-search:".len()..]),
            "connect" => {}
            "picker" | "picker-windows" | "picker-devices" | "picker-switch" => {
                let v = &mut cx.state.voice.video;
                v.cameras = vec![
                    crate::voice::video::CameraInfo { id: "usb#hdmi-capture".into(), name: "HDMI capture card".into() },
                    crate::voice::video::CameraInfo { id: "usb#webcam".into(), name: "Integrated webcam".into() },
                ];
                v.monitors = vec![
                    MonitorInfo { source: ScreenSource::Monitor(1), name: "Screen 1".into(), width: 2560, height: 1440, primary: true },
                    MonitorInfo { source: ScreenSource::Monitor(2), name: "Screen 2".into(), width: 1920, height: 1080, primary: false },
                ];
                let window = |n: u64, title: &str, process: &str| WindowInfo { source: ScreenSource::Window(n), title: title.into(), process: process.into() };
                v.windows = vec![window(3, "main.rs - Rustcord", "code.exe"), window(4, "Terminal", "wt.exe"), window(5, "Untitled - Paint", "mspaint.exe")];
                cx.view.call_ui.share = ShareForm::default();
                screen_share::demo_pick(&mut cx.view.call_ui.share, ScreenSource::Monitor(1), flag);
                cx.view.modal = Some(Modal::ScreenShare);
                if flag == "picker-switch" {
                    cx.view.call_ui.live = Some((ScreenSource::Window(3), 720, 15));
                    screen_share::open_switch_demo(cx);
                }
            }
            s if s.starts_with("stream:") => {
                let path = &s["stream:".len()..];
                let (Some(&streamer), Ok(img)) = (others.get(2), image::open(path)) else {
                    eprintln!("rustcord: RUSTCORD_CALL_DEMO stream picture {path}: needs `people` and a readable PNG / JPEG");
                    continue;
                };
                let img = img.to_rgba8();
                let (w, h) = img.dimensions();
                let key = stream_key(guild_id, ch, streamer);
                cx.state.voice.video.remote.insert(VideoKey::Stream(key.clone()), (w, h));
                if let Some(writer) = frames.writer(VideoKey::Stream(key.clone())) {
                    writer.write(w, h, |px| px.copy_from_slice(img.as_raw()));
                }
                cx.view.call_ui.watching.insert(key, Some(Instant::now()));
            }
            _ => {}
        }
    }
}

/// Test hook `RUSTCORD_CALL_DEMO=people,speak` (run by the stage): the first person speaks from 2 s to 4 s
/// after the stage first drew; local state only.
pub(super) fn demo_speak(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    static START: OnceLock<Instant> = OnceLock::new();
    if !demo_wants("speak") || !cx.view.call_ui.demo_done {
        return;
    }
    let (t, me) = (START.get_or_init(Instant::now).elapsed().as_secs_f32(), cx.state.me.as_ref().map(|u| u.id));
    let first = cx.state.users.keys().copied().filter(|&u| Some(u) != me).min();
    let Some(first) = first else { return };
    if (2.0..4.0).contains(&t) {
        cx.state.voice.speaking.insert(first);
    } else {
        cx.state.voice.speaking.remove(&first);
    }
    if let Some(next) = [2.0, 4.0].into_iter().find(|&at| at > t) {
        ctx.request_repaint_after(std::time::Duration::from_secs_f32(next - t));
    }
}

/// A test picture for the demo: a person in front of a warm wall, or a desktop with two windows.
fn demo_frame(frames: &VideoFrames, key: VideoKey, (w, h): (u32, u32), desktop: bool) {
    let Some(writer) = frames.writer(key) else { return };
    writer.write(w, h, |px| {
        for (i, p) in px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = ((i as u32 % w) as f32 / w as f32, (i as u32 / w) as f32 / h as f32);
            let rgb = if desktop {
                let window = |l: f32, t: f32, r: f32, b: f32| x > l && x < r && y > t && y < b;
                if y > 0.94 {
                    [24, 24, 30]
                } else if window(0.08, 0.1, 0.55, 0.7) {
                    if y < 0.15 { [60, 64, 80] } else { [235, 235, 240] }
                } else if window(0.45, 0.3, 0.9, 0.85) {
                    if y < 0.35 { [50, 50, 56] } else { [30, 30, 36] }
                } else {
                    [(30.0 + 60.0 * x) as u8, (60.0 + 50.0 * y) as u8, 140]
                }
            } else {
                // Distances in picture heights: head and shoulders, centred.
                let dx = (x - 0.5) * w as f32 / h as f32;
                let head = dx * dx + (y - 0.42) * (y - 0.42) < 0.03;
                let body = dx * dx / 0.12 + (y - 1.05) * (y - 1.05) / 0.2 < 1.0;
                if head || body { [70, 60, 58] } else { [(180.0 - 60.0 * y) as u8, (120.0 - 30.0 * y) as u8, (90.0 + 40.0 * x) as u8] }
            };
            *p = [rgb[0], rgb[1], rgb[2], 255];
        }
    });
}

/// Test hook (`RUSTCORD_CALL_DEMO=preview`, offline only): a moment after the call opens two
/// messages arrive in its channel (the first two other people), for the new message previews.
pub(in crate::ui) fn demo_previews(ctx: &egui::Context, cx: &mut UiCx<'_>, ch: Id) {
    static START: OnceLock<Instant> = OnceLock::new();
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !demo_wants("preview") || DONE.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    if START.get_or_init(Instant::now).elapsed().as_secs_f32() < 0.5 {
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        return;
    }
    DONE.store(true, std::sync::atomic::Ordering::Relaxed);
    let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let me = cx.state.me.as_ref().map(|u| u.id);
    let mut others: Vec<_> = cx.state.users.values().filter(|u| Some(u.id) != me).cloned().collect();
    others.sort_by_key(|u| u.id);
    let talk = [("Has anyone seen the build that went red this morning? It only fails on Linux.", 0), ("", 1)];
    for (i, (text, attachments)) in talk.into_iter().enumerate() {
        let Some(author) = others.get(i).cloned() else { continue };
        let id = Id(((now_ms - 1_420_070_400_000) << 22) | (i as u64 + 1));
        let mut m = crate::model::Message { id, channel_id: ch, author, content: text.into(), ..Default::default() };
        m.attachments = (0..attachments).map(|_| crate::model::Attachment::default()).collect();
        cx.state.messages.entry(ch).or_default().msgs.push(m);
    }
}
