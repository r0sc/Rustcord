<p align="center">
  <img src="assets/logo.svg" width="112" alt="Rustcord logo">
</p>

<h1 align="center">Rustcord</h1>

<p align="center">
  An unofficial desktop client for Discord, written in Rust.<br>
  Native on Windows, Linux and macOS, with its own glass design.
</p>

<p align="center">
  <a href="https://getrustcord.netlify.app/">Website</a> ·
  <a href="#download">Download</a> ·
  <a href="docs/FEATURES.md">Features</a> ·
  <a href="docs/GUIDE.md">Guide</a> ·
  <a href="https://github.com/r0sc/Rustcord/issues">Issues</a>
</p>

<p align="center">
  <img alt="Status: beta" src="https://img.shields.io/badge/status-beta-a42bea">
  <a href="https://github.com/r0sc/Rustcord/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/r0sc/Rustcord?label=release&color=2ccbb6"></a>
  <a href="https://github.com/r0sc/Rustcord/releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/r0sc/Rustcord/total?color=2ccbb6"></a>
  <img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-a39cb6">
</p>

<p align="center">
  <img src="docs/screenshots/main.png" width="860" alt="Rustcord in its own design: glass panes over a purple and teal aurora, the Rust Workshop server's #general chat, and the member list with activity cards for Alice playing Factorio, Bob playing Celeste and Cara listening to Spotify">
</p>

> [!WARNING]
> Logging in with a third-party client breaks Discord's Terms of Service and can get the account
> banned. Use Rustcord at your own risk. It automates nothing and keeps to Discord's rate limits.
> Your activity shows "Playing Rustcord" until you turn it off in Settings → Activity privacy.
> Rustcord is not affiliated with Discord.

Rustcord is in beta and was written almost entirely with AI coding tools (Claude Code). Linux and
macOS have had the least testing. Please report bugs as a
[GitHub issue](https://github.com/r0sc/Rustcord/issues).

## What it does

- **Chat:** threads, forums, polls, slash commands and app buttons, each only on your click.
- **Voice and video:** calls with DAVE end-to-end encryption, camera and screen share.
- **Ctrl+K:** jump anywhere, or type `>` to set your status, join voice or mute.
- **Plugins:** 55 built in, modeled on Vencord's, including Spotify controls with synced lyrics.
- **Two designs:** Rustcord's glass and aurora, or Discord's classic layout.
- **Light:** first frame in 0.2 s, 96 MB RAM, 0 % CPU when idle ([measured](docs/DEVELOPMENT.md#performance)).

The full list is in [docs/FEATURES.md](docs/FEATURES.md).

<table>
  <tr>
    <td><img src="docs/screenshots/stream.png" alt="The Lounge voice channel: Cara's live stream of Red Eclipse fills the stage, with Alice, Bob, Cara, dan_ops and rosc in the tiles below"></td>
    <td><img src="docs/screenshots/spotify.png" alt="The Spotify player above the user panel with its lyrics tab open on the demo song &quot;Rewriting it in Rust&quot; by Ferris and the Crabs"></td>
  </tr>
  <tr>
    <td align="center">Voice with a live stream</td>
    <td align="center">Spotify with synced lyrics</td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/palette.png" alt="Ctrl+K with &quot;>&quot; typed: actions to set the status to Idle, Do not disturb or Invisible, join Lounge, mute the microphone, deafen and mute this server"></td>
    <td><img src="docs/screenshots/classic.png" alt="The same #general chat in the Discord design, with flat columns"></td>
  </tr>
  <tr>
    <td align="center">Ctrl+K actions</td>
    <td align="center">The Discord design</td>
  </tr>
</table>

<sub>Offline demo data, signed in as rosc. The other people, servers and messages are made up.</sub>

## Download

The [website](https://getrustcord.netlify.app/) picks the file for your system. All files are on
the [latest release](https://github.com/r0sc/Rustcord/releases/latest).

| System | File |
|---|---|
| Windows, 64-bit | `Rustcord-Setup-<version>.exe` |
| Debian, Ubuntu, Mint, 64-bit x86 | `rustcord_<version>_amd64.deb` |
| Any Linux, 64-bit x86, glibc 2.35+ | `rustcord-<version>-linux-x86_64.tar.gz` |
| macOS 11+, Apple silicon and Intel | `Rustcord-<version>-macos-universal.dmg` |

The Windows setup is not code-signed and the macOS app is not notarized, so the first start needs
one extra click. The [guide](docs/GUIDE.md) covers that, updates, logging in, files and themes.
To build it yourself, see [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).

## Star history

<a href="https://www.star-history.com/#r0sc/Rustcord&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=r0sc/Rustcord&type=Date&theme=dark">
    <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=r0sc/Rustcord&type=Date">
    <img alt="Star history of r0sc/Rustcord" src="https://api.star-history.com/svg?repos=r0sc/Rustcord&type=Date">
  </picture>
</a>

## Credits

- The plugins do what [Vencord](https://github.com/Vendicated/Vencord)'s plugins (GPL-3.0) do.
  They are re-implemented in Rust, and no Vencord code, keys or assets are included.
- UI font of the Rustcord design: Archivo by Omnibus-Type, SIL Open Font License 1.1 (`site/fonts/OFL.txt`).
- The screenshots use the files in `docs/screenshot-assets/`, which keep their own licenses
  (`scripts/readme-shots.py` retakes them).
  - The live stream shows one frame of
    [Red Eclipse 1,5 Gameplay 1](https://commons.wikimedia.org/wiki/File:Red_Eclipse_1,5_Gameplay_1.webm)
    by Premitre, licensed [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/), via
    Wikimedia Commons (a still frame, scaled).
  - Avatars from Wikimedia Commons, cropped and scaled. Alice:
    [Cat face in sunlight](https://commons.wikimedia.org/wiki/File:Cat_face_in_sunlight_%28Unsplash%29.jpg)
    by Alicja Koczaska (CC0). Bob: [Crab Nebula](https://commons.wikimedia.org/wiki/File:Crab_Nebula.jpg)
    by NASA, ESA, J. Hester and A. Loll (public domain). Cara:
    [Neon streets](https://commons.wikimedia.org/wiki/File:Neon_streets_%28Unsplash%29.jpg) by
    JINDONG H (CC0). dan_ops:
    [Portrait of a labrador retriever](https://commons.wikimedia.org/wiki/File:Portrait_of_a_labrador_retriever.jpg)
    by Dktue (CC0).
  - The avatar of the account rosc is not part of the repository.

## License

MIT, see [LICENSE](LICENSE).

The Rustcord logo (`assets/`) is original to this project and does not use Discord's logo,
wordmark or brand colors. Discord's UI font (gg sans) is not part of this repository; it is
only downloaded at runtime.
