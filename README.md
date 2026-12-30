# Lumina Photos

A photo gallery and editor for Android 12–17, modelled on the Photos app of iOS 27 and written
entirely in Rust. There is no Java, no Kotlin, no dex file and no Gradle: the app is a
`NativeActivity`, every pixel is drawn on the GPU with [wgpu](https://wgpu.rs), and Android's own
services are called from Rust over JNI. Recognition and editing never leave the phone. The network is
used for one thing only: answering guests on your Wi-Fi while you share an album.

## Build

You need Rust 1.90+, a JDK (for `keytool` and `apksigner`) and an Android SDK with `build-tools`,
a `platforms/android-37` and an NDK.

```sh
rustup target add aarch64-linux-android
export ANDROID_HOME=/path/to/android-sdk
cargo xtask apk                 # target/apk/Lumina.apk, for phones
cargo xtask apk x86_64          # for the emulator
adb install -r target/apk/Lumina.apk
```

The first build creates a signing key in `keystore/` (not in git). Keep it: updates must be signed
with the same key. To use your own, set `LUMINA_KEYSTORE` and `LUMINA_KEYSTORE_PASS`.

## What it does

| | |
|---|---|
| Library | Years, Months, All; pinch between 1, 3, 5, 9 and 15 columns; date scrubber; filters and sorting; drag to select; hold for a preview with a menu |
| Collections | Memories, Pinned, Shared Albums, Albums, People & Pets, Recent Days, Trips, Media Types (Live Photos among them), Utilities, Identity Documents, Duplicates with merging; order and visibility can be changed |
| Search | Dates, places, people, things, text in photos, captions, keywords and albums, in English and Indonesian |
| Viewer | Paging, zoom, pull down to close, filmstrip, information sheet with captions, keywords and optional star ratings, video with scrubbing, lifting the subject out of a picture, Spatial Scenes that follow the tilt of the phone |
| Live Text | Select, copy, look up and share the writing in a photo; open addresses, mail and phone numbers |
| Live Photos | Motion Photos play while held or loop, and still do after an edit; save as video, bounce or long exposure |
| HDR | On screens that go above white (Android 14), photos with a gain map shine as they were taken, also while they are edited. Edits are saved as Ultra HDR JPEGs that look right everywhere |
| Raw | DNG and the raw files of most cameras are developed at full resolution, with 10 bits for each colour and the light above white kept |
| Slideshows | Six tunes made in Rust or a song from the phone, seven transitions, speed, repeat, save as a video |
| Shared albums | Guests on the same Wi-Fi scan a code and look, react, comment and add photos in their browser |
| Adjust | Auto, Enhance, 18 sliders, portrait blur, Spatial Reframing |
| Styles | 36 looks (14 styles, 9 classics, 13 film looks) with intensity, plus a tone and colour pad |
| Crop | Straighten, vertical and horizontal perspective, aspect ratios, rotate, mirror, generative Extend |
| Clean Up, Markup | Generative removal of what you brush over; pen, highlighter and pencil |
| Video | Trim, speed, volume, looks, adjustments, crop and markup; save a frame |
| Safety | Originals are never overwritten. An edit is saved as a new JPEG in `DCIM/Lumina`, can be reopened with all its sliders, and can be reverted. Deleting or restoring an edited photo takes its original along. Hidden and Recently Deleted are behind the phone's lock |

Recognition (people, things, text, documents, duplicates) and place names work offline, on the phone.

## What it does not do

- Clean Up, Extend and Spatial Reframing run on small models inside the app. They continue what is
  around an area; they do not invent new objects, and Apple's larger models do better on hard cases.
- No iCloud. Shared albums work on the local network, over plain HTTP, while the app is open.
- An edited Live Photo keeps its motion with looks, sliders, crop and markup. Clean Up, Extend and
  Spatial Reframing change single pixels of the still picture, so they save it without motion, and
  the app says so.
- HDR is for photos. Video is played and saved in standard range.
- Spatial Reframing saves a photo without its HDR light.
- Edits, raw files among them, are saved at up to 8192 pixels on the long side, or less where the
  graphics chip allows less.
- Raw files in a format the raw library does not know open as the preview Android has of them, at
  most 2048 pixels.
- Apple's fonts, icons and names are not included; Inter and Framework7 Icons stand in for them.

## Code

| | |
|---|---|
| `crates/lumina` | Everything that is not Android: renderer (`gfx`), photo engine (`edit`), recognition (`ml`), library, interface (`ui`) |
| `crates/android` | The activity, MediaStore, video, keyboard, lock and sensors |
| `crates/lab` | Runs the app on a pretend phone from a touch script and saves screenshots; also contact sheets of all looks |
| `xtask` | Builds and signs the APK |

```sh
cargo test -p lumina
cargo run -p lumina-lab -- app <folder of JPEGs> <script>   # script commands: crates/lab/src/phone.rs
```

## Licences

Inter (OFL), Framework7 Icons (MIT), YuNet (MIT), SFace, MobileNetV2, U²-Net, LaMa, Depth Anything V2
Small and PP-OCRv3 (Apache 2.0) keep their own licences, see `licenses/`. Raw files are read by
[rawler](https://crates.io/crates/rawler) 0.8.0 (LGPL 2.1), unchanged; to use another version of it, change
`crates/lumina/Cargo.toml` and build again. Place names © [GeoNames](https://www.geonames.org), CC BY 4.0.
