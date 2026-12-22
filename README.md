# Watchkitty (Multiplatform)

A native multiplatform YouTube client powered by a single shared Rust core (`crates/watchkitty-core`):

| Platform | UI & Player | Minimum Version / ABIs |
| --- | --- | --- |
| **Windows** | Iced 0.14 + `libmpv2` (`wgpu` shader) | Windows 10/11 (`x86_64-pc-windows-gnu`) |
| **Linux** | Iced 0.14 + `libmpv2` (`wgpu` shader) | X11 / Wayland (`x86_64`, `aarch64` with system `libmpv`) |
| **Android (old & new phones)** | Native Android Views + Media3 ExoPlayer (`MediaCodec`) over Rust JNI (`libwatchkitty_core.so`) | **API 21+ (Android 5.0 Lollipop through Android 16)** — `armeabi-v7a` (32-bit old phones), `arm64-v8a` (64-bit modern phones), `x86_64` (emulators) |
| **Android TV / Google TV** | Dedicated `tv` flavor (`com.watchkitty.app.tv`) with `LEANBACK_LAUNCHER`, TV banner, D-pad focus highlights, remote media keys, and automatic TV sizing | API 21+ (`armeabi-v7a`, `arm64-v8a`, `x86_64`) |

No Electron, Node.js, Python, WebView frontend, or official YouTube UI is used.

## Architecture

```text
Watchkitty/
├── Cargo.toml                 # Workspace root + Windows/Linux desktop binary (`watchkitty`)
├── build.rs                   # Cross-platform libmpv discovery (Windows, Linux pkg-config, macOS)
├── crates/
│   ├── watchkitty-core/       # Pure cross-platform Rust core (NO iced/libmpv/wgpu)
│   │   └── src/               # config, models, database (SQLx SQLite), cache (moka), downloader,
│   │                          # sponsorblock, adblock (Brave adblock-rust), youtube (innertube-rs)
│   └── watchkitty-jni/        # cdylib `libwatchkitty_core.so` JSON JNI bridge for Android & Android TV
├── src/                       # Desktop Iced 0.14 + libmpv2 app (Windows & Linux)
├── android/                   # Android & Android TV Gradle project (phone + tv flavors, minSdk 21, targetSdk 35, Media3 1.5.0)
├── scripts/
│   ├── build-android.ps1      # Windows -> builds armeabi-v7a / arm64-v8a / x86_64 .so + phone/tv APKs
│   ├── build-android.sh       # Linux/macOS -> same
│   └── build-linux.sh         # Linux desktop test + release tarball
└── .github/workflows/         # CI + multiplatform GitHub Release workflows
```

## Features

- **YouTube InnerTube (`innertube-rs` + embedded QuickJS decipher engine):** video/channel/playlist search (cancellable), video metadata, descriptions, captions, related videos, channel pages, playlists, adaptive video + separate audio pairing, expired URL detection & one-shot refresh.
- **Background Play:**
  - *Desktop:* persistent bottom mini-player bar continues playback while browsing Home, Search, History, Channels, Downloads, and Settings.
  - *Android / TV:* shared `PlayerHolder` + `BackgroundPlaybackService` foreground notification (`-10s`, Play/Pause, `+10s`, Stop) keeps audio playing across apps and screen-off.
- **In-Player Audio-Only Data-Saver Mode:**
  - Resolves strictly `QualityPreset::AudioOnly` so **only the audio stream URL is fetched and played — zero video stream bytes are downloaded**.
  - On desktop, `libmpv` also disables video decoding (`vid=no`) when active.
- **Download Options (`Video + Audio`, `Video only`, `Audio only`):**
  - Streaming async downloader tracked in SQLite (`downloads` table) with a dedicated **Downloads** tab.
  - Desktop muxes adaptive video + audio when `ffmpeg` is on `PATH` (otherwise keeps both tracks cleanly).
  - Android muxes adaptive MP4 + M4A natively via `MediaExtractor` / `MediaMuxer` (API 18+, no `ffmpeg` binary required).
- **Customizable Player Gestures:**
  - Configure double-tap left/center/right, seek step (`5/10/15/30s`), long-press (`2x speed burst`), vertical swipe left/right (`Volume` / `Brightness` / `Disabled`), horizontal swipe (`Seek` / `Disabled`), and desktop scroll wheel (`Volume` / `Seek` / `Speed`).
- **SponsorBlock:** k-anonymous 4-char SHA-256 hash-prefix lookup, all 8 categories, auto-skip + manual skip + seekbar segment markers, segment submission API.
- **Ad & Privacy Filtering (`adblock-rust`):** EasyList, EasyPrivacy, custom filter-list subscriptions, custom rules, live request/block counters. Clearly distinguishes network-level blocking from stream-embedded ads.
- **Local SQLite persistence (SQLx):** watch history, saved videos, subscriptions, playback progress, downloads, user preferences, SponsorBlock category prefs, filter lists. No account required.
- **Caching (`moka`):** thumbnails, metadata, search results, stream bundles, SponsorBlock segments.

## Releases

Prebuilt artifacts are published on the [GitHub Releases page](https://github.com/SmarakDA5/Watchkitty/releases):

- `watchkitty-windows-x86_64.zip` — Windows desktop binary + `libmpv-2.dll`
- `watchkitty-linux-x86_64.tar.gz` — Linux desktop binary (requires system `libmpv`)
- `watchkitty-android-universal.apk` — Android phones (all ABIs: `armeabi-v7a`, `arm64-v8a`, `x86_64`)
- `watchkitty-android-arm64-v8a.apk` — Modern 64-bit Android phones
- `watchkitty-android-armeabi-v7a.apk` — Older 32-bit Android phones (API 21+)
- `watchkitty-android-x86_64.apk` — x86_64 Android tablets / emulators
- `watchkitty-android-tv.apk` — Android TV / Google TV (`com.watchkitty.app.tv`, Leanback launcher, D-pad remote)

Release APKs are signed with a standard sideloadable debug key so you can install them directly via `adb install -r` or a file manager.

## Building from Source

### Windows Desktop

1. Install **Rust stable** (`x86_64-pc-windows-gnu`), **MSYS2 UCRT64 GCC/ar** (`C:\msys64\ucrt64\bin`), and extract `mpv-dev-x86_64-*.7z` (`shinchiro/mpv-winbuild-cmake`) into `third_party/libmpv/`.
2. Run:
   ```powershell
   $env:PATH = "C:\msys64\ucrt64\bin;$env:USERPROFILE\.cargo\bin;$env:PATH"
   cargo test --test core_tests
   cargo test --test live_e2e -- --ignored --nocapture
   cargo build --release --bin watchkitty
   ```

### Linux Desktop (X11 / Wayland)

```bash
sudo apt install build-essential pkg-config libmpv-dev libfontconfig1-dev \
  libfreetype6-dev libx11-dev libxkbcommon-dev libwayland-dev libgl1-mesa-dev
bash scripts/build-linux.sh
```

### Android (API 21+ Old & New Phones) & Android TV

Prerequisites:
- Rust targets: `rustup target add armv7-linux-androideabi aarch64-linux-android x86_64-linux-android`
- Android SDK (`platforms;android-35`) + NDK r28+ (`ANDROID_HOME`, optional `ANDROID_NDK_HOME`)
- Gradle 9.1+ (or open `android/` in Android Studio)

Windows PowerShell:
```powershell
powershell -NoProfile -ExecutionPolicy Bypass -Command "& '.\scripts\build-android.ps1' -Profile release -Targets @('armeabi-v7a','arm64-v8a','x86_64') -MinApi 21"
```

Linux / macOS:
```bash
bash scripts/build-android.sh release
```

## Known Limitations

- **Embedded ads:** `adblock-rust` blocks network-level ad/tracking requests only; it cannot remove ads stitched inside video streams. SponsorBlock handles creator-embedded segments via playback skipping.
- **Very old Android floor:** Modern Android NDK r28+, Rust/bionic targets, `ring`/`rustls`, and Media3 1.5.0 set a practical minimum of **Android 5.0 (API 21)**. Devices running Android 4.x (API 16–19) are not supported.
- **Android 5.0–6.0 TLS / Root CAs:** Some un-updated Android 5/6 devices have outdated system root certs; `watchkitty-core` uses `rustls` with `webpki-roots` so API calls keep working, while Media3 ExoPlayer video streams still rely on the OS trust store for HTTPS to `googlevideo.com`.
- **Desktop muxing:** Adaptive `Video + Audio` downloads merge automatically when `ffmpeg` is available on `PATH`; otherwise both tracks are saved cleanly side by side.
- **Android muxing:** `MediaMuxer` merges MP4/H.264 + M4A/AAC tracks directly; non-MP4 codecs (e.g., WebM/Opus on older Android versions) are preserved as separate downloaded tracks.
- **No DRM/auth bypass:** Age-restricted, private, member-only, or DRM-protected videos are reported as restricted and never bypassed.
