# Features

Everything Rustcord does today. The [README](../README.md) has the short version, and the
[guide](GUIDE.md) covers install, login, files and themes.

## Chat and media

- Server list with folders and drag and drop, channel lists, DM list and member list.
- Message history that loads more while you scroll up.
- Markdown (bold, italic, underline, strike, code, code blocks, links, spoilers, quotes,
  headings, lists, timestamps), mentions, custom and Unicode emoji, image and GIF attachments,
  stickers, basic embeds and forwarded messages. A Stickers tab beside GIFs and Emoji in the picker lists your
  servers' stickers and Discord's standard packs and sends one per click (another server's needs Nitro).
- Send, edit and delete your messages, reply with or without a ping, react (Super Reactions with
  Nitro), and forward a message to one channel.
- Polls: vote, remove your vote, see who voted and create one.
- File uploads by button, drag and drop or paste. Emoji and GIF pickers and `@ # :`
  autocomplete.
- Slash commands with option fields and autocomplete, buttons, select menus and an app's popup forms:
  each runs only on your click. The App directory in the server name menu lists apps by category and
  search, and Add app adds one to your account or a server.
- Invite links show the server with Join. Join asks first and offers Discord's page in your browser:
  joining from a third-party app can get an account disabled. Audio files play inline, text and code files show their
  first lines, and code blocks are coloured.
- Text to speech: `/tts`, Speak message in the message menu, and received TTS messages read aloud
  when allowed.
- Role icons next to names in chat and the member list, like Discord.
- Hidden words: messages with your words fold into one line and their pictures stay covered,
  only on your screen.
- Typing indicator, pins, search with filters (`from:`, `in:`, `has:`, `before:`, …) and mark unread.
- Threads: sidebar rows, the thread panel and creating threads.
- Forum and media channels with posts, tags and creating a post.
- Video uploads, video embeds and GIFV play inline. The player supports MP4 with H.264 and AAC.
- Images, GIFs and videos open in a viewer with zoom, pan, arrow keys, Save, Copy image and Copy
  link. The browser opens only from "Open in browser", for videos the player cannot play (WebM)
  and for YouTube or Twitch.
- Unread indicators, mention badges, a "new messages" bar, jump to present and a message
  context menu.
- Save messages to Inbox > Saved and get a reminder (in 1 hour, this evening, tomorrow or any
  time) while Rustcord runs. Only on this device; the text loads when shown.
- Quick switcher (Ctrl+K) for servers, channels, DMs and friends, with the `@ # ! *` prefixes. Start with `>` for actions: set your status, join a voice channel, mute or deafen, mute this server or channel, mark it read, focus mode, the design, streamer mode, Catch up, Clean up servers and Switch to space.
- Unreads: one page for every unread channel that is not muted, DMs first, with its newest unread messages, Mark as read and Open on each block. Reading the page marks nothing as read. It sits under Friends in the Home sidebar and in Ctrl+K as `> Catch up`.
- Tabs: middle-click a channel or DM to open it in a tab (drag to reorder), and Open in split view, or dragging a tab down below the tab bar, shows two chats side by side; the SpotifyControls lyrics can sit in the split pane too. Only the chat you are in counts as read.
- Focus mode (Ctrl+Shift+F) folds the server and channel lists away and centres the chat.
- Discord's navigation keys: Alt+↑/↓, Alt+Shift+↑/↓, Ctrl+Alt+↑/↓, Esc and Shift+Esc to mark
  read, and Ctrl+/. All keys can be changed under Settings → Keybinds.
- Back and Forward (Alt+Left, Alt+Right, mouse buttons 4 and 5). Arrow keys pick a message, then R
  replies, E edits, Q quotes and P pins.
- Unsent drafts are kept across restarts, per account.
- A disk cache of servers, channels, DMs, recent messages and images. Later starts show the
  cached UI at once and refresh it in the background.

## Servers and friends

- Friends (online, all, pending, blocked, add by username), DMs and group DMs.
- Edit name: set a friend's nickname (saved on Discord) or give anyone a name, tag or colour that only you see; their own name shows on hover.
- Message requests (accept, ignore, spam) and the inbox with mentions and unreads.
- Server administration: channels, categories, roles, permission overwrites, members, kick, ban and
  time out, invites, emoji, stickers, soundboard sounds, webhooks, integrations and command
  permissions, AutoMod, the audit log, safety settings, onboarding and the welcome screen, templates,
  Community and the Discovery listing.
- Moderation from a member's menu: Mod View, server mute, server deafen, disconnect and move.
- Events at the top of the channel list: details and Interested, and creating, editing, starting
  and ending events.
- Rules screening, captchas, onboarding questions, the server guide and the welcome screen show
  inside Rustcord when you join.
- Discover, the tile at the bottom of the server list, finds public servers by category or search.
- Pinned DMs, a Favorites list of channels and DMs, and pinned channels, all kept on this device.
- Spaces: group servers into Gaming, Work or Friends, and the server bar shows only the active space. A server can be in several spaces. A quiet space silences plain messages of the other servers (mentions, keywords and DMs still notify). Kept on this device.
- Clean up servers (the Home tile's menu): the servers you have not opened in 2 weeks, a month or 3 months, oldest first, with Mute, Move to folder and Leave on each row. Nothing changes until you click. Rustcord remembers when you opened each server on this device only.
- New servers from a template link.
- Verified and partnered marks and the boost level show before the server name in the server
  bar tooltip and the server header ("Boost level 2, 9 boosts").

## Voice and video

- Voice channels and calls with DAVE end-to-end encryption, camera, screen share (Go Live) and
  watching streams.
- Camera and screen are only captured after an explicit click. Camera and screen share are
  Windows only for now. On Linux and macOS you can still watch others.
- A call island in the title bar shows the current voice call with mute and disconnect.
- Stage channels: speakers and audience, the topic, raise hand and invite to speak.
- Soundboard: hear the sounds others play, and play default and server sounds (Ctrl+Shift+B).
- Noise suppression, automatic gain control, input profiles and a mic test (Let's check).
- User volume from 0 to 200 % and Mute for you only, also for a stream. Kept on this device.
- Go Live picker with a live thumbnail per window and screen. Switch the window or quality without
  ending the stream. Go Live with Sound shares the window's audio, or for a screen everything
  except Rustcord's own sound.
- Hardware video encode and decode on Windows (Media Foundation), with openh264 as the fallback.
- Pop out the call into its own window with Stay on top and Full screen. Leaving the call view keeps
  a small movable video. Scroll zooms and drag pans a watched stream.
- Voice channel status, how long a channel has been active, and a hang status of your own for the
  voice channel list. Voice connected shows ping, packet loss, the E2EE lock and
  verification codes.
- Mute and deafen keys that work while Rustcord is in the background (Windows).

## Profiles and activity

- User profiles with notes.
- Online status and custom status, with presets you set again in one click.
- Idle, Do not disturb and Invisible for a set time.
- Server profiles with Nitro: avatar, banner, About me and pronouns per server. Pick which server
  tag you wear.
- Spotify shows as your activity while your Spotify connection is set to show it. Listen along
  starts a friend's current song on your Spotify (Premium only).
- Activity cards above the member list for friends who are playing or listening right now.
- Profile cosmetics from Discord: avatar decorations, nameplates, profile effects and frames,
  display-name styles, profile themes, clan tags, badges, connections and games. An uploaded
  banner fades into the profile's background color.
- Clicking a badge shows what it means instead of opening a link, with its date when Discord
  gives one ("Subscriber since …").
- Clicking a server tag opens that server's card with Go to server, Join server or Apply to
  join.
- A local profile banner and avatar in Settings → Local profile. The banner can be any image or
  GIF, the avatar a GIF, APNG, animated WebP or still image. They replace your banner and avatar
  everywhere in this client and are only visible to you on this device. "Only on hover"
  animation keeps idle CPU at zero, and each override has its own *Reset* button.
- A cosmetics editor with Discord's shop catalog. Items you own go on your account only
  through "Apply to account". Without full Nitro, your picks show only in this client and are
  not sent.
- Activities: games with their art, party size and elapsed time, Spotify with album art and a
  progress bar, streaming and watching. They show in the member list, DMs, friends and profile
  cards.
- Your activity shows Rustcord by default, with the version and how long it has been open. A
  game you play shows first. Settings → Activity privacy has the switch and a preview.
- An optional Application ID in Settings → Activity privacy: the icon of an app you create in
  the Discord Developer Portal becomes the activity's picture.
- Game detection every 15 s, against Discord's list of detectable games and the games you add
  in Settings → Registered games. "Add it!" picks an open window. On Windows a game counts only
  while its window is in front (it stays 20 s after you switch away, so a quick Alt+Tab doesn't
  drop it); games that report their own activity and Spotify are not affected. On Linux it also
  finds Wine and Proton games, on macOS app bundles; there every running game counts.
- Detected games show their icon, or a controller when there is none. Others only see your
  game while "Share detected activity" in Settings → Activity privacy is on. That switch is
  synced with your account, as in the official app. Your added games stay on this PC.
- Discord Quests: a Quests row under Friends lists your quests, their rewards and your Orbs.
  Accept and claim each one with a click.
- Video quests only count while the video plays in Rustcord's player in a visible window. Discord
  counts play and stream quests only from its desktop app, so they have to be finished there.

## Account and settings

- Log in by QR code, with an email or phone number and password (with 2FA), or with a pasted
  token. The session token is kept in the OS credential store, and logging out clears it (see
  [Logging in](GUIDE.md#logging-in)).
- Up to five accounts, switched from the account popout. Each saved token is kept in the OS
  credential store. The Windows uninstaller removes them when you also delete your local data.
- Change your email with a code, add, change or remove your phone number, and request a copy of
  your data.
- Compact, default or spacious lists, accessibility options (role colour as a dot, always underlined
  links) and Sync with computer for light and dark themes.
- User settings follow Discord's pages and order and can be searched. The pages include My
  Account, Profiles, Content & Social, Data & Privacy, Devices, Authorized Apps, Connections,
  Friend Requests, Appearance, Accessibility, Voice & Video, Chat, Notifications, Keybinds,
  Language, Streamer Mode, Advanced, Activity Privacy and more.
- Synced options are written to your account's settings. Options whose effect could not be
  confirmed are left out. Log Out and other destructive actions ask first.
- My Account security: email and phone, Change Password, SMS backup, View/Generate Backup Codes
  and Account Standing.
- Authenticator app setup (QR code and key, then backup codes) and removal. Security keys can be
  renamed and removed.
- The 2FA re-check that Discord asks for is supported. Disable and Delete Account only open
  discord.com.
- Passwords and codes are wiped from memory when their dialog closes. A rotated login token
  replaces the stored one.
- Two designs, chosen at the first start and in Settings → Appearance → Design: the Rustcord
  design (glass panes over a still aurora, four backdrops, a server list with or without names)
  and the Discord design (flat columns, laid out like Discord's web client).
- Themes in TOML with a live editor, three built-in themes, and import and export (see
  [Themes](GUIDE.md#themes)).
- Gradient app themes (the Nitro color themes), free and only on this device.
- Settings open as a floating panel over the app.
- A custom title bar with window buttons, and a floating user panel.
- Channel icons keep Discord's meanings (`#` for text, a speaker for voice, megaphone, forum,
  media, stage, rules), with lock and age-restricted variants. No icon files are copied from
  Discord.
- Discord's UI font (gg sans) is downloaded at runtime from discord.com into the cache folder
  and never bundled. Settings → Appearance turns it off.
- Without gg sans, Rustcord uses the system font: Segoe UI on Windows, Noto Sans or DejaVu Sans
  on Linux, Arial on macOS.
- Decorated channel and role names (`・〢┊꒰ᘏ`, 𝐛𝐨𝐥𝐝 letters, box drawing) use the system's
  fallback fonts instead of empty boxes.

## Desktop

- A tray icon (notification area on Windows, system tray on Linux, menu bar on macOS), close to
  tray and open at login.
- An unread count on the taskbar button (Windows), the Dock (macOS) or the launcher (Linux), and in
  the tray tooltip.
- Streamer mode can turn on while OBS or XSplit runs, if you allow it.
- An installer for each system, and automatic updates (see [Install](GUIDE.md#install) and
  [Updates](GUIDE.md#updates)).
- Desktop notifications for mentions and DMs, also while minimized. They use Windows
  notifications, freedesktop notifications on Linux and Notification Center on macOS.
- App sounds for messages, mentions, calls, voice join and leave, mute, deafen, push to talk and
  streams. Each sound can be turned off, and one volume setting covers all of them. Messages,
  mentions and incoming calls can use your own WAV, Ogg or MP3 file, everywhere or for one
  server, channel or DM.
- Music controls above the user panel on Windows and Linux: what the computer plays, with pause and next. Only you see it, and it can be turned off in Settings → Appearance.
- App lock: an optional PIN (and Windows Hello on Windows) at start, after a time without use and when opened from the tray. Notifications show no message text while it is locked. It only hides the window; the cache on disk is not encrypted. A forgotten PIN means signing out.
- Keyword alerts: your words get a notification and the mention highlight, even in muted
  channels.
- Quiet hours, with a pause from the tray or the account menu. Keyword alerts and quiet hours
  stay on this device.
- Game overlay on Windows (Settings → Game overlay). While a detected game is in front, small
  click-through windows show who is talking in your voice channel, up to three cameras or streams,
  and notification cards.
  Nothing is injected into the game, and only borderless or windowed games are supported.
- Crash reports: after a panic, Rustcord saves a small text report in the config folder
  (`crash/`, the newest 5). It holds the version, the system, the panic's message and place,
  and which plugins were on.
- The next start shows the report in a card with Copy report, Report on GitHub and Dismiss. If
  the panic came from a plugin, the card offers to turn that plugin off. Nothing is sent.

## Plugins

- 55 plugins in Settings → Plugins, modeled on Vencord's. All but FakeNitro and SpotifyControls are off by default,
  and all of them only change this app. Their options are stored in `plugins.toml`.
- Translate sends a message's text to Google Translate, or to DeepL if you saved your key, only when
  you pick Translate on that message. Google's endpoint is unofficial and can stop working.
- SpotifyControls sends each song's title, artist, album and length to LRCLIB (lrclib.net), once
  per song, for the sung line in the player and the lyrics tab. Its controls go to Spotify and need
  Spotify Premium. Apple Music's song is read on this computer only (the media session on Windows, the Music
  app on a Mac, only while it runs) and goes nowhere but that LRCLIB lookup; its controls are sent to the app itself.

<details>
<summary>The 55 plugins</summary>

AccountPanelServerProfile, BetterFolders, BetterRoleDot, CallTimer, CharacterCounter,
ClearURLs, ClientDiagnostics (frame, memory and connection numbers in Settings → Advanced),
CopyUserURLs, CustomIdle, FakeNitro (without Nitro, emoji and stickers from any server go out as
picture links, and other servers' soundboard sounds play through your microphone), FavoriteEmojiFirst, FriendsSince, GameActivityToggle, ImageZoom,
IrcColors, MemberCount, MessageLinkEmbeds, MessageLogger (memory only), MoreUserTags,
MutualGroupDMs, NoBlockedMessages, NoReplyMention, NotificationLog (a Recent tab in the Inbox,
with the silenced ones), OnePingPerDM, OpenInApp, PermissionsViewer, PinDMs, PlatformIndicators,
QuickMention (a Mention button in the hover bar), QuickReply (Ctrl+Up and Ctrl+Down to reply, with Shift to edit your own),
ReadAllNotificationsButton, RelationshipNotifier, ReplyTimestamp, ReverseImageSearch, ServerInfo, ShowConnections,
ShowBadgesInChat (grey badge marks after names), ShowHiddenChannels, ShowMeYourName, ShowTimeoutDuration, SilentMessageToggle, SilentTyping,
SpotifyControls (a Spotify or Apple Music player above the user panel in place of the music row, with the sung line and synced lyrics in a tab),
TextReplace, Translate (in the chat: Google, or DeepL with your key), TypingIndicator, TypingTweaks, UserVoiceShow, ValidUser, VcNarrator
(Windows speech, `say` on macOS, `spd-say` on Linux), ViewIcons, ViewRaw, VoiceMessages
(playback), VolumeBooster (up to 400 %, local mix only), WhoReacted.

</details>

Not included: buying anything (Nitro, boosts, gifts, the Shop), joining Activities in calls, clips,
video backgrounds, spell check, reporting messages, entrance sounds, animated (Lottie) stickers, account
creation, and completing quests automatically.

