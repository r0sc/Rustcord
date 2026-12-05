# Rustcord architecture (for implementers)

Lightweight third-party desktop chat client in Rust. Talks to Discord's HTTP API and Gateway
directly as a **user** client. Not a port of the official client.

## Goals that constrain every module
- Window visible < 1 s; cached UI shown immediately, network connects in the background.
- < 150 MB RAM with a few servers open: downscale images at decode time, cap animation frames,
  evict textures, cap messages per channel (`state::MAX_MESSAGES_PER_CHANNEL`), 2 tokio workers.
  Where it goes (AMD iGPU, release, offline): ~80 MB private is the GL driver as soon as the
  context exists; each MB of texture costs ~2.7 MB private (hence the 12 MB texture budget and
  idle eviction in `ui/images.rs`); all of `AppState` is < 10 MB even for a large account.
- App sounds (`src/sounds.rs`) open a speaker stream only while a sound plays: one short thread per one-shot, one loop thread per ring, none when idle.
- egui repaints only on input/events (reactive). Never call `request_repaint()` every frame;
  animations use `request_repaint_after(next_frame_delay)`. A plain `request_repaint()` costs
  egui two passes, so wakes from other threads use `request_repaint_after(1 ms)`: a backend
  event (`EventSink::send`, a burst shares the pass) and a video frame (`FrameWriter::write`)
  each wake one pass; `RustcordApp::settle_after_events` adds one more pass only if the event
  pass moved a widget (hover, the chat's stick-to-bottom and area sizes use the previous pass's
  rects). UI code that must show a state change on the next pass without moving a widget
  requests its own repaint. Every wake from another thread names `ViewportId::ROOT`
  (`request_repaint_of`, `request_repaint_after_for`): a bare `request_repaint*` targets the
  viewport being run, which is an overlay window while one repaints (docs/OVERLAY_DESIGN.md §2).
- Windows first; cross-platform where it costs nothing (`#[cfg(windows)]` for Win32-only code
  with a no-op fallback).

## Hard rules
- **Token**: `auth::Token` only. Never log it, never format it into errors/toasts, never write
  it to disk except via `auth::save_token` (OS keyring). Only send it to `https://discord.com/api/*`
  and the gateway IDENTIFY/RESUME. Image/CDN requests use a separate HTTP client without auth.
- **Login secrets** (password, 2FA code, MFA/QR tickets): `auth::Secret` only (zeroized,
  redacted Debug); never logged, persisted or put into error text. Login calls go through
  `api::auth::AuthClient` (no `Authorization`, no `RateLimiter`, one request per user action,
  429 is reported, never retried). A captcha response is shown to the user inside the login card, or for a server join, a friend request, a new DM or a send in a
  card over the current screen (`src/captcha.rs`, `ui/guild_card/captcha.rs`, `backend/captcha_desk.rs`; Windows and macOS),
  and the request is sent again with the answer the *user* solved; elsewhere the attempt stops
  with a message. Never solve, bypass or automate one. Any
  token a login produces re-enters via `Command::Login`.
- **Normal user client behaviour**: no automation, no background sending, no mass actions.
  Every request is user-triggered, except the gateway heartbeat/identify/resume, read acks while
  a channel is viewed (setting `send_read_acks`), and an op 37 guild subscription (member list
  range 0-99 + typing) for the viewed guild channel, sent even when the member list is hidden.
  Quests: the page's fetch when it opens (at most every 10 min), and quest video progress
  (`POST /quests/{id}/video-progress`, at most one per 10 s) only while a quest video the user
  started plays in Rustcord's player (also in the background after its window closes, until it
  ends, the quest is done or the user stops it), capped by real play time. Never quest heartbeats, never an
  Electron user agent (docs/QUESTS_NOTES.md).
- **Rate limits**: respect REST buckets + global + 429 `retry_after`; gateway send limit
  (120 / 60 s, keep headroom); reconnect backoff with jitter; never hammer on errors (cap retries;
  4xx other than 429 are not retried).
- No new crates without asking the integrator (the user must approve anything > a few MB).
  Available: eframe/egui 0.37 (glow), tokio, reqwest 0.13 (native-tls, json, gzip),
  tokio-tungstenite 0.30 (native-tls), futures-util, serde, serde_json, toml 1.x, directories 6,
  flate2, base64 0.23, percent-encoding, image 0.25 (png, jpeg, gif, webp, ico), chrono 0.4
  (clock), rfd 0.18, keyring 4.2 (v1 API: `keyring::Entry`), windows-sys 0.61 (Win32 Foundation,
  UI_Shell, UI_WindowsAndMessaging, System_LibraryLoader – add more windows-sys *features* if
  needed, that's fine), rsa 0.10 + sha2 0.11 + getrandom 0.4 (`sys_rng`) for the QR login key,
  qrcodegen 1.8, zeroize 1.9. Voice (pinned, approved): davey 0.2.0, opus-rs 0.1.42, cpal 0.18.2,
  aes-gcm 0.10.3, chacha20poly1305 0.10.1, tokio `net`, nnnoiseless 0.5.2 (noise suppression, default features off). Video (pinned, approved): openh264 0.9.10,
  windows-capture 2.0.1, `windows` 0.62.2 (Media Foundation features). Media playback (pinned,
  approved, pure Rust): re_mp4 =0.5.1 (MP4/MOV demux), symphonia-core + symphonia-codec-aac
  =0.6.1 (AAC-LC; MPL-2.0, unmodified), symphonia-bundle-mp3 + symphonia-bundle-flac =0.6.1 (MP3 and FLAC
  audio attachments, `plugins/voice_messages/files.rs`), symphonia-format-ogg +
  symphonia-codec-vorbis =0.6.1 (Ogg Vorbis sound files, soundboard sounds and audio attachments: `sounds/file.rs`,
  `plugins/voice_messages/files.rs`). Emoji data (approved): emojis 0.9.1. Build-only: embed-resource 3 (Windows build-dependency, icon resource),
  resvg 0.49 (dev-dependency, `examples/export_icons.rs`). Linux / macOS (target-gated, approved):
  libc 0.2 (`cfg(unix)`: font mmap, `malloc_trim`, `/proc`, libproc), keyring-core 1.0 (`cfg(unix)`, the
  version keyring 4.2 builds anyway: `--clear-login` lists the call device keys), Linux ksni =0.3.7
  (`async-io` + `blocking`, never its `tokio` default), zbus 5.19 (`async-io` + `blocking-api`,
  the one keyring builds), winit 0.30.13 (`x11`, to force X11); macOS tray-icon =0.26.1,
  objc2-user-notifications 0.3.2, objc2 0.6, block2 0.6, objc2-foundation / objc2-app-kit 0.3.2.
  Updater (approved, already in the tree): ed25519-dalek 2.2, semver 1.0.
- These crate versions are newer than your training data. **Check real APIs in the downloaded
  sources** under `~/.cargo/registry/src/index.crates.io-*/`
  (e.g. `egui-0.37.0\src`, `reqwest-0.13.*`, `tokio-tungstenite-0.30.0`, `toml-1.*`) instead of
  guessing. egui notes: `docs/EGUI_0_37_NOTES.md`. Protocol notes: `docs/PROTOCOL_NOTES.md`,
  login protocol: `docs/AUTH_NOTES.md`.

## Building (path length)
In a deep folder the MSVC linker fails with `LNK1104` (260-character path limit); build with a
short target dir:

PowerShell:
```
$env:CARGO_TARGET_DIR = 'C:\rc-target'
cargo check
```
Bash:
```
export CARGO_TARGET_DIR='C:/rc-target'
cargo check
```
`cargo test <module>` for unit tests.

## Data flow
```
            Command (tokio mpsc)                     HTTP          discord.com/api/v9
 UI thread ─────────────────────► backend::run ──► api::ApiClient ───────────────►
 (eframe)                              │
 AppState  ◄────────────────────────── ├──► gateway::spawn ── WebSocket ── gateway.discord.gg
 ImageCache   BackendEvent (std mpsc   │
              + request_repaint_after) └──► cache::images::ImageLoader ── cdn/media.discordapp, static.klipy.com
```
- `state::AppState` is owned by the UI thread; it is pure data + logic (no I/O, no egui). Anything that touches
  a file or the keyring on READY (the account list) is done by the UI's READY branch, not by `apply_gateway`.
- `backend/` defines `Command`/`BackendEvent` (the only UI<->network contract); the chat, social and account request and event types live in `backend/{chat,social,account}.rs` and are re-exported from `backend`.
- `gateway/` normalizes wire payloads into `model::GatewayEvent`; READY guild shape differences,
  DM recipients, member list ops are handled there.
- `cache/` persists `cache::Snapshot` (JSON, one file per account: `snapshot-<user id>.json`; the single
  `snapshot.json` of before several accounts is read for the account it belongs to) and image bytes;
  `AppState::{from,to}_snapshot`. `cache/drafts.rs`: unsent composer text per channel, one file per account,
  `<cache>/drafts-<user id>.json` (the old `drafts.json` becomes the stored token's account's at the start, else the next READY's; text only,
  at most 100 drafts, written at most once a second and on exit). A switch saves the old account's drafts under
  its id and loads the other's, so one account's drafts never overwrite another's; a logout or removing the
  account deletes its file.
- Several accounts (up to five; `auth.rs`, `cache/accounts.rs`, `ui/login/accounts.rs`). The token is only ever in
  the OS credential store (service `Rustcord`): `user-token` is the signed-in account's (what an older Rustcord
  signs in from), `account-token-<user id>` is every saved account's own. `<config>/accounts.json` lists who is
  saved (id, name, avatar hash, the active mark, `signed_out`; never a token). A switch files the open account's
  token under its own entry when it is in the list or the list has room (it is then added; a login that was not
  remembered files nothing), and puts the other's under `user-token`. A logout or a
  rejected token deletes only the signed-in account's entries (`user-token` only when its token is that
  account's: a login that was not remembered leaves another account's there); a logout also takes the account
  off the list, a rejected token keeps it listed as signed out (a click opens "Sign in to <name>"). Add account
  opens the login screen over the open account (Back returns); only a successful new login ends its session.
  The open account's token is filed (`Command::Remember`) before that login screen opens, in the backend's
  order, so the sign-in cannot take `user-token` first. A switch (`Command::Switch`) and a removal
  (`Command::Forget`) run in the backend (`backend/switcher.rs`): the keyring and the snapshot are read off the UI
  thread, the old gateway is closed before `Switched` is sent, the state changes when it arrives, and the old
  session's events and a rejected token of another session than the open one (`AuthFailed` carries the user id)
  are dropped meanwhile. A removal keeps the account listed when the credential store refuses the delete. A
  logout of another account than the open session's (a stale one) only deletes that account's entries, and a
  rejected token is not sent to Discord's logout. A login without "Stay signed in" leaves `user-token` as it was:
  both Rustcord builds start as the last remembered account at the next start (chosen, like Discord's switcher).
  The call device key of an account stays after a removal for a later sign-in of the same account; only a purge
  deletes it. A READY merges the account's own drafts file into the typing on screen (`drafts::adopt`).
- `ui/` renders through `UiCx` (borrows of state, view state, image cache, theme, settings,
  command sender, local profile `overrides`).
- Login (`ui/login.rs`, tabs QR code / Email / Token; progress via `BackendEvent::LoginStep`):
  - `api/auth.rs`: `AuthClient`, unauthenticated calls to discord.com (`/experiments`
    fingerprint, `/auth/login`, `/auth/mfa/*`, `/users/@me/remote-auth/login`) and the error
    classifier (captcha, 2FA codes, 429 …).
  - `gateway/remote_auth.rs`: QR login over `wss://remote-auth-gateway.discord.gg/?v=2`
    (RSA-OAEP key per code, heartbeat, close codes); the ticket exchange is the backend's
    (`Command::QrExchange`), so a captcha there can be answered like the others.
  - `captcha.rs`: hCaptcha in a wry webview that is a child of the main window, laid over the
    login card's slot once per pass (`Inline::sync`, `docs/AUTH_NOTES.md` section 0). The backend parks the refused request
    (`LoginStep::Captcha`) and resends it with the token (`Command::Captcha`).
  - `backend::run` keeps the login state (shared auth client, 2FA ticket, QR task) and feeds every
    resulting token into `Command::Login` (validate, keyring, gateway). It also holds Discord's
    device cookies, which survive a logout; Logout closes the gateway, then ends the token at
    Discord (`POST /auth/logout`, bounded, errors ignored).
- Self-updater (`src/update/`, `docs/UPDATER_DESIGN.md`): one task on the same runtime with its
  own reqwest client (no token, no Discord headers, `Rustcord/<version>` user agent) that only
  talks to github.com. UI → updater: `update::sync_ui` (hidden / busy / interacted, every
  `logic` pass) and the button fns, as events over an mpsc channel; updater → UI:
  `update::status()` (a `Status` behind a mutex, read once per pass via `ui::update::status`)
  and `request_repaint_after(1 ms)` when it changes. `machine.rs` decides without I/O, `feed.rs`
  fetches and verifies (signature before parsing), `store.rs` keeps `<cache>/update/state.toml`,
  `platform.rs` installs (Windows setup `--update`, Linux `install.sh --update` or pkexec,
  macOS bundle swap). `update::start` runs before the first frame without network.

## Module ownership (one implementer per row; don't edit other rows' files)
| Owner | Files |
|---|---|
| api | `src/api/*`, body of `backend::run` (+ private helpers in `backend/mod.rs`, its unit tests in `backend/tests.rs`; the `handle_chat`, `handle_social`, `handle_account` and `handle_community` bodies in `backend/{chat,social,account,community}.rs`; `backend/account/ops.rs`: `AccountCommand::op` and `mfa_retry`) |
| gateway | `src/gateway/*` (add `payloads.rs`, `inflate.rs`, ... as needed; `presence.rs`: the op 3 payload, Spotify pacing, READY's connected accounts; `normalize/list.rs`: member list ops) |
| state | `src/state.rs` (+ `state/perms.rs`: the permission maths) |
| cache | `src/cache/*` (`cache/accounts.rs`: the accounts signed in on this device, `accounts.json`, never a token), `src/ui/images.rs` |
| theme+notify | `src/theme/*` (`theme/os.rs`: the OS light / dark mode for Sync with computer), `src/notify.rs` (+ `notify/badge.rs`: the unread count on the taskbar button, Dock tile or launcher entry) |
| ui-shell | `src/ui/mod.rs`, `login.rs`, `login/accounts.rs` (switch, add account, remove, logout, the saved-accounts list beside or under the sign-in card), `members.rs` (+ `members/thread.rs`: a thread's own list, offline demo only until the gateway list exists; `members/cards.rs`: the Activity cards of friends above the server list), `chrome.rs` (frameless window: title bar buttons, drag, edge resize), `motion.rs` (DESIGN §7 tokens and helpers), `streamer_bar.rs` (the Streamer mode bar under the title bar), `regions.rs` (F6 / Shift+F6 between server list, channels, chat, members and search), `dialogs.rs` (the shared dialog helpers, re-exported as `ui::dialog`, `dialog_text`, `dialog_buttons`, ...), `tests.rs` (`ui/mod.rs`'s unit tests), `slide.rs` (the arrival slide helpers), `pick.rs` (the member, role and channel lists of select menus and popup forms), `game_invite.rs` (Send invite after a game's Ask to Join answer, `docs/RPC_DESIGN.md`), `focus_ring.rs` (the text field focus ring), `demo_modal.rs` (the `RUSTCORD_OPEN=modal:<name>` demo dialogs), `backdrop.rs` (the blurred modal backdrop capture), `layer.rs` (the settings layer, its nav and page helpers, re-exported from `ui/mod.rs`; glass panes in the Rustcord design), `design_pick.rs` (the first-start design chooser; its cards are `user_settings/design.rs`, which also holds Appearance's Rustcord rows) |
| cosmetics | `src/ui/cosmetics.rs` (shared renderers; `cosmetics/name_fonts.rs`: the display-name fonts, fetched at runtime and cached, never bundled), `src/api/{cosmetics,collectibles}.rs`, `src/ui/user_settings/{cosmetics,connections}.rs`, `src/theme/gradient.rs`: see `docs/COSMETICS_NOTES.md` |
| ui-messages | `src/ui/messages.rs` (+ `messages/{header,keys,media,media/{audio,filter,mosaic,spoiler,textfile},menu,menu/{reactions,targets},rows,runs,gate,automod,linked}.rs`: keyboard mode, row kinds, audio and text file cards, grids, spoilers, the media filter's covers, the View reactions dialog, image and link right-click entries, the age / spoiler channel gate, AutoMod cards and notices, the linked-role tag, command runs under the list; `messages/edit_mentions.rs`: names for mentions in the edit box; `messages/media/super_react.rs`: Super Reaction pills; `messages/{components,app_reply,follow}.rs`: app buttons and select menus, the "is thinking" and "Only you can see this" lines, Follow for announcement channels; `messages/media/gif_star.rs`: the star on a hovered GIF; `messages/tests.rs`: the view's unit tests; `messages/components/v2.rs`: Components V2 layouts; `messages/media/apps.rs`: the apps button on a picture; `messages/header/safety.rs`: the safety banner in a DM from a stranger; `messages/menu/apps.rs`: Apps in a message's menu; `messages/compact.rs`: the compact message row), `composer.rs` (+ `composer/{handoff,keys,text_menu,tools,typing,tray}.rs`; `composer/commands.rs`: the slash command picker and the picked-command chip; `composer/style.rs`: markdown styled while typing; `composer/options.rs`: a picked command's option fields; `composer/builtin.rs`: built-in slash commands such as /shrug, /me, /nick, /kick; `composer/launcher.rs`: the Apps launcher beside GIF; `composer/sticker.rs`: the Stickers button), `polls.rs`, `forward.rs`, `search.rs` (+ `search/recent.rs`: recent searches; `search/{filters,suggest}.rs`: `from:`, `in:`, `has:` ... typed in the box, their chips and suggestions) |
| sounds | `src/sounds.rs` (gates, cues, player threads), `src/sounds/synth.rs` (recipes), `src/ui/user_settings/sounds.rs`; hooks in `ui/mod.rs` (`sound_cues`, the ping in `drain_events`) |
| navigation | `src/spaces.rs`, `src/ui/spaces.rs`, `src/ui/sidebar/spaces.rs` (Spaces, see the test hooks below), `src/ui/switcher.rs` (quick switcher, navigation keys; called from `user_settings/app.rs` `global_keys`; + `switcher/actions.rs`: the `>` command palette, one `Action` variant and its lines per command), `src/ui/history.rs` (Back and Forward: keys, mouse buttons 4 and 5, the title bar arrows; + `history/keys.rs`: the jump keys such as Ctrl+Alt+A and Ctrl+Shift+Alt+Up), helpers in `sidebar.rs` / `server_menu.rs` |
| alerts | `src/alerts.rs`, `src/ui/user_settings/alerts.rs`, the Keywords tab in `ui/inbox.rs`; hooks: `ui/mod.rs` `drain_events`, `messages.rs` `for_me`, tray items in `notify.rs` |
| markdown | `src/ui/markdown.rs`, `src/ui/markdown/parse.rs` (+ `parse/tests.rs`: its unit tests), `src/ui/markdown/highlight.rs` (code block colours), `src/ui/markdown/emoji_card.rs` (a clicked custom emoji's popout), `src/ui/markdown/oneline.rs` (the channel header's one-line topic), `src/ui/markdown/link_guard.rs` (the question before a masked link or an app's link button opens; trusted domains) |
| phase2-profile | `src/overrides.rs` (local banner/avatar and local cosmetics: client-only, never uploaded) |
| social / server / settings UI | `src/ui/{sidebar,friends,inbox,profile,profile_modal,threads,forum,server_menu,server_settings,user_settings}.rs`, `src/ui/{sidebar,server_menu,server_settings,threads,user_settings}/*`, `ui/friends/menu.rs` (the user and DM menu items), `ui/friends/invite_link.rs` (a group DM's invite links), `ui/inbox/for_you.rs` (Inbox For you), `ui/user_settings/status/accounts.rs` (Switch accounts in the account popout), `ui/sidebar/channels/{pinned,names}.rs` (Pin to top, Hide names in a voice channel), `ui/server_settings/community.rs` (+ `api/community/enable.rs`, `backend/community/enable.rs`: enable, edit and disable Community), `ui/server_menu/linked_roles.rs` (Linked roles for members; `api/community/{linked,group_invite}.rs` + `backend/community/{linked,group_invite}.rs`: their requests), `ui/discover.rs` (the Discover window under Add a server: browse, search, preview, Join; + `api/community/discover.rs`, `backend/community/discover.rs`), `ui/server_settings/discovery.rs` (Server settings > Discovery: requirements, listing, cover; + `api/community/discovery.rs`, `backend/community/discovery.rs`): split in `docs/SOCIAL_UI_DESIGN.md` |
| profile | `src/ui/guild_card.rs` (server tag card: join / apply on click; `guild_card/invite.rs`: invite cards under messages and the invite link popup; `guild_card/applicant.rs`: Check status and Withdraw on the card; `src/ui/onboarding.rs`, `onboarding/guide.rs`: the join questions, Channels & roles, Browse channels, Server guide; `onboarding/welcome.rs`: the Welcome screen on join), badge popover and `tag_button` in `cosmetics.rs`, server marks (`icons::guild_mark`): see `docs/GUILD_CARD_NOTES.md` |
| integrator | `src/model/*` (`mod.rs` Id, ReadyData, GatewayEvent; `perm.rs`, `user.rs`, `guild.rs`, `channel.rs`, `message.rs`), the enums and structs in `src/backend/*` (`Command` in `mod.rs`; chat, social and account requests and events in their own files), `src/main.rs`, `src/config.rs`, `src/auth.rs`, `Cargo.toml` |
| voice | `src/voice/*`, split per file in `docs/VOICE_DESIGN.md` (audio) and `docs/VIDEO_DESIGN.md` (video, Go Live; `voice/soundboard.rs`: sounds others play, fetched from the CDN and mixed through `voice/audio/oneshot.rs`); the call UI `src/ui/{call,dm_call}.rs` (+ `call/menus.rs`: device, input mode and volume menus shared by the call bar and the voice panel; `call/preview.rs`: the camera preview dialog and Test video; `call/soundboard.rs`: the soundboard picker; `call/demo.rs`: the `RUSTCORD_CALL_DEMO` hooks; `call/previews.rs`: new messages in the call view's corner; `voice/levels.rs`: per-person and stream volume and mute, `ui/sidebar/{levels,verify}.rs`: their menu rows and the verification code dialog; `call/tile.rs`: a participant's tile and name pill; `call/pip.rs`: the small movable video while the call view is closed (my own stream, with Settings and Stop streaming on hover, while I stream); `call/popout.rs`: Pop out, the call view in a second native window with Stay on top and Full screen, and the card, chat column and Pop in it leaves in the main window (`RUSTCORD_CALL_DEMO=popout|popout-embedded`; runs at the start of the root pass, `call::popout_view`); `call/zoom.rs`: zoom and pan on a watched stream; `voice/video/thumb.rs` + `voice/video/capture/grab.rs`: the Go Live picker's local thumbnails; `call/{status,viewers,activity}.rs`: the channel status chip and editor, who watches a stream, running Activities; `voice/details.rs` + `ui/sidebar/panel/details.rs`: the Voice connected popout; `state/calls/info.rs` + `gateway/normalize/voice_info.rs`: voice channel status, start time, stream viewers and Activities; `call/head.rs`: the call view's header with its chips and menu; `call/hang.rs`: my hang status chip and picker; `voice/video/codec/mf.rs` + `mf/dxva.rs`: H.264 through Media Foundation transforms, hardware first, GPU decoding through Windows' own decoder on a Direct3D 11 device, the openh264 path the fallback, see `docs/VIDEO_DESIGN.md` Hardware path) |
| chat essentials | `src/api/chat.rs`, `src/api/upload.rs`, `src/state/chat.rs` (+ `state/chat/components.rs`: component clicks, dismissed replies only I see, Follow results; `state/chat/stickers.rs` + `model/sticker.rs` + `ui/pickers/stickers.rs`: the sticker picker, its packs and Nitro gate), `src/emoji.rs`, gateway typing/presence/op 3/op 8: split in `docs/CHAT_ESSENTIALS_DESIGN.md` |
| social | `src/api/social.rs`, `src/state/social.rs` (+ `state/social/notices.rs`, `model/notice.rs`, `gateway/normalize/notice.rs`: Inbox For you items), gateway thread/recipient/note dispatches: split in `docs/SOCIAL_DESIGN.md` |
| account & server | `src/api/account.rs`, `src/api/settings_proto.rs`, `src/api/guild_admin.rs` (+ `guild_admin/{automod,requests}.rs`: AutoMod rules, join applications; their pages `ui/server_settings/automod.rs`, `ui/server_settings/members/applications.rs`), `src/state/account.rs` (+ `state/account/templates.rs` + `model/template.rs` + `api/guild_admin/templates.rs` + `ui/server_menu/templates.rs`: Add a server > Start from a template), frequent emoji and favourite GIFs (`api/settings_proto/frecency.rs`, settings-proto type 2; `ui/pickers/sync.rs`; favourite emoji, field 5), Add emoji in the emoji picker (`ui/pickers/add.rs`), gateway settings-proto/ban dispatches: split in `docs/ACCOUNT_SERVER_DESIGN.md` Verification gates: `model/gate.rs` (what a server's level still needs of me, who is exempt), `ui/composer/gate.rs` (the notice with its countdown, the email banner), `api/account/verify.rs` (`POST /auth/verify/resend`, one request per click). The welcome screen of a join answer: `state/account/joined.rs` (`AccountEvent::Joined`) |
| apps | `src/api/apps/commands.rs` (the application command index), `src/model/modal.rs` + `src/state/chat/components/modal.rs` + `src/ui/app_modal.rs` (an app's popup form: parse, state and submit, the form), `src/api/apps/install.rs` + `src/backend/app_info.rs` + `src/ui/profile/app.rs` (a bot's Add app and Data access: `GET /applications/public`, once per bot), `src/ui/messages/chip.rs` (the APP tag and its check), `src/api/apps/authorize.rs` + `src/ui/app_authorize.rs` (Add app's authorize screen: one preview GET, one POST on Authorize), `src/state/chat/commands.rs` (index cache per server / DM / my apps, the picked command per channel), `src/api/apps/permissions.rs` + `src/backend/community/command_perms.rs` + `src/ui/server_settings/integrations/permissions.rs` (an app's and its commands' permissions in a server), `src/api/apps/directory.rs` + `src/backend/directory.rs` + `src/ui/server_menu/app_directory.rs` (+ `app_directory/fixture.rs`: the offline answers) (the App directory: collections, categories, search, an app's page; one request per click; a directory link in chat opens it) |
| events | scheduled events: `src/model/event.rs`, `src/gateway/normalize/events.rs`, `src/state/events.rs`, `src/api/community/events.rs`, `src/backend/community/events.rs`, `src/ui/sidebar/channels/events.rs` (+ `events/editor.rs`: create and edit) |
| stages | `src/gateway/normalize/stage.rs`, `src/state/voice.rs` (voice states, stage instances, `join_block` / `can_speak` / `can_video` / `can_use_vad`), `src/api/community/stage.rs`, `src/backend/community/stage.rs`, `src/ui/call/stage_page.rs`, `src/ui/server_menu/stage.rs` (Invite to speak, Move to audience in a member's menu) |
| activities | `src/activity/*` (game detection thread, detectable-games table, my game in op 3, app icons; `activity/hang.rs`: my hang status, sent in op 3 only on my pick and cleared with my own Leave, and others' read from type 6 activities, live-only), `src/now_playing/spotify.rs` + `src/backend/spotify.rs` (my Spotify track as my activity while the connection shows it, Listen along, SpotifyControls' player poll and controls in `now_playing/spotify/player.rs`; the token only in memory), `src/api/apps.rs`, `src/ui/user_settings/games.rs`; activity art and cards in `ui/members.rs` (`art_slot`) and `ui/profile.rs` (`activity_section`) |
| quests | `src/quests.rs`, `src/api/quests.rs`, `src/gateway/quests.rs`, `src/ui/quests.rs`; the Quests row in `ui/sidebar.rs`: see `docs/QUESTS_NOTES.md` |
| media | `src/media/*` (player worker, Range reads, MP4/H.264/AAC, shared speaker output), `src/ui/viewer.rs` (inline video and gifv, the lightbox `Modal::Media`): see `docs/MEDIA_DESIGN.md` |
| plugins | `src/plugins/*` (registry + plugins.toml, one module per area), `src/ui/user_settings/plugins.rs`; one-line hooks elsewhere guarded by `plugins::enabled`: see `docs/PLUGINS_NOTES.md`. `plugins/idle.rs` is core (no plugin switch; its times can be Never): auto idle and the push timeout (Windows and macOS), the two times in `<config>/auto-idle` |
| overlay | `src/ui/overlay/*`, `src/ui/user_settings/overlay.rs`: see `docs/OVERLAY_DESIGN.md` |
| updater | `src/update/*` (engine; `state.rs` is the UI contract), `src/ui/update.rs` (screen, title-bar button, demo) and the Updates rows in `ui/user_settings/app.rs`; packaging: `rustcord-setup --update`, `install.sh --update`, `scripts/make-update-manifest.py`, release.yml: see `docs/UPDATER_DESIGN.md` |

Assets & build: `assets/logo.svg` / `logo-small.svg` → `examples/export_icons.rs` (resvg) →
`assets/icons/*.png` + `assets/rustcord.ico`, and the flat one-colour `assets/logo-mono.svg` →
`assets/rustcord-tray.ico`. `build.rs` (embed-resource, `assets/rustcord.rc`) embeds them as
icon id 1 (exe, window and balloon icon) and id 2 (notification-area icon, loaded by `notify.rs`
at the small-icon size, falling back to id 1). The in-app mark (home button, title bars) is
painted by `ui/sidebar.rs` `logo_mark` from the same geometry. The packages use the same
PNGs: Linux hicolor icons 16-512, the macOS `.icns` from 16-1024 (`iconutil` in
`scripts/build-macos.sh`) and `icons/rustcord-tray-36.png` (logo-mono in black: the macOS menu
bar template image). Package metadata: `assets/linux/rustcord.desktop`, `assets/macos/Info.plist`
(`@VERSION@` is replaced with Cargo.toml's version).

Shared-contract items (pub signatures in stubs, `model/`, `backend/` enums, `UiCx`,
`ViewState`, `Snapshot`, `Theme` fields) must not be renamed or removed. You may add private
helpers, new private modules inside your folder, extra pub helper fns, and `impl` blocks. If a
contract change is unavoidable, make the smallest additive change and report it.

## Visual direction
Binding spec: `docs/DESIGN.md` (palette, derived tokens in `theme/tokens.rs`, type roles and
radius tiers on `ui::messages::Pal`, shared components next to `messages::icon_button`).
Original look, not a copy of Discord: near-black panes and floating rounded layers, one purple only for what is
yours and the main action, and the speech corner on the selected server and in the logo
(`theme::Theme::nightshade`). Layout and interaction follow Discord's web client as of its
2025 refresh (title bar, 40 px squircle server icons whose colours change on hover/selection,
channel-list card, floating user panel; `ui/sidebar.rs`, `docs/FEATURES_NOTES.md` Part 4), with
Rustcord's own logo (home button) and theme colors. Never use Discord's logo, wordmark, or blurple as a brand color, and never
the word "Discord" in the app name/title/icon (it may appear in explanatory text such as the
login hint and README).

## Test hooks
- `RUSTCORD_HOME=<dir>`: config+cache under that dir.
- `RUSTCORD_OFFLINE=1`: no keyring, no network; shows cached UI.
- `RUSTCORD_OPEN=server-settings:safety` (also `:overview`, `:roles`, ...): opens that Server
  Settings page. Offline, Overview and Safety show a sample `GuildConfig` built from the open
  guild (`overview::demo_config`) instead of the REST read (`server_settings::fetch_config`).
- `RUSTCORD_THREAD_DEMO=edit` (offline only): opens Edit thread / Edit post once for the first
  thread the sidebar draws.
- `RUSTCORD_TRACE_STARTUP=<file>`: startup timings.
- `RUSTCORD_CAPTCHA_DEMO=1|auto|open` (with `RUSTCORD_LOGIN_TAB=email`): a password login gets a
  demo captcha (hCaptcha's test sitekey) instead of a request to Discord; `auto` signs in once by
  itself, `open` also shows the open-challenge layout. The webview is a native child window, so
  `RUSTCORD_SCREENSHOT` (egui's own frame) shows its slot empty: capture the window from the OS.
- `RUSTCORD_MEMSTATS=<file>`: appends process counters (working set, private, process heap) at
  startup steps, then 15 s after start (and every minute) capacity-based heap estimates of the big
  `AppState` structures, texture and font-atlas bytes (`ui::images::mem_hooks`).
  `RUSTCORD_MEMTEST=presences:<n>,members:<n>,textures:<MB>[@<side>]` adds what an offline
  snapshot can't carry: presences for `n` cached users, a member list of `n` for the open guild,
  never-drawn textures (`AppState::apply_memtest`).
- `RUSTCORD_SCREENSHOT=<file.png>`: save a screenshot after ~30 frames and exit (the window counts
  as focused, so text focus, completion popups and read acks do not depend on the desktop);
  `RUSTCORD_SCREENSHOT_FRAME=<n>` takes it at frame n instead (e.g. 300 to wait for a QR code).
  Screenshot runs skip the single-instance check and the tray icon (closing then quits).
- `RUSTCORD_RECORD=<dir>` (a screenshot run too, with the same demo hooks): saves every frame from `RUSTCORD_RECORD_FROM` (30) for `RUSTCORD_RECORD_FRAMES` (90) as `<dir>/f00000.jpg` ... and exits. App time is virtual: exactly 1/`RUSTCORD_RECORD_FPS` (30) per frame (egui's `time`, and `config::clock_now()` where the SpotifyControls clips read the clock), so a clip plays at real speed whatever a frame costs; `RUSTCORD_MOTION_SCALE` still applies.
- Desktop (`notify.rs`, `user_settings/app.rs` `logic`): one Rustcord per data dir (a named
  mutex + the tray window, both named after a hash of the config dir, so runs with their own
  `RUSTCORD_HOME` never meet the user's; Linux / macOS: a Unix socket of that name in
  `XDG_RUNTIME_DIR` or the temp dir); `--minimized` starts hidden in the tray, `--quit` asks
  the running one to quit and waits, `--clear-login` removes the saved login and exits (on Windows only the accounts the list names; the uninstaller's `--purge` also removes tokens the list does not name and the call device keys).
  Autostart (`autostart.rs`: HKCU Run, `~/.config/autostart/rustcord.desktop`, a LaunchAgent)
  is switched on once per data dir for an installed copy only: never in debug builds, never with
  any `RUSTCORD_*` variable set, never over an existing entry. Linux runs on X11 (XWayland)
  whenever `DISPLAY` is set; without a tray host closing quits. `RUSTCORD_NAV_DEMO=no-tray`
  shows the Linux settings page as without a tray host.
- Installer (`src/bin/rustcord-setup`, flags in its main.rs): `RUSTCORD_SETUP_TEST=1` switches to
  the test identity "RustcordSetupTest" (own folder, Run value, shortcuts, Apps entry; use it
  with `--silent --dir <scratch>` and uninstall with `--uninstall --silent`);
  `RUSTCORD_SCREENSHOT=<png>` + `RUSTCORD_SETUP_SCREEN=install|progress|done|error|uninstall|removed`
  renders a screen without installing.
- Linux tarball installer (`scripts/linux/install.sh`): `RUSTCORD_SETUP_TEST=1` +
  `RUSTCORD_SETUP_PREFIX=<scratch>` installs everything under `<scratch>` instead of `$HOME`
  (`--quit` gets its own `RUSTCORD_HOME`, `--purge` skips the keyring); `--uninstall --purge`
  must leave `<scratch>` gone. Packaging: `scripts/build-linux.sh`, `scripts/build-macos.sh`,
  CI `.github/workflows/release.yml` (manual or `v*` tags only).
- Updater (`src/update`, `docs/UPDATER_DESIGN.md`): off in debug builds and whenever a
  `RUSTCORD_*` variable other than `RUSTCORD_HOME` is set (`RUSTCORD_HOME` alone: notice only).
  Test mode, only together: `RUSTCORD_UPDATE_FEED=<http(s)://127.0.0.1|[::1]|localhost[:port]/…/latest.json>`
  (signature at `<url>.sig`, packages next to it; no user info, query or fragment),
  `RUSTCORD_UPDATE_PUBKEY=<base64 of the 32-byte Ed25519 key>`, `RUSTCORD_UPDATE_FROM=<X.Y.Z>`
  (pretend to be that version; not passed on to the restarted copy), plus `RUSTCORD_HOME`,
  `RUSTCORD_SETUP_TEST`, `RUSTCORD_SETUP_PREFIX`, `RUSTCORD_OFFLINE` (an end-to-end run must
  not read the saved login or reach Discord), `RUSTCORD_TRACE_STARTUP` and the screenshot hooks
  (`RUSTCORD_SCREENSHOT`, `_FRAME`, `RUSTCORD_WINDOW_SIZE`) (Test mode also accepts the setup's
  "RustcordSetupTest" Apps entry on Windows, and with `RUSTCORD_SETUP_TEST=1` the tarball install
  under `$RUSTCORD_SETUP_PREFIX/.local/bin/rustcord` on Linux). State and downloads:
  `<cache>/update/` (`state.toml`, the staged package). `--after-update` (set by the updater):
  wait up to 30 s for the old copy's instance lock instead of handing off to it, then delete its
  leftovers (`rustcord.exe.old`, macOS `.Rustcord-old-*`). Windows and Linux start the new
  version after the event loop ended (`update::relaunch` in main.rs; Linux `exec`s, so a systemd
  unit keeps the PID), only when the updater asked for the quit, never during a call.
- `RUSTCORD_UPDATE_DEMO=checking|uptodate|available|ready|download|install|restart|error|deb|manual`
  (`ui/update.rs`): a fake updater state for screenshots, no network: the update screen
  (download, install, restart, error, deb, manual), the title-bar button (available, ready),
  the Updates rows with `RUSTCORD_OPEN=settings:windows` (checking, uptodate).
- `RUSTCORD_LOGIN_TAB=qr|email|token|mfa`: start on the login screen with that tab, ignoring
  any stored token (`mfa` = the 2FA form with all methods, no network). Use with an empty
  `RUSTCORD_HOME`; `qr` connects to the remote-auth gateway (never scan such a code in tests).
- `RUSTCORD_WINDOW_SIZE=<w>x<h>`: resize the window on the first frame.
- `RUSTCORD_OPEN=settings|profile`: open the settings page / my account popout (profile card
  with the status picker, opening above the user panel) at startup. `RUSTCORD_OPEN=channel:<id>`
  opens that channel (`inbox:saved` the Inbox on its Saved tab, `tab:<id>` adds a background tab and `split:<id>` opens that channel in the split pane (after `channel:<id>`), `drop` shows the drag-to-split preview as if a tab were held over it, `modal:remind` the Remind dialog for the open channel's newest message; a DM id shows the DM list; a group DM its member list), `members` fills a
  demo member list for the open guild (all cached users, so server settings show role counts: two
  in a group of the first hoisted role,
  mixed presence, also stored as presences, with a custom status, a game with rich presence and
  art, music and a phone; offline has none; `members::demo_activity`; `friends` likewise shows
  one friend per activity type when the snapshot has enough users), `status:<online|idle|dnd|invisible>` sets my status with a sample custom status (`RUSTCORD_DEMO_CUSTOM_STATUS=<text>` instead: that text),
  `toast` shows a sample error toast, `muted` / `deafened` switch the user panel's microphone /
  headphones off, `voice:<channel id>` shows me connected (and speaking) in that voice channel
  without joining anything (voice panel, green channel bar, me listed under it), `call:<dm id>` a call
going on in that DM / group DM (its other members in it, the second muted, the third deafened:
call area above the chat, green handset in the DM list; with `voice:<dm id>` the call stage there),
`ring:<dm id>` the same call ringing me (incoming-call popup), `outgoing:<dm id>` the call I just
started there (I'm connected, the DM open, its other members rung: dimmed, pulsing tiles; ui/dm_call.rs `demo`). A comma list combines them in
  order, e.g. `channel:<group dm id>,toast`. Social / server / settings surfaces (no request is
  sent by the hook; an opened view sends its one fetch, answered "Not connected" offline):
  `settings:<page>`, `settings-search:<text>` (the settings sidebar search filled in), `server-settings[:<page>|role-<id>|channel-<id>]`, `server-menu`,
  `friends`, `inbox`, `threads`, `thread:<id>`, `card:<user id>`, `modal:<name>` (`modal:forward` = Forward on the newest message of the open channel, `modal:create-poll`), `confirm`, `mfa` (a kick waiting for its 2FA code: the "Confirm it's you" prompt, `user_settings/account/security.rs` `mfa_dialog`, drawn over any screen), `partial:<group dm id>` (a group call I'm in with one member, one rung and the rest not in it: their Ring buttons); see
  `docs/SOCIAL_UI_DESIGN.md`. `modal:app` (an app's popup form; `modal:app-more` adds selects and a check box, `modal:app-tried` shows it after a Submit on the empty form, `modal:app-files` has file fields), `modal:invite` (a game's Send invite prompt, needs another person in the fixture), `modal:apply` / `modal:apply-rules`: the join form for the open
  server with sample questions / its rules only (no fetch).
- `RUSTCORD_PLUGINS=all|<Name>,<Name>`: switches those plugins on for this run (`plugins::apply_env`),
  without writing plugins.toml; `RUSTCORD_OPEN=settings:plugins` opens their page,
  `RUSTCORD_PLUGIN_SEARCH=<text>` fills in its search.
- `RUSTCORD_POINTER=<x>x<y>`: keep the pointer at that point (logical px) for hover states and
  tooltips in screenshots; with `RUSTCORD_CLICK=left|right|middle` it also clicks there once (frames
  10-11), e.g. to open a context menu. `RUSTCORD_POINTER_AT=<frame>:<x>x<y>` moves it there from
  that frame on (a hover that starts after a card opened, as from the member list). While either
  is set, the real mouse is ignored.
- `RUSTCORD_MSG_DEMO=<comma list>` (ui/messages.rs; `online` hides the composer's Offline chip): message-view states offline mode can't
  reach, on the newest message of the open channel: `hover` (hover toolbar), `reply` (composer
  reply bar), `edit` (inline edit), `picker` (reaction picker), `delete` (confirmation), `menu`
  (its "…" context menu), plus `failed` (a failed send with Retry/Dismiss), `start` (the
  history-start row), `new` (NEW divider above the 3 newest messages; offline runs usually show
  the snapshot's own read state anyway), `older` (scrolled up: "Jump to present" bar),
  `emoji` (the composer's emoji picker), `pins` (pinned-messages popout listing a few cached
  messages), `search` / `indexing` (search results panel with cached hits for "rust" / its
  "still indexing" state) and `detached` (the older half shown as a jump window with the
  target flashed), `forward` (ui/forward.rs: a forward of the message in the middle of the loaded
  history, with its origin link), `poll` (ui/polls.rs: three polls at the end of the open channel,
  a vote view, a multiple choice I voted in, a closed one, and the type 46 result message of that one), `poll-voters` (with `poll`: the voters popover
  open on "Polls" of the second poll, filled from the cached users). Message rows (ui/messages/rows.rs, appended after the cached history): `command` (app replies with the
  command line, a context command, a forwarded one), `call` (kind 3 messages: ended, missed, ongoing), `thread` (a thread starter and its card), `blocked` (a blocked author's
  messages folded into one row with Show), `webhook` (webhook posts that keep their own name and never merge), `crosspost` (a followed announcement, one whose source is gone), `mosaic` (2 to 5
  pictures, a picture with a video, one post of three embeds), `spoilerlink` (a link inside a spoiler keeps its preview covered), `kbd` (keyboard mode on the second newest
  message; with `RUSTCORD_NAV_DEMO=press:<key>`), `reactions` (messages/menu/reactions.rs: the View reactions dialog on the first message with reactions, the channel's authors as the people). Composer (ui/composer.rs): `attach` (tray with sample files and an error),
  `upload` (an upload in flight), `typing` (two people typing), `gif` (GIF tab with placeholder
  category tiles; its Trending tile lists placeholder results), `ac` / `ac-channel` / `ac-emoji` (`@` / `#` / `:` autocomplete open), `ac-game` (`@fa` with two made-up games in the games list: the `@` game rows), `cooldown`
  (send cooldown), `drop` (drag-and-drop overlay). Media (ui/viewer.rs `demo`, files seeded into
  the fixture's disk cache by `python tests/fixtures/make_fixture.py media`): `media` adds the
  fixture media to the open channel (demo.png and demo.gif at the top of the loaded history, a
  gifv embed with a WebM upload showing the can't-play card, demo.mp4 at the bottom), `viewer` /
  `viewer-zoom` open the lightbox on demo.png fitted / at 1:1, `viewer-video` on demo.mp4 paused
  at 1.0 s, `player` pauses the inline demo.mp4 at 1.0 s, `play` plays it muted (frames arrive from the
  worker: use `RUSTCORD_SCREENSHOT_FRAME=90`; `RUSTCORD_POINTER` over a gifv plays it), `loop`
  makes the `play` / `player` / `viewer-video` demo.mp4 loop (CPU measurements). None of
  them sends a request.
- `RUSTCORD_FRAME_STATS=1` (ui/frame_stats.rs): every 2 s one stderr line (release builds have no
  console: redirect stderr, e.g. `Start-Process -RedirectStandardError f.txt`): frames drawn,
  `frame` = eframe's time per frame (our passes + egui + tessellation + GL paint, not the vsync
  wait) mean and p95, `app` = our `logic` + `ui`, `tess` = one tessellation of the current shapes
  with their counts, `rest` = frame - app - tess (egui's end of pass, GL upload and draw), then
  the sections in ms per frame (`xN`: calls per frame): logic, title, rail, channels, page
  (Friends, call or chat column) with `+header`, `+members`, `+chat`, `+composer`, `+markdown`,
  `+player`, `+gifv` inside it (`+` = inside another section), user panel, popups (popouts,
  modals, the lightbox), end (toasts, image cache, hooks); `unscoped` = app - top-level sections.
  `RUSTCORD_FRAME_STATS=continuous` also repaints every frame (the cost of a full repaint).
  Off, each timer is one cached check.
- `RUSTCORD_MOTION_SCALE=<f>` (ui/motion.rs): every UI animation duration x f; with `RUSTCORD_SCREENSHOT_FRAME` it catches a menu, modal or toast mid-animation.
- `RUSTCORD_OVERLAY_DEMO=1` (Windows, ui/overlay): the game overlay with fake call members and a
  notification over Rustcord's own window (it plays the game); with `RUSTCORD_SCREENSHOT=<png>`
  each pane also saves `<stem>-overlay-voice.png` / `-overlay-video.png` / `-overlay-toast.png` (over grey) and the run
  ends after them. `=gated` shows the panes only while a registered game is in front (real
  foreground detection; stderr says `overlay: voice shown|hidden`); try it with Registered
  games = `charmap.exe`. `RUSTCORD_OPEN=voice:<channel id>` fills the call.
  `RUSTCORD_OPEN=switcher[:<query>]` opens the quick switcher with that text typed in (no comma in it); `switcher:>` lists the actions.
  `RUSTCORD_OPEN=design-pick` shows the first-start design chooser (`ui/design_pick.rs`), which offline runs otherwise never see (it is due while `design` is unset).
- App sounds: runs with `RUSTCORD_SCREENSHOT` set never play anything. Without it the hooks are audible: `RUSTCORD_OPEN=ring:<dm id>` (incoming ring loops until Decline), `outgoing:<dm id>`, `voice:<channel id>` (join), `muted` / `deafened`, and the preview buttons in `settings:notifications`. `cargo test export_wavs -- --ignored` writes every sound as a WAV (`RUSTCORD_SOUND_OUT=<dir>`) for listening.
- Spaces (`src/spaces.rs` the pure rules, `ui/sidebar/spaces.rs` the rail tile and the bar's filter, `ui/spaces.rs` the "Add to space" menu and the New space / Edit spaces modals; saved in `Settings::spaces` and `active_space`, local only; `AppState::quiet_scope` is set from them each frame for `should_notify` and the badge). Test hooks: `RUSTCORD_DEMO_SPACES=1` (offline only: spaces Rust with Rust Workshop and Games with the rest, Rust active, nothing saved), `RUSTCORD_NAV_DEMO=spaces-menu` (the tile's menu opens), `RUSTCORD_OPEN=modal:new-space` / `modal:edit-spaces`.
- Clean up servers (`src/cleanup.rs` the last-opened times in `last_opened.toml` next to settings.toml, written at most once a minute and on exit, and the list rules; `ui/cleanup.rs` the modal and the Home tile's menu entry; Mute, Move to folder and Leave reuse the server menu's notification command, `rail_menu::file_guild` and `ask_leave`; local only). Test hooks: `RUSTCORD_OPEN=modal:cleanup` with `RUSTCORD_DEMO_LAST_OPENED=1` (offline only: made-up times, nothing written), `RUSTCORD_NAV_DEMO=folders` for a Move to folder menu with a folder in it.
- SpotifyControls (`plugins/spotify_controls.rs` + `bar.rs` the player above the user panel, `chip.rs` its Rustcord-design look, `lyrics.rs` the lyrics tab in the chat area (its tab in `ui/tabs/lyrics.rs`), `lrc.rs` LRC and LRCLIB; `now_playing/spotify/player.rs` what plays (Spotify's slot from the poll, and a local slot for Apple Music with its caps, cover and last shown song; `get` picks the playing one) and the `/v1/me/player` controls; Apple Music's song comes from `now_playing/smtc.rs` on Windows (its own Apple session, wired with timeline events) and `now_playing/music_app.rs` on macOS, its controls go back the same way as `Msg::Op` through `now_playing::control`; `backend/spotify.rs` `player` polls only while the plugin is on). Test hook: `RUSTCORD_DEMO_SPOTIFY=<comma list>` (offline only, nothing is sent, the plugin is on for the run): a made-up song playing at 0:59, shuffle on, repeat on the playlist; `paused`, `free` (no Premium: the controls off with the reason), `track` (repeat the song), `lyrics` (the lyrics tab in front on synced lyrics), `plain`, `nolyrics`, `loading`, `failed` (the view's other states), `behind` (the tab behind the chat), `split` (the lyrics in the split pane), `apple` (an Apple Music song in the local slot: previous and next on, seek, shuffle, repeat and volume greyed). `RUSTCORD_DEMO_SPOTIFY_FROM=<file>` (with it) plays the song of a dump instead of the made-up one (cover URLs, length, position, play state, shuffle, repeat, volume, Premium, its lyrics; the words still apply on top); the dump is written by `RUSTCORD_DUMP=<file>` in an online `RUSTCORD_SCREENSHOT` run on the screenshot frame, which also saves the cache snapshot (`ui/mod.rs`), its lyrics and small cover are fetched in that run; no token goes in it.
- `RUSTCORD_NAV_DEMO=pinned` (offline only; sidebar/channels/pinned.rs): pins the second and the last channel of the open server, not saved.
- `RUSTCORD_NAV_DEMO=<comma list>` (ui/sidebar.rs `nav_demo`): navigation / social states
  offline mode can't reach, none sends a request: `folders` / `folder-open` (server bar
  folders), `mentions` (inbox mentions from cached messages), `keywords` (keyword alerts for words from cached server messages, their matches in the inbox Keywords tab, quiet hours on with a one-hour pause; in memory, never saved), `recent` (rows for the NotificationLog plugin's Recent tab from cached messages, three of them silenced; in memory), `profile` (loaded profiles; with
  `badge:<i>` the i-th shown badge's info popover opens once; with
  `tag-card:<member|join|apply|applied|invite|private|loading|error>` and
  `RUSTCORD_OPEN=card:<user id>` that user wears a server tag whose card opens once in that
  state, `ui/guild_card.rs` `demo`; `applicant:<submitted|declined|approved|none>` puts that application status on the card, `guild_card/applicant.rs`), `onboarding` / `onboarding-join` / `onboarding-browse` (fixture questions in Channels & roles, in the join dialog, in Browse channels; `ui/onboarding.rs`, nothing sent), `server-guide` (a fixture Server guide, `ui/onboarding/guide.rs`), `boost` (server marks: the first server boost level 2 with
  9 boosts, the second verified, the third partnered; the rail tooltip shows them with
  `RUSTCORD_POINTER` on a server tile, the header without),
  `tab:<online|all|pending|blocked|add>` (Friends tab), `ask:<block|leave|remove|owner|crown>` (ui/friends.rs `demo_ask`: the Block question for the first friend, Leave Group, or, with me made owner of the first group DM, Remove from group / Make group owner for its first other member; `crown` only makes me the owner), `standing:1` (Account standing on My account with sample violations), `age:<adult|teen|unconfirmed>` (the Age group row on My account), `press:<shortcut>` (that key combination,
  e.g. `Alt+Down`, once at frame 14, wherever the focus is), `settings` (sample devices, authorized apps
  and consents on those Settings pages, two sample security keys),
  `account:<password|totp|scan|sms|codes-key|codes|mfa|removal>` (that My Account security dialog
  with sample data; `mfa` = the 2FA re-check prompt), `games` (Registered Games with its "Add it!"
  picker open on sample windows), `icons` (every vector icon of `ui/icons.rs` at 16, 20, 24 and
  48 px, then the channel icon matrix plain / private / age-restricted / rules at 20 px, over the
  whole window), `focus:<n>` (ui/mod.rs `raw_input_hook`: drops the focus, then presses Tab n
  times, one per frame from frame 14, so the screenshot shows the focus ring where it lands; a
  negative n presses Shift+Tab, starting from the last control drawn. In the Nightshade fixture at
  1180x760: 1 the inbox button, 6 the first server tile, 12 the Events row, 14 the first channel row; with
  `RUSTCORD_OPEN=server-menu` 11 its first item; with `settings:windows` 4 the settings search,
  -3 the first switch; with `modal:create-channel` 6 its name field. More than 16 presses need a
  later `RUSTCORD_SCREENSHOT_FRAME`).
- Sidebar hooks of `RUSTCORD_NAV_DEMO` (ui/sidebar.rs, `sidebar/rail.rs`, `sidebar/lift.rs`,
  `sidebar/channels/*`; local state only, nothing sent): `dm-unread` (the first three DMs unread
  with 1, 3 and 120 mentions: their tiles under Home), `voice-busy` (every voice channel holds the
  cached users: the server tooltip lists them), `pills` (with `long-list` and `scroll:<px>`: a
  mention above and an unread below the view; `scroll:<px>` forces the offset every frame, so
  test a pill's click without it), `channel-drag` (the second text channel is held in a drag),
  `channel-drag-owner` (I own the open server), `lift-server` / `lift-channel` (the second
  server / the channel help lifted with Ctrl+D and moved one place down, nothing dropped; offline
  only) and `dark-sidebar` (Lilac with the dark sidebar, this run only).
- More `RUSTCORD_MSG_DEMO` names (offline only; on the newest message of the open channel; nothing
  is sent and nothing plays): `invite` (ui/messages/media.rs: four invite cards with canned answers:
  an open server, one I am in, a dead invite, a failed lookup), `emoji-card` / `emoji-card-other` (two
  custom emoji, the popout of the one from my first server / from a server I am not in opens by
  itself), `textfile` (a .rs file, a short .txt, a 400-line log and a binary .txt, bytes written into
  the disk cache first), `audio` / `audio-playing` (a .wav, a silent .mp3 and a too-large .flac;
  `audio-playing` paints the first as playing without opening a speaker), `code` (one fence each of
  Rust, css, html and ansi), `share` (ui/forward.rs: Share profile for the first other user).
- More `RUSTCORD_NAV_DEMO` names (offline only): `wave:1` with `RUSTCORD_OPEN=channel:<1:1 DM id>`
  (ui/friends.rs: that person became a friend yesterday, no message yet: the Wave button shows),
  `connect:waiting` with `RUSTCORD_OPEN=settings:connections` (the "Finish linking GitHub" line),
  `games` with `profile` and `RUSTCORD_OPEN=modal:profile` (the full profile with Recently played, no
  connections or widgets above it), `namefonts` (ui/cosmetics/name_fonts.rs: stock Windows fonts
  stand in for six name-style faces (17: Arial Black) and the fixture's people wear styles: me font
  17 toon C32AFF, Alice neon, Bob pop, Cara gummy, dan_ops prism; nothing is fetched or cached). The `friends` demo's first
  incoming request carries a 110-character note (Pending wraps it to two lines).
- Wave 4 hooks (offline only; nothing is sent). `RUSTCORD_MSG_DEMO`: `sensitive` / `sensitive-blur` /
  `sensitive-teen` (ui/messages/media/filter.rs: flagged and plain pictures in a DM from a stranger,
  from a friend and in a server channel, under the account's filter / everything blurred / as a teen
  account), `age` / `age-teen` / `age-server` / `spoiler` (ui/messages/gate.rs: the open channel age-restricted, also
  for an account that may not see it / a spoiler channel: the gate), `automod` (an AutoMod alert card,
  a thin one, the blocked and undeliverable notices), `topic` (a long topic with links; its dialog
  opens), `linked` (a linked role in the open server: the link tag after names), `rolegradient` (role
  mentions of gradient, rainbow and plain roles), `style` (ui/composer/style.rs: a draft with every
  styled construct), `slash` / `slash-chosen` / `slash-fuzzy` / `slash-none` / `slash-loading` /
  `slash-failed` (ui/composer/commands.rs: a fixture command index, the roles allowed to use app
  commands; the picker on `/`, a picked `/role add` with its chip, `/r a`, an unmatched `/zzz`, the
  loading and failed states), `slash-run` (the three states of a run under the messages),
  `slash-options` / `slash-pick` (a command's option fields half filled with errors; the member field
  focused with its name list), `slash-mention` (the newest message names two commands; click one with
  `RUSTCORD_POINTER` / `RUSTCORD_CLICK`), `slash-restored` (a `/poll` draft without a picked command;
  with `RUSTCORD_NAV_DEMO=press:Enter` it is picked). `RUSTCORD_NAV_DEMO`: `events` / `events-empty` / `event-editor` /
  `event-edit` (ui/sidebar/channels/events.rs: I own the open server; the Events dialog with three
  fixture events, empty, Create event, Edit event), `game-widgets` with `profile` and
  `RUSTCORD_OPEN=settings:cosmetics` (the Game widgets tab with suggested games),
  `role-members` with `channel-drag-owner` and `RUSTCORD_OPEN=members,server-settings:role-<id>`
  (the role's Manage members tab). Server settings pages `RUSTCORD_OPEN=server-settings:emoji|stickers|widget|template`
  need Manage Server / Expressions: add `RUSTCORD_NAV_DEMO=channel-drag-owner`. Then
  `RUSTCORD_STICKER_DEMO=edit` (a sticker's edit form), `RUSTCORD_EMOJI_DEMO=1|edit` (three sample
  emoji in a server without any / Edit emoji open), `RUSTCORD_VANITY_DEMO=1|edit` (with `:overview`: a
  server that may set a custom invite link / its dialog), `RUSTCORD_TEMPLATE_DEMO=none` (no template
  yet: the form), `RUSTCORD_TRANSFER_DEMO=1` (with `:overview`: Transfer ownership open as the member
  menu opens it). `RUSTCORD_JOIN_CAPTCHA_DEMO=1`: once, a join asks for a captcha (hCaptcha's test
  sitekey): the card over the screen (its webview is a native window, empty in screenshots). `RUSTCORD_ACTION_CAPTCHA_DEMO=1`: the same for a send, a friend request or a new DM (nothing is sent). `RUSTCORD_APP_DEMO=1`: a fixture app answers for every bot's profile (Add app, Data access). `RUSTCORD_DIRECTORY_DEMO=home|search:<words>|category:<name>|app:<n>|app-store`: the App directory (server name menu) opens once on that screen, answered by a fixture (offline only).
  `RUSTCORD_OS_HIGH_CONTRAST=1`: as if Windows' High Contrast mode were on. `RUSTCORD_IMAGE_LATE=1`:
  every picture counts as arriving late (its fade-in). `RUSTCORD_TEST_VORBIS=<file.ogg>` (cargo test
  only): the Ogg Vorbis decode test reads that file, else it checks nothing.
- Wave 5 hooks (offline only; nothing is sent). Server settings (with `RUSTCORD_NAV_DEMO=channel-drag-owner`):
  `RUSTCORD_OPEN=server-settings:integrations|webhooks|soundboard` show fixture lists;
  `RUSTCORD_WEBHOOK_DEMO=edit` / `RUSTCORD_SOUNDBOARD_DEMO=edit` open the first webhook's / sound's edit
  form; `RUSTCORD_ROLE_DEMO=links` (with `server-settings:role-<id>`) opens the role's Links tab,
  `RUSTCORD_ROLE_DEMO=managed` makes the role named Contributors a managed one.
  `RUSTCORD_ROLE_DEMO=linked-roles` (server menu, ui/server_menu/linked_roles.rs) opens the Linked roles dialog once with sample roles;
  `linked-roles:role` opens the first role's page, `linked-roles:done` as a role I hold and may remove.
  `RUSTCORD_NAV_DEMO=ask:links` (ui/friends.rs, with `RUSTCORD_OPEN=channel:1565443437363200030`) makes me the first group DM's owner and opens Add friends to DM (the invite links).
  `RUSTCORD_NAV_DEMO=thread-members`: in an open thread the member list shows the cached users
  (ui/members/thread.rs). `RUSTCORD_CALL_DEMO`: `verify` (made-up DAVE peers, so a person's menu
  has View verification code), `verify-open` (with `verify`: the first person's dialog open),
  `preview` (new-message cards in the call view's corner, ui/call/previews.rs).
  `RUSTCORD_DM_OFFER=off|on` with `RUSTCORD_OPEN=settings:content`: "Allow DMs from members of new
  servers" flipped once as a saved click would, so the apply-to-every-server note shows.
- Wave 6 hooks (offline only; nothing is sent). `RUSTCORD_MSG_DEMO`: `components` (ui/messages/components.rs:
  an app message with buttons in every style, a link and a premium button and five select menus), `thinking` / `ephemeral`
  (ui/messages/app_reply.rs: a deferred reply's "is thinking" line / "Only you can see this" with Dismiss message), `follow`
  / `follow-pick` (with `RUSTCORD_OPEN=channel:<announcement channel id>`, ui/messages/follow.rs: the Follow dialog empty /
  with @everyone given Manage Webhooks locally), `slash-builtin` / `slash-builtin-chosen` (the Built-in group in the `/`
  picker / `/timeout` picked), `card-roles` (with `RUSTCORD_OPEN=members,card:<user id>`: Manage Roles and a role to give,
  so the card shows + and x on roles). `RUSTCORD_CALL_DEMO`: `stage`, `stage-mod`, `stage-off` (ui/call/demo.rs, they
  combine: the connected channel is a live stage with two speakers and an audience of three, one hand raised / I hold
  the moderator permissions / the stage is not live), `rooms` (a locked and a full voice room), `denied` (the connected
  channel takes Speak, Video and Use Voice Activity from everyone), `silence` (the no-input notice after 0.4 s).
  Server settings (with `RUSTCORD_NAV_DEMO=channel-drag-owner`): `RUSTCORD_OPEN=server-settings:automod|applications`
  show fixture rules / applications; `RUSTCORD_AUTOMOD_DEMO=edit|new` opens the first rule's editor / a new custom words
  rule. `RUSTCORD_NAV_DEMO=press:Ctrl+Comma` opens the settings; plain text in `RUSTCORD_OPEN=switcher:<text>` also
  lists settings pages (e.g. `switcher:keyb`).
- Wave 7 hooks (offline only; nothing is sent). `RUSTCORD_MSG_DEMO`: `components-v2` (ui/messages/components/v2.rs:
  an app message in Components V2 layout: a container with an accent edge, a section with a thumbnail and one with a
  button, a separator, a three-picture gallery with one spoiler, a file, buttons and a spoiler container; `components`
  now also gives the Orange option a custom emoji), `image-apps` (ui/messages/media/apps.rs: a picture and a command index
  with three message commands from two apps; `RUSTCORD_POINTER` on the picture shows its apps button, a click lists them),
  `play` (ui/composer.rs: a made-up game with a joinable party, so "+" offers Invite to play; add `online`), `emoji-fav`
  (with `emoji`: three favourites starred), `stickers` (ui/pickers/stickers.rs: the picker opens on Stickers with fixture
  stickers of this server, of another one (greyed without Nitro) and two standard packs, one of them Lottie), `emoji-add` / `emoji-add-failed` (with `emoji` and
  `RUSTCORD_NAV_DEMO=channel-drag-owner`, ui/pickers/add.rs: Add emoji's form with a picked file / its error).
  `RUSTCORD_NAV_DEMO`: `safety` / `safety-tier` (with `RUSTCORD_OPEN=channel:<DM id>`, ui/messages/header/safety.rs: the
  DM safety banner for a stranger / an inappropriate conversation), `note:<user id>` (ui/profile.rs: as if Add note were
  clicked for that person: their card with the Note box focused). `RUSTCORD_CALL_DEMO`: `picker-windows` /
  `picker-devices` (the Go Live picker on the Windows / Capture cards tab; window and screen thumbnails are a synthetic test
  pattern offline and in tests, never a capture), `picker-switch` (with `share`: the picker as "Change what you stream").
  Server settings (with `RUSTCORD_NAV_DEMO=channel-drag-owner`): `RUSTCORD_OPEN=server-settings:boost|server profile|server tag`
  (also `profile`, `tag`) open the new pages, with a sample profile and tag offline; `RUSTCORD_TAG_DEMO=locked` shows the tag
  page of a server without the perk; `:members` lists six sample members that follow the sort and filters; `:safety` shows
  sample pauses and alerts. Offline the boost bar shows above every server's channels. Settings > Profiles > Server tag:
  picking a server answers with a sample tag. `RUSTCORD_OS_THEME=light|dark` (theme/os.rs): the OS mode Sync with computer
  sees. `RUSTCORD_BADGE_PNG=<file>` (notify/badge.rs): the unread badge icon is also written there whenever its count
  changes; `RUSTCORD_BADGE_OUT=<dir> cargo test badge_samples -- --ignored` writes sample badge icons.
- Wave 8 hooks (offline only; nothing is sent). `RUSTCORD_NAV_DEMO`: `email` (with `RUSTCORD_OPEN=settings:notifications`: the
  Email section with sample categories instead of its fetch, ui/user_settings/alerts/email.rs), `banner` (a made-up banner tops
  the open server's channel list, ui/sidebar/channels/banner.rs). `RUSTCORD_BANNER_DEMO=1` (with `server-settings:overview` and
  `RUSTCORD_NAV_DEMO=channel-drag-owner`): the sample config has a banner and the BANNER and INVITE_SPLASH features, so the
  Server banner and Invite background rows show. Server settings (with `channel-drag-owner`): `RUSTCORD_OPEN=server-settings:audit log`
  (fixture entries), `:access` (sample rules and questions), `:web presence` (sample switches).
- Wave 9 hooks (offline only; nothing is sent). `RUSTCORD_NAV_DEMO`: `voice-info` with `voice-busy` (ui/sidebar/channels/voice_info.rs: every voice channel gets a status, the first one a start time an hour back, its first person streams with two viewers and runs an Activity, "Sky Racers", with three people; `RUSTCORD_POINTER` on the streamer's row shows the stream card), `welcome-screen` (ui/onboarding/welcome.rs: the Welcome screen dialog of the open server with a fixture screen), `contact:<email|email-code|phone|phone-code|remove>` with `RUSTCORD_OPEN=settings` (ui/user_settings/account/contact.rs: that email or phone dialog step). `RUSTCORD_CALL_DEMO=details` with `RUSTCORD_OPEN=voice:<id>,channel:<id>`: made-up server, ping, loss and privacy codes in the Voice connected popout (click "Voice connected" in the voice panel with `RUSTCORD_POINTER` / `RUSTCORD_CLICK`). `RUSTCORD_MSG_DEMO`: `slash-file` (a picked command with a file option), `slash-launcher` / `slash-launcher-app` (a fixture index for the composer's Apps button; click it: the launcher / an app's page), `search-filter` ("from:al" typed in the search box with its suggestions), `search-keys` (the box empty and focused: the filter names). Server settings (with `channel-drag-owner`): `RUSTCORD_OPEN=server-settings:onboarding` and `server-settings:welcome screen`.
- Wave 10 hooks (offline only; nothing is sent). `RUSTCORD_MSG_DEMO=user-apps` (ui/friends/menu.rs): a made-up command index of five apps (twelve person commands, so the Apps search box shows) for the open channel; open a person's menu (right-click a member or a message author) and hover Apps. `RUSTCORD_AUTHORIZE_DEMO=1` (ui/app_authorize.rs): the Add app authorize screen with a fixture app and its answer. `RUSTCORD_CALL_DEMO=...,pip` (with `people,video` and `RUSTCORD_OPEN=voice:<id>,channel:<id>`, ui/call/pip.rs): the small video of the watched stream over the chat. `RUSTCORD_OPEN=activity:<dm id>` (ui/dm_call.rs): a call in that DM with its first three people in a running Activity (the chip above the call). `RUSTCORD_LOGIN_TAB=add` (ui/login.rs): the Add account screen with its Back control; `signin`: Sign in to <name> for the first account of accounts.json marked `"signed_out":true`; `resetting`: a password reset request is out (the link says Sending..., the button stays Sign in); the login screen lists the accounts of `<config>/accounts.json` (offline, the login screen shows only in a home without a snapshot). `RUSTCORD_INBOX_DEMO=foryou` (ui/inbox/for_you.rs): the Inbox open on For you with four fixture items.
- Wave 11 hooks (offline only; nothing is sent; with `RUSTCORD_NAV_DEMO=channel-drag-owner`). `RUSTCORD_PERMS_DEMO=<app id>[,<command id>]` with `RUSTCORD_OPEN=server-settings:integrations` (ui/server_settings/integrations.rs): that app's permissions page, the command's card open (fixture: `11,101`). `RUSTCORD_COMMUNITY_DEMO=off|walk|walk2|walk3` with `RUSTCORD_OPEN=server-settings:community` (ui/server_settings/community.rs): the sample server without Community / Enable Community at step 1, 2 or 3 (without the hook: the Community overview).
- Wave 12 hooks (offline only; nothing is sent). `RUSTCORD_MSG_DEMO=gate-email|gate-age|gate-member|gate-phone` (ui/composer/gate.rs): the composer as a server's verification level blocks it, with a fixed countdown (no repaints); `gate-email` also shows the Resend email banner.
- Wave 12 hooks, lane 12.3 (offline only; nothing is sent). `RUSTCORD_NAV_DEMO=discover[:search=<text>|category=<id>|more|card=<id>]` (ui/discover.rs): the Discover window opens once on 30 made-up servers, with that search typed, that chip picked, the second page asked for or that card open. `RUSTCORD_DISCOVERY_DEMO=on|blocked|pending|unread|failed` with `RUSTCORD_OPEN=server-settings:discovery` and `RUSTCORD_NAV_DEMO=channel-drag-owner` (ui/server_settings/discovery.rs): the Discovery page's sample listed, with an unmet check, with checks still being measured, unread, or failed.
- Wave 12 hooks, lane 12.2 (offline only; nothing is sent). `RUSTCORD_CALL_DEMO=hang` (ui/call/demo.rs): my hang status set to Focusing and made-up ones for three others, in the call view and the voice rows. `RUSTCORD_VOICE_DEMO=video` (ui/user_settings/voice.rs): Settings > Voice & video scrolled to Video hardware acceleration.
- `RUSTCORD_ADD_SERVER_DEMO=template|preview|create` (offline only, with `RUSTCORD_OPEN=modal:join-server`, ui/server_menu/templates.rs): Add a server opens at Start from a template, with a made-up template's preview shown, or at the name and icon form of that template; nothing is asked or sent.
- `RUSTCORD_MOD_DEMO=1` with `RUSTCORD_OPEN=modal:kick` (ui/server_menu/mod_view.rs): the Mod View with a sample member, timeout and messages instead of its fetch. `RUSTCORD_VOICE_DEMO=reset` (offline only, with `RUSTCORD_OPEN=settings:voice`): the Reset voice settings question open. `RUSTCORD_VOICE_DEMO=mictest` (same page): the mic test shown running, no device opened. In `RUSTCORD_CALL_DEMO`: `camtest` (the Voice page's Test video with a synthetic picture), `campreview` (the Always preview video dialog, no camera opened), `videooff` (the fourth person's video disabled for me). `soundboard` / `soundboard-nitro` / `soundboard-search:<text>` (the soundboard picker open with fixture sounds, the roles allowed to use the soundboard; as a Nitro account; with a search typed), `soundboard-failed` (the picker open with an empty store: its lists fail with "Not connected"). `RUSTCORD_VOICE_DEMO=devices` (with `settings:voice`): the device combos with sample names.
- `RUSTCORD_FAKE_BROADCASTER=1` (activity/scan.rs): the scan reports OBS or XSplit as running, so
  Settings > Streamer mode > Turn on automatically switches the mode on. Nothing is sent.
- `RUSTCORD_FAKE_GAME=<name>` (activity/scan.rs): game detection reports that game (in front or
  not), started 47 minutes ago (its icon from the saved games list `cache/detectable.tsv` when the name is in it):
  my user panel, my profile and Registered Games show it. Offline nothing is sent; online it would
  go out with op 3 like a real game, so use it offline. With `RUSTCORD_OPEN=status:<s>` my
  sample presence carries no game then. Activity art comes from the image cache only offline
  (`members::demo_activity` names the URLs to seed).
- `RUSTCORD_OPEN=quests[:blocked|empty|error|loading|watch|watch-play|bg|complete|claim]` (ui/quests.rs `demo`): the
  Quests page (DM home) with made-up quests (`DEMO_JSON`: Orbs, every section, a reward code, a
  captcha notice; dates relative to today), the blocked banner, the empty / failed / loading
  states, the quest video modal (a still frame, nothing sent; `watch-play` plays the media
  fixture's demo.mp4 muted in it, use `RUSTCORD_SCREENSHOT_FRAME=90`) or the claim platform
  modal; `bg` the same video playing without its modal (the user panel's "Quest video" section, the
  card's "Open video"); `complete` the Friends page with quest 101 completing (the "Quest complete"
  notification, `quests-notified.txt` written in the home). No request is sent.
- `RUSTCORD_OPEN=requests[:spam|ticked|confirm|open|spam-open]` (ui/requests.rs `demo`): the Message requests page
  with three invented requests and one spam DM (previews filled), the Spam segment, two rows
  ticked, the batch Ignore question, or a request's DM with the Accept / Ignore bar. No request is sent.
- `RUSTCORD_OPEN=unreads[:empty]` (ui/unreads.rs `demo`): the Unreads page ("Catch up", the DM home's
  Unreads row, palette `> Catch up`) over the fixture's unread channels plus a DM, a group DM and a busy
  DM (26 unread messages, one with a file); `empty` marks everything read first. No request is sent.
- `RUSTCORD_CALL_DEMO=<comma list>` (ui/call.rs `demo`), with
  `RUSTCORD_OPEN=voice:<id>,channel:<id>` (the call view): `people` (cached users in the call:
  speaking, muted, deafened + live, camera), `video` (synthetic camera / stream frames, my camera
  on, the stream watched), `share` (I share my screen), `focus`, `chat`, `connecting`, `picker`
  (screen share picker, sample sources), `hidevoice` / `hidestrip` (the header menu's "Show non-video participants" off / the strip hidden in focus), `zoom` (with `video`: the watched stream zoomed 3 times), `stream:<picture>` (with `people`: the watched stream shows that
  local PNG / JPEG; README screenshots). No request; with `settings:voice`, `video` shows the
  camera preview.

## egui 0.37 gotchas (see docs/EGUI_0_37_NOTES.md for the full list)
- `App::logic(ctx)` runs every frame *and* while the window is minimized; `App::ui(ui)` only when
  visible. Event draining/notifications live in `logic` (already wired in ui/mod.rs).
- `RichText::strong()` only changes color. Bold text: `.family(crate::theme::bold_family())`.
- Emoji: unicode emoji are just text, drawn with the OS color emoji font (epaint `color_fonts`;
  Windows: Segoe UI Emoji, memory-mapped; Linux: Noto Color Emoji), egui's monochrome NotoEmoji
  only as fallback (`theme/apply.rs` `build_fonts`). Emoji used as UI icons (💬 🔒 ⚙) must use
  `FontId::new(size, crate::theme::icon_family())` / `.family(icon_family())`, or they draw in
  color and ignore the icon color.
- `ctx.set_theme(egui::Theme::Dark|Light)` before customizing visuals; style via
  `global_style_mut` / `all_styles_mut` / `style_mut_of`.
- `Id::new` is deprecated → `Id::unique(..)` / `IdSalt`; `ui.id()` → `ui.scope_id()`.
- ScrollArea `state.offset` is private → `state.clamped_offset()`.
- `Margin` is i8, `CornerRadius` is u8.
- Enter-to-send with Shift+Enter newline: see §4 of the egui notes.
