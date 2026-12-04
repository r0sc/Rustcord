# Development

Building, the code and design notes, and releasing. The [README](../README.md) has the overview.

## Build

Requirements:

- Rust stable, 1.95 or newer.
- Windows: the MSVC build tools (Visual Studio Build Tools with "Desktop development with C++").
- Linux: a C and C++ compiler, `pkg-config` and the ALSA and OpenSSL development packages. On
  Debian and Ubuntu: `sudo apt install build-essential pkg-config libasound2-dev libssl-dev`.
- macOS: the Xcode command line tools (`xcode-select --install`).

```bash
cargo build --release
```

The binary is `target/release/rustcord` (`rustcord.exe` on Windows, which embeds
`assets/rustcord.ico` via `build.rs`). Run the tests with:

```bash
cargo test
```

If the project lives in a very deep folder, the MSVC linker can fail with `LNK1104` because
of the 260-character path limit. Build into a short target directory instead:

```powershell
$env:CARGO_TARGET_DIR = 'C:\rc-target'; cargo build --release   # PowerShell
```

```bash
CARGO_TARGET_DIR='C:/rc-target' cargo build --release            # Git Bash
```

The binary is then at `C:\rc-target\release\rustcord.exe`.

The Linux and macOS packages:

```bash
bash scripts/build-linux.sh   # on Linux (needs dpkg-deb): dist/rustcord_<version>_amd64.deb and dist/rustcord-<version>-linux-x86_64.tar.gz
bash scripts/build-macos.sh   # on a Mac: dist/Rustcord-<version>-macos-universal.dmg and .app.tar.gz (both architectures, ad-hoc signed)
```

`.github/workflows/release.yml` builds all three systems on GitHub. It never runs on pushes or
pull requests. Start it under Actions → release → Run workflow to get the packages as workflow
artifacts; "check_only" runs only fmt, clippy and the tests. Pushing a tag `v<version>` that
matches the version in `Cargo.toml` also creates a draft release with the packages, the signed
update feed and `SHA256SUMS`, to publish by hand (see [Releasing](#releasing)).

The app icons are made from `assets/logo.svg` and `assets/logo-small.svg`. `logo-small.svg` is
the same R-bubble, drawn larger, for sizes up to 32 px. `assets/logo-mono.svg` is the flat
one-color mark without the tile, and `logo_mark` in `src/ui/sidebar.rs` paints the in-app vector
copy. After editing the SVGs, regenerate the icons with this command, which uses the dev-only
dependency `resvg`:

```bash
cargo run --example export_icons
```

## Performance

| Window visible (GL context ready) | First frame (cached UI) | RAM (working set) | Idle CPU |
|---|---|---|---|
| 183 ms | 199 ms | 96.0 MB (87.0 MB private) | 0 % |

Measured with a release build on a Ryzen 7 5825U with Windows 11, median of 5 runs, offline with
cached data for 3 servers and DMs. No network images were loaded. With a live connection,
avatars and attachments add to RAM; textures are capped at a 12 MB budget and evicted when
unused.


## Code and design notes

The Gateway client handles heartbeats, zombie detection, resume, reconnect backoff and
zlib-stream compression. REST requests follow the per-bucket and global rate limits and honor
`retry_after`.

- `docs/ARCHITECTURE.md`: module layout (`gateway/`, `api/`, `cache/`, `ui/`, `theme/`,
  `assets/`), data flow, rules and test hooks (`RUSTCORD_OFFLINE`, `RUSTCORD_SCREENSHOT`, …).
- `docs/PROTOCOL_NOTES.md`: the user-API protocol details the client implements.
- `docs/AUTH_NOTES.md`: the password, 2FA and QR login (remote auth v2) protocol.
- `docs/EGUI_0_37_NOTES.md`: egui 0.37 API notes.
- `docs/FEATURES_NOTES.md`: endpoints and events for chat, social, account and server features.
- `docs/VOICE_NOTES.md`, `docs/VOICE_DESIGN.md`, `docs/VIDEO_DESIGN.md`: the voice and video
  protocol (including DAVE) and the `src/voice/` engine.
- `docs/CHAT_ESSENTIALS_DESIGN.md`, `docs/SOCIAL_DESIGN.md`, `docs/ACCOUNT_SERVER_DESIGN.md`,
  `docs/SOCIAL_UI_DESIGN.md`: backend contracts and UI hook-up per feature block.
- `docs/DESIGN.md`: the design spec for the UI.
- `docs/MEDIA_DESIGN.md`: the inline video player and the media viewer.
- `docs/QUESTS_NOTES.md`: quests, the video progress rule and why play and stream quests are not
  advanced.
- `docs/UPDATER_DESIGN.md`: the self-updater, with the feed, signature, install per system and
  test hooks.
- `docs/RELEASING.md`: the update signing key, key rotation and repository hardening.
- `scripts/readme-shots.py`: retakes the README screenshots from the offline fixture (Windows):
  `python -I scripts/readme-shots.py --exe <rustcord.exe> [--avatar <picture>]`.

## Releasing

1. Set `version` in `Cargo.toml` (plain `X.Y.Z`, higher than the last release), run
   `cargo build` so `Cargo.lock` follows (CI builds with `--locked`), and commit both.
   In the same commit, clear the `next` flags in `site/plugins.json` and the "Next release"
   chips in `site/index.html`, and retake `docs/screenshots/` if the app changed.
2. Tag it with the same version and push the commit and the tag:
   `git tag v0.1.1 && git push origin main v0.1.1`.
3. The release workflow builds the three systems and writes `latest.json` with
   `scripts/make-update-manifest.py`. It signs the feed with the repository secret
   `RUSTCORD_UPDATE_SIGNING_KEY` and verifies the signature against `assets/update-signing.pub`;
   a missing or wrong key fails the run. Then it adds `SHA256SUMS` and creates a **draft**
   release.
4. Check the draft: the four packages from [Download](../README.md#download), the `.app.tar.gz`,
   `latest.json` (its `version` and the four URLs point at this tag), `latest.json.sig` and
   `SHA256SUMS`. Then publish it. Installed copies pick it up within 6 hours
   (`releases/latest` ignores drafts and prereleases, so only a published release counts).

Creating, rotating and replacing the signing key is described in
[`docs/RELEASING.md`](RELEASING.md).

