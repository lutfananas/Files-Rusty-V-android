# Lumina Photos

A photo gallery and editor for Android 12–17, modelled on the Photos app of iOS 27 and written
entirely in Rust. There is no Java, no Kotlin, no dex file and no Gradle: the app is a
`NativeActivity`, every pixel is drawn on the GPU with [wgpu](https://wgpu.rs), and Android's own
services are called from Rust over JNI. It has no internet permission.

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
| Collections | Memories, Pinned, Albums, People & Pets, Recent Days, Trips, Media Types, Utilities, Duplicates with merging; order and visibility can be changed |
| Search | Dates, places, people, things, captions, keywords and albums, in English and Indonesian |
| Viewer | Paging, zoom, pull down to close, filmstrip, information sheet with captions, star ratings and keywords, video with scrubbing, lifting the subject out of a picture |
| Adjust | Auto and 18 sliders |
| Styles | 36 looks (14 styles, 9 classics, 13 film looks) with intensity, plus a tone and colour pad |
| Crop | Straighten, vertical and horizontal perspective, aspect ratios, rotate, mirror, extend the canvas |
| Clean Up, Markup | Brush away objects; pen, highlighter and pencil |
| Safety | Originals are never overwritten. An edit is saved as a new JPEG in `DCIM/Lumina`, can be reopened with all its sliders, and can be reverted. Deleting or restoring an edited photo takes its original along. Hidden and Recently Deleted are behind the phone's lock |

Recognition (people, things, documents, duplicates) and place names work offline, on the phone.

## What it does not do

- **Clean Up and Extend are not generative AI.** They rebuild the area from the rest of the picture
  (PatchMatch). That works well on sky, water, grass and walls, and poorly where something new
  would have to be invented, such as an object that the edge of the picture cuts off.
- No Spatial Reframing, no iCloud, no shared albums, no music in memories.
- HDR photos are shown and saved in standard range. Edits are saved at up to 8192 pixels on the
  long side.
- Videos can be played, not edited.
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

Inter (OFL), Framework7 Icons (MIT), YuNet (MIT), SFace, MobileNetV2 and U²-Net
(Apache 2.0) keep their own licences, see `licenses/`. Place names © [GeoNames](https://www.geonames.org), CC BY 4.0.
