<div align="center">

<img src="icons/128x128.png" alt="Auralis" width="88" height="88" />

# Auralis

**One player for all your music services, on Windows**

Word-by-word lyrics · Liquid-glass UI · Eight sources, switch any time

<p>
  <a href="https://github.com/Valiumlove/Auralis/releases">
    <img src="https://img.shields.io/github/v/release/Valiumlove/Auralis?style=flat-square&color=FA233B&label=Release" alt="Latest Release" />
  </a>
  <img src="https://img.shields.io/badge/Platform-Windows%2010%20%2F%2011%20x64-0078D4?style=flat-square" alt="Windows 10/11 x64" />
  <img src="https://img.shields.io/badge/Engine-Rust%20%2B%20Direct2D%20%2F%20DComp-18181B?style=flat-square" alt="Rust + Direct2D / DComp" />
  <img src="https://img.shields.io/badge/i18n-%E7%AE%80%E4%BD%93%20%7C%20%E7%B9%81%E9%AB%94%20%7C%20EN%20%7C%20%E6%97%A5%E6%9C%AC%E8%AA%9E%20%7C%20%ED%95%9C%EA%B5%AD%EC%96%B4-6366F1?style=flat-square" alt="5 UI Languages" />
  <a href="LICENSE">
    <img src="https://img.shields.io/badge/License-MIT-22C55E?style=flat-square" alt="MIT License" />
  </a>
</p>

<p>
  <a href="README.md">简体中文</a> · <strong>English</strong>
</p>

<img src="docs/screenshots/home-light.png" alt="Auralis light mode" width="96%" />

</div>

---

## What is this

Auralis is a desktop music player for Windows, built around one simple idea: your music is scattered across several services, so why keep several clients open?

NetEase Cloud Music, QQ Music, Kugou, Bilibili, local files and NAS, Spotify, and Apple Music all share one interface and one playback queue. Switch the source in Settings, and your playlists can even be copied across services. Auralis is written in Rust and draws its interface directly with Direct2D — no embedded web views — so it starts fast, stays light, and keeps up with high-refresh-rate displays.

> [!WARNING]
> This is v0.1.2, an early release. Expect rough edges and bugs. The project is maintained by an individual with no promised update schedule. Your credentials are stored only on your own machine.

---

## Screenshots

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/lyrics.png" alt="Word-by-word lyrics" width="100%" />
      <br />
      <sub><b>Word-by-word lyrics</b> · The line being sung lights up while the rest blur back; Traditional and Simplified lines side by side, background tinted from the cover</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/visualizer.png" alt="Audio visualizer" width="100%" />
      <br />
      <sub><b>Audio inspector & visualizer</b> · Spectrogram, FFT spectrum, sound-field plot and oscilloscope on one screen; this track also passed the lossless check (98% confidence)</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/home.png" alt="Home" width="100%" />
      <br />
      <sub><b>Home</b> · Top picks, chart playlists and top albums in sections, with the liquid-glass player bar floating over every page</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/settings.png" alt="Settings" width="100%" />
      <br />
      <sub><b>Settings</b> · All eight sources in one row, plus language, quality, the liquid-glass toggle and window corner radius</sub>
    </td>
  </tr>
</table>

---

## Highlights

**Lyrics take centre stage**
- Word-by-word sync for YRC, TTML and LRC, with glow emphasis and smooth line scrolling
- Flowing background tinted from the cover art; lyric offset fine-tuning, immersive mode, local lyric import and translation toggle

**A hand-drawn interface**
- Liquid-glass look rendered in real time — translucency, refraction and highlights are computed, not textured
- Three theme modes — Follow system / Light / Dark — with a smooth 200 ms crossfade; the light palette layers with shadows and hairline borders, and text over cover art stays readable
- Borderless window with adjustable corner radius; five UI languages (Simplified Chinese, Traditional Chinese, English, Japanese, Korean) applied on the next frame

**Sound, taken seriously**
- WASAPI output with native decoding for the main sources, Hi-Res / lossless supported
- Five visualizer views, per-page frame-rate settings, and an idle mode that sleeps to save resources

**Your playlists, unified**
- Copy playlists between services with per-track smart matching
- Listening history, recent plays and daily picks sync with your accounts

**Bring your own sources**
- Import LX-compatible third-party source scripts (local file or URL): when a native backend can't provide a playable link, Auralis falls back to them automatically
- Quality follows your setting; if a source doesn't offer that tier, playback uses a tier the source declares available; sources can be enabled, updated or removed, and the app bundles no third-party scripts

---

## Supported sources

Switch in **Settings → Playback backends & sources**:

| Source | Notes |
| :--- | :--- |
| **NetEase Cloud Music** | QR or Cookie sign-in; daily picks, Personal FM, Heartbeat Mode, Listen Together, listening charts |
| **QQ Music** | QR or Cookie sign-in; Daily 30, top charts, radio, paged library sync |
| **Kugou Music** | QR or Cookie sign-in; recommendations, charts, playlists and search |
| **Local & NAS** | Local folders, SMB shares, WebDAV, Subsonic / Navidrome |
| **Bilibili Audio** | QR sign-in; music-zone picks, watch history, Watch Later, multi-part collections — audio playback only |
| **Spotify** | Recommendations, playlists, albums, artist pages and live lyrics |
| **Apple Music (native)** | Works with the Microsoft Store Apple Music app, lossless included; built-in diagnostics |
| **External SMTC takeover** | Takes over other players' system media sessions and applies Auralis lyrics and visuals |
| **Custom sources** | Import LX-compatible third-party source scripts under Settings → Music Services · Source Management, as fallback resolution for the native backends; no scripts are bundled |

> Cross-source library upload and the Spotify backend are still being polished and may hit bugs or rate limits. Reports are welcome.

---

## Download & install

Grab the latest installer (e.g. `Auralis-Setup-v0.1.2-x64.exe`) from [GitHub Releases](https://github.com/Valiumlove/Auralis/releases) and run it.

- Silent install: `Auralis-Setup-v0.1.2-x64.exe --silent [--dir="C:\Path\To\Auralis"]`
- Uninstall: Windows "Installed apps", or `Uninstall-Auralis.exe` in the install folder

**Requirements**: Windows 10 / 11 (64-bit); a Direct3D 11 capable GPU (software fallback included).

---

## Before you start

**Other sources**: just install, open, and sign in. NetEase, QQ, Kugou and Bilibili need no extra software.

**Apple Music (native)** needs a one-time setup:
1. Install the official Apple Music app from the Microsoft Store and sign in with a subscribed Apple ID
2. Play any track in that app and confirm you hear sound
3. Back in Auralis, pick the Apple Music (native) backend in Settings

**If the Store Apple Music app skips every track with no sound** (common on PCs that have used certain iOS signing tools): open Auralis **Settings → Playback diagnostics & DRM repair** for a one-click check and fix, no admin rights needed.

**Signing in** (each source has its own page in Settings):
- NetEase: QR code, or paste a Cookie
- QQ Music: QR code, or paste a browser Cookie (must include `uin` and `qm_keyst`)
- Kugou: QR code, or paste a Cookie

All credentials and caches live only in your local user directory. Nothing is uploaded, and neither the repository nor the installer contains any personal data.

---

## Building from source

You need a Rust toolchain (MSVC or GNU; GNU needs MinGW-w64 with `windres` on PATH).

```powershell
cargo test --locked --release --lib --bin Auralis -- --test-threads=1
cargo build --locked --release --bin Auralis
cargo build --locked --release --manifest-path installer\Cargo.toml --bin Auralis-Setup
```

The app lands at `target/release/Auralis.exe`, the installer at `installer/target/release/Auralis-Setup.exe`.

---

## Community & Feedback

- **Telegram Group**: [AuralisPlayer](https://t.me/AuralisPlayer)
- **Bug Reports & Feature Requests**: [GitHub Issues](https://github.com/Valiumlove/Auralis/issues)

---

## Usage notice

- This app is for personal study and technical research only. Do not use it for commercial purposes.
- This app does not bundle, host or distribute any music content or third-party source scripts. Everything you hear comes from the platform accounts you sign in with yourself; copyrights belong to the platforms and their rights holders.
- You use your own platform accounts (including any membership you have paid for). Please follow each platform's terms of service; how your account is used, and the consequences, are your own responsibility.
- Custom source scripts are imported by you; their content, availability and compliance are the responsibility of their authors and of you, not of this app.
- Names such as NetEase Cloud Music, QQ Music, Kugou Music, Bilibili, Spotify and Apple Music are trademarks of their respective owners. They appear here only to state what this app is compatible with, and do not imply any affiliation, licence or partnership with those platforms.
- If you are a rights holder and believe this project infringes your rights, please contact me via GitHub Issues and I will deal with it promptly once verified.

## License

Released under the [MIT License](LICENSE). Third-party component and font licenses are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
