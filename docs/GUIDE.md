# Install and use Rustcord

Downloads are on the [website](https://getrustcord.netlify.app/) and the
[latest release](https://github.com/r0sc/Rustcord/releases/latest) page (see
[Download](../README.md#download)). `<version>` is the release's version, for example `0.3.0`.

## Install

### Windows

`Rustcord-Setup-<version>.exe` is a single exe of about 23 MB with the app inside, built from
`src/bin/rustcord-setup`. It installs for your Windows user only and needs no administrator
rights.

The app goes to `%LOCALAPPDATA%\Programs\Rustcord`, with a Start menu shortcut, an optional
desktop shortcut and an entry in Settings → Apps. "Open Rustcord when I sign in to Windows" is
on by default and starts Rustcord hidden in the notification area. Running a newer setup by hand
updates Rustcord in place, after asking a running Rustcord to quit. `--silent` installs with the
default options and no window.

The setup is not code-signed, so SmartScreen may show "Windows protected your PC". Select
**More info**, then **Run anyway**.

Click the icon in the notification area to open the window. Right-click it for Open Rustcord,
Mute, Deafen and Quit Rustcord. Closing the window (the × in the title bar) only hides it, so
notifications and voice keep working. Settings → Windows settings has "Minimize to tray when I
close the window" (turn it off to quit on close), "Open Rustcord when I sign in to Windows" and
"Start minimized". Starting Rustcord again brings the running window to the front.
`rustcord.exe --quit` quits the running one.

To uninstall, use Settings → Apps → Rustcord → Uninstall. "Also delete my local data and sign
out" also removes the settings, the cache and the saved login.

To build the setup yourself (Windows, see [Build](DEVELOPMENT.md#build)):

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1   # -> dist\Rustcord-Setup-<version>.exe
```

### Linux

Two packages for 64-bit x86 with glibc 2.35 or newer (Ubuntu 22.04+, Debian 12+, Fedora 36+):

- `rustcord_<version>_amd64.deb` for Debian, Ubuntu, Mint and their relatives:
  `sudo apt install ./rustcord_<version>_amd64.deb`. `sudo apt remove rustcord` removes it.
- `rustcord-<version>-linux-x86_64.tar.gz` for any distribution, installed for your user only
  (no root):

  ```bash
  tar -xzf rustcord-<version>-linux-x86_64.tar.gz
  sh rustcord-<version>/install.sh                     # add --no-autostart to skip the login start
  sh ~/.local/share/rustcord/install.sh --uninstall    # later; --purge also deletes settings, cache and login
  ```

  It puts the app in `~/.local/bin/rustcord`, its app menu entry and icons in
  `~/.local/share`, and the login start in `~/.config/autostart/rustcord.desktop`. Running a
  newer `install.sh` by hand updates Rustcord in place and keeps your login start choice. A
  running Rustcord is asked to quit first. The tarball uses the system's libraries: ALSA,
  OpenSSL 3, OpenGL, X11 and libxkbcommon-x11. `install.sh` says when libxkbcommon-x11 is
  missing.

"Open Rustcord when I log in" is on by default. Rustcord turns it on at its first start, and
Settings → Linux settings turns it off. It starts Rustcord hidden in the system tray.

Wayland does not let an app hide its window to a tray, so Rustcord runs on X11, and through
XWayland on Wayland desktops, as Discord's app does. The tray icon needs a desktop with a
StatusNotifierItem tray, such as KDE, Xfce, Cinnamon or Ubuntu's GNOME. Plain GNOME (Fedora)
needs the AppIndicator extension, otherwise closing the window quits Rustcord. The login is kept
in the Secret Service keyring (GNOME Keyring or KWallet). Without one, Rustcord cannot remember
it.

Turn off "Open Rustcord when I log in" before `apt remove rustcord`. The login start belongs to
your user and stays behind, though it does nothing once the app is gone.

### macOS

`Rustcord-<version>-macos-universal.dmg` runs on Apple silicon and Intel Macs with macOS 11
or newer. Open it and drag Rustcord onto Applications.

The app is not notarized by Apple, since notarization needs a paid Apple developer account.
macOS therefore blocks the first start ("Apple could not verify…"). Open Rustcord once, then go to System Settings →
Privacy & Security and click **Open Anyway** next to the Rustcord message. Since macOS 15,
right-click → Open no longer skips the check. On macOS 14 and older, right-click Rustcord in
Applications → **Open** → **Open** also works. In Terminal,
`xattr -dr com.apple.quarantine /Applications/Rustcord.app` does the same.

The app is only ad-hoc signed, so macOS may ask again for the microphone and the keychain (the
saved login) after each update.

Closing the window keeps Rustcord in the menu bar. Quit it from the menu bar icon or with
Cmd+Q. "Open Rustcord when I log in" is on by default. It adds a login item in
`~/Library/LaunchAgents/io.github.r0sc.rustcord.plist`, and macOS shows a notice when it is
added. To uninstall, turn that off in Settings → macOS settings, quit Rustcord and move it from
Applications to the Trash.

### Updates

Installed copies update themselves from this repository's releases.

- Rustcord checks for a new version when it starts and every 6 hours while it runs, also while
  it waits in the tray. The start never waits for the network.
- A new version found right after the start, before you click or type, is installed at once
  behind an update screen, and Rustcord restarts into it. Otherwise it downloads in the
  background and **Update ready** appears in the title bar. Click it to restart now, or the next
  start installs it.
- Settings → Windows settings (Linux settings, macOS settings) → Updates shows the current version
  and has **Check for updates** and **Install updates automatically**, which is on by default. With
  it off, Rustcord still checks, but downloads and installs nothing until you click **Update
  available**. The automatic check itself has no switch.
- `.deb` installs download the new package. **Install** then runs `apt-get install` through
  `pkexec`, which asks for your password. Without `pkexec`, Rustcord shows where it saved the
  `.deb`.
- On macOS the app updates itself only where it may write: `/Applications` (as an
  administrator) or `~/Applications`.

After 10 minutes hidden in the tray, Rustcord installs a downloaded update and restarts hidden,
but not during a call or a screen share. On macOS it waits for the next start or a click
instead. A copied exe, a build from source or a copy started with `RUSTCORD_HOME` only shows
**Update available**, which opens the release page. Failed updates and the other details are in
[`docs/UPDATER_DESIGN.md`](UPDATER_DESIGN.md).

Privacy: the check downloads `latest.json` and `latest.json.sig` from github.com, and a package
from GitHub's download servers when there is one. GitHub sees your IP address and the user agent
`Rustcord/<version>` every 6 hours. Nothing else is sent: no Discord token, cookie, header or
other personal data.

### Verifying downloads

Every release has `SHA256SUMS` with the SHA-256 of each file in it: compare with
`Get-FileHash Rustcord-Setup-<version>.exe` (PowerShell), `sha256sum -c SHA256SUMS
--ignore-missing` (Linux) or `shasum -a 256 <file>` (macOS).

The update feed `latest.json` names the newest version and, per system, the package's URL,
SHA-256 and size. It is signed with Ed25519 (`latest.json.sig`, base64); the public key is
[`assets/update-signing.pub`](../assets/update-signing.pub), built into the app. Rustcord checks
the signature before it reads anything in the file, accepts only newer versions from this
repository's release downloads, and checks the size and SHA-256 before it uses a download. To
check the signature yourself with OpenSSL 3 (bash):

```bash
{ printf '\x30\x2a\x30\x05\x06\x03\x2b\x65\x70\x03\x21\x00'; base64 -d update-signing.pub; } > pub.der
base64 -d latest.json.sig > latest.json.sig.bin
openssl pkeyutl -verify -pubin -keyform DER -inkey pub.der -rawin -in latest.json -sigfile latest.json.sig.bin
```

## Logging in

The login screen has three tabs:

- QR code (the default): open the Discord mobile app → Settings → Scan QR Code, scan the code
  and confirm on the phone. Each code lives about two minutes. After that, click *New code*;
  Rustcord never retries on its own.
- Email: an e-mail address or phone number (`+49…`) and the password. If the account uses
  two-factor authentication, Rustcord then asks for a code from the authenticator app, an SMS
  code (*Send SMS* first) or one of the backup codes.
- Token: paste an account token. The tab explains where to find it.

Discord asks for a captcha for logins it finds unusual and after many sign-in attempts. On
Windows and macOS, Rustcord then shows Discord's hCaptcha in the sign-in card, under the
password or 2FA code field. After you solve it, Rustcord sends the same login again with the
result, and *Cancel* ends the attempt. A picture challenge covers the window until you finish it
or click beside it. The captcha only talks to hCaptcha, never to Discord, and its temporary
profile is deleted afterwards. `docs/AUTH_NOTES.md` has the details and the origin it runs
under.

Limits:

- Rustcord never solves or bypasses a captcha. It shows Discord's captcha and passes your answer
  on, and Discord can still refuse an answer given in Rustcord. The QR code and token tabs do not
  depend on the captcha.
- On Linux, and on Windows without the WebView2 runtime, Rustcord cannot show the captcha. It
  says so, and more attempts do not help. Wait a while, use the token tab, or sign in once in the
  official app.
- Accounts whose only 2FA method is a security key or passkey, and Discord's "new login
  location" checks (e-mail link or SMS), need the QR code or one login in the official app.
- Every login attempt is one click. Rate limits are shown ("Wait N s") and never retried
  automatically.

What is stored: only the resulting session token, and only with *Stay signed in*
checked (in the OS credential store, see [Files and settings](#files-and-settings)). The password
and 2FA code are never written to disk or logs and are not shown in error messages. Rustcord
wipes its own copies from memory after sending them. The QR login uses a new RSA key per code
that only lives in memory.

## Files and settings

| What | Windows | Linux | macOS |
|---|---|---|---|
| Config (`settings.toml`) | `%APPDATA%\Rustcord\config\` | `~/.config/rustcord/` | `~/Library/Application Support/Rustcord/` |
| Themes (`*.toml`) | `…\config\themes\` | `…/themes/` | `…/themes/` |
| Local profile overrides | `…\config\overrides\` (`overrides.toml` and image copies) | `…/overrides/` | `…/overrides/` |
| Cache (snapshot, images) | `%LOCALAPPDATA%\Rustcord\cache\` | `~/.cache/rustcord/` | `~/Library/Caches/Rustcord/` |
| When each server was last opened (`last_opened.toml`, for Clean up servers; this device only) | `…\config\last_opened.toml` | `…/last_opened.toml` | `…/last_opened.toml` |
| Unsent message drafts (`drafts-<user id>.json`, text only; deleted on logout) | `…\cache\drafts-<id>.json` | `~/.cache/rustcord/drafts-<id>.json` | `~/Library/Caches/Rustcord/drafts-<id>.json` |
| Updates (downloads, `state.toml`) | `%LOCALAPPDATA%\Rustcord\cache\update\` | `~/.cache/rustcord/update/` | `~/Library/Caches/Rustcord/update/` |
| Discord's device cookies and the logged-out fingerprint (`device.json`, kept across restarts and logouts; owner-only on Linux and macOS) | `…\config\device.json` | `…/device.json` | `…/device.json` |
| Login tokens | Windows Credential Manager (`user-token.Rustcord` for the open account, `account-token-<user id>.Rustcord` per saved account) | Secret Service | Keychain |
| Saved accounts (`accounts.json`, names and avatars, no tokens) | `…\config\accounts.json` | `…/accounts.json` | `…/accounts.json` |
| DeepL key (Translate plugin) | Windows Credential Manager (generic credential `deepl-api-key.Rustcord`) | Secret Service | Keychain |
| Added games, saved games list | `…\config\games.json`, `…\cache\detectable.tsv` | `…/games.json`, `~/.cache/rustcord/detectable.tsv` | `…/games.json`, `~/Library/Caches/Rustcord/detectable.tsv` |
| Installed app (setup) | `%LOCALAPPDATA%\Programs\Rustcord\` | `/usr/bin/rustcord` (.deb), `~/.local/bin/rustcord` (install.sh) | `/Applications/Rustcord.app` |
| Start at sign-in | `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, value `Rustcord` | `~/.config/autostart/rustcord.desktop` | `~/Library/LaunchAgents/io.github.r0sc.rustcord.plist` |

The token is never written to a file or a log. Logging out deletes it from the credential
store and deletes the cache. `RUSTCORD_HOME=<dir>` moves config and cache to `<dir>/config`
and `<dir>/cache` (portable mode).

### settings.toml

Written by the settings page; all keys are optional.

```toml
theme = "Nightshade"          # built-in name or the name of a theme in the themes folder
desktop_notifications = true
send_read_acks = true         # mark viewed channels read on your account (syncs other devices)
show_member_list = true
animate_others = "hover"      # "always" or "hover": animated avatars and emoji of others
minimize_to_tray = true       # × hides the window to the notification area (Quit is in the tray menu)
auto_update = true            # install updates automatically (the check runs either way)
# [sounds]                    # Notifications > Sounds
# enabled = true
# volume = 70                 # percent, 0-100
# off = ["mention"]           # sounds switched off (message, mention, incoming_ring, join, ...)
# [keyword_alerts]            # Notifications > Keyword alerts
# everywhere = true           # false: only `places` (server or channel ids)
# places = ["123"]
# [[keyword_alerts.keywords]]
# text = "release"
# whole_word = true
# [[hidden_words]]           # Content & social > Hidden words (messages fold into one line)
# text = "spoilerword"
# whole_word = true
# [[custom_names]]            # Edit name (this device only)
# id = "123"                  # their user id
# name = "Ali"
# tag = "work"
# color = 4886754             # 0xRRGGBB
# [[saved]]                   # Inbox > Saved: ids only, the text loads when shown
# owner = "123"               # your user id
# channel_id = "456"
# message_id = "789"
# remind_at = 1800000000      # optional reminder (Unix seconds)
# [quiet_hours]               # Notifications > Quiet hours
# enabled = false
# days = 127                  # bit 0 Monday .. bit 6 Sunday
# start = 1320                # minutes after midnight (22:00)
# end = 420                   # 07:00
# paused_until = 1800000000   # set by the tray / account menu pause (Unix seconds)
# client_build_number = 0     # optional: sent in the client properties
# system_locale = "en-US"
```

## Themes

Rustcord has three built-in themes: **Nightshade** (the default), **Lilac** and **High
Contrast**. Create your own in Settings → Appearance (live preview, *Save as…*, *Import…*,
*Export…*) or put a file into the themes folder:

```toml
name = "Forest Night"
dark = true

[colors]
background = "#16201b"        # message area
sidebar = "#111915"           # channel / DM list
guild_bar = "#0b110e"         # server icon column
surface = "#1f2b25"           # inputs, embeds, popups
text = "#e3efe7"
text_muted = "#93a89b"
accent = "#5fbf7a"
accent_text = "#08140c"       # text drawn on the accent color
message_hover = "#1b2620"
mention_highlight = "#23402c"
link = "#8fd0ff"
danger = "#ef6b5f"
code_background = "#0f1612"

[font]
ui_font = 'C:\Windows\Fonts\georgia.ttf'   # empty = built-in
mono_font = 'C:\Windows\Fonts\consola.ttf' # empty = built-in
size = 17.0

[layout]
corner_radius = 12.0
compact = false               # true = compact rows without avatars
```

Colors are `#rrggbb` or `#rrggbbaa`. Font paths must be local files. The old built-in theme
names Ember Dark and Paper Light still load, as Nightshade and Lilac.

