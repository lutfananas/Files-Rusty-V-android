# rustyfiles for Android

An Android port of [rustyfiles](https://github.com/gelenmedya/rustyfiles), built for **Android 17 (API 37)**.
The UI is written fresh in Jetpack Compose in the Liquid Glass style of iOS 26/27: a floating glass
tab bar that blurs and refracts the content beneath it (via [Backdrop](https://github.com/Kyant0/AndroidLiquidGlass)),
glass capsule buttons, rounded inset lists and blurred-behind dialogs, with iOS blue as the accent. The archive engine and the
**Ferry** nearby-transfer feature (the AirDrop-like sending) reuse upstream's own Rust crates
(`rf-archive`, `rf-nearby`), so an Android phone can send to and receive from rustyfiles on
Windows, macOS and Linux.

| Files | Ferry | Offer |
| --- | --- | --- |
| ![](docs/screenshots/03-folder-list.png) | ![](docs/screenshots/05-ferry.png) | ![](docs/screenshots/06-ferry-offer.png) |
| ![](docs/screenshots/04-folder-grid-dark.png) | ![](docs/screenshots/07-settings.png) | ![](docs/screenshots/08-tablet.png) |
| ![](docs/screenshots/19-context-menu-dark.png) | ![](docs/screenshots/14-music.png) | ![](docs/screenshots/office-docx.png) |

## Features

- **File manager**: internal storage and SD cards, list/grid, natural sort, hidden files,
  search, recents, favorites, copy/move/rename/delete with progress and cancel, new
  folder/file, share, open with. Swipe left and right between the tabs; the tab bar's selection is a
  drop of liquid glass that follows the swipe (or a drag along the bar) and swells into a convex lens.
  A long press lifts the iOS 26 context menu over the item (Copy, Move, Share; Get Info, Rename,
  Compress, Duplicate, New Folder with Item; Favorite; Delete).
- **Quick Look in the app**, nothing to "open with":
  - video plays at once full screen (Media3 ExoPlayer): tap for controls, double-tap a side to skip 10 s,
    scrubber, mute; formats the phone can't decode fall back to Open With;
  - music plays at once in a Now Playing screen (artwork and tags from the file), Next and Previous
    walk the other songs in the folder;
  - PDF pages are drawn by Android's PdfRenderer: scroll, pinch or double-tap to zoom;
  - Word, Excel and PowerPoint (`.docx`, `.xlsx`, `.pptx`), OpenDocument (`.odt`, `.ods`, `.odp`) and
    CSV are converted on the phone into plain HTML (headings, styles, lists, tables, merged cells,
    pictures, number/date/currency formats, sheet tabs, slides laid out from their layouts and themes)
    and shown in a WebView with JavaScript, file and network access off. Old binary `.doc`/`.xls`/`.ppt`
    and Apple formats still go to Open With;
  - pictures with pinch-zoom, text and code.
- **Archives** (Rust, `rf-archive`): browse zip, 7z, rar, tar, tar.gz/xz/zst/bz2 and more
  like folders; extract all or selected items, smart extract (no doubled folder),
  password-protected archives; compress to zip, 7z, tar.zst, tar, tar.gz with optional password.
- **iShareXO**, nearby sending (Rust, `rf-nearby`; the desktop apps call it Ferry and the
  two speak the same protocol): devices on the same Wi-Fi find each other over mDNS
  (`_rustyfiles._udp`), send over QUIC with mutual TLS 1.3 and BLAKE3 checks, six-digit
  pairing, visibility Off / Paired only / Everyone, auto-accept from paired devices,
  send to an address when mDNS is blocked, link speed test. Incoming files go to
  `Download/iShareXO` (an existing `Download/Ferry` with files in it is kept). "Share → rustyfiles"
  from any app sends with iShareXO.
- **Share with a browser** for a Mac or PC without rustyfiles: the phone shows an address
  (`http://192.168.x.x:8800/key`); Safari or any browser there downloads the files (one by one
  or all as a zip) and can drop files back to the phone. "Receive from a Browser" shares
  nothing and only takes files. Only the shared files, only under a
  random key; plain HTTP on the local network.
- **Android 17**: targetSdk 37, edge-to-edge, predictive back, local network permission
  (`ACCESS_LOCAL_NETWORK`), connected-device foreground service while Ferry runs,
  16 KB page-aligned native libraries, adaptive layout (sidebar + two panes on tablets
  and foldables).

## Requirements

- Android 11 (API 30) or newer; designed and tested against API 37.
- "All files access" (`MANAGE_EXTERNAL_STORAGE`) — the app asks on first run.
- For Ferry: notifications and, on Android 17, the "nearby devices on local network" permission.

## Building

Tools: JDK 17+, Android SDK with platform `android-37.2` and NDK `30.0.16248370`,
Rust (stable) with the Android targets, and `cargo-ndk`.

```sh
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
cargo install cargo-ndk
echo "sdk.dir=$ANDROID_HOME" > local.properties
./gradlew assembleRelease       # app/build/outputs/apk/release/app-release.apk
```

Gradle builds the Rust library (`rust/`) through `cargo ndk` before compiling the app.
Release builds are signed with the key given by `RUSTY_KEYSTORE`, `RUSTY_KEYSTORE_PASSWORD`,
`RUSTY_KEY_ALIAS` and `RUSTY_KEY_PASSWORD`; without them the debug key is used.

Tests:

```sh
(cd rust && cargo test)          # archive engine + a real Ferry transfer over loopback
./gradlew testDebugUnitTest      # data layer + Robolectric screenshots (app/build/outputs/roborazzi)
```

## Layout

- `rust/` — `rf-android`, a JNI bridge over upstream `rf-archive` and `rf-nearby`
  (pinned to a fixed upstream commit).
- `app/src/main/java/com/rustyfiles/android/`
  - `core/` — Kotlin side of the JNI bridge
  - `data/` — file system, archives, operations, settings
  - `ferry/` — Ferry manager and foreground service
  - `ui/` — Compose screens and the iOS-style components

## License

MIT, same as upstream. rustyfiles is © Özer Güzel (gelenmedya); see [LICENSE](LICENSE).
