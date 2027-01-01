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
| `crates/droid` | What the apps share on Android: window and frames, JNI, camera list, MediaStore, sensors |
| `crates/camera`, `crates/camera-android` | Lumina Camera: what does not depend on the phone, and what does |
| `crates/probe` | Lumina Probe |
| `xtask` | Builds and signs the APKs |

```sh
cargo test -p lumina
cargo run -p lumina-lab -- app <folder of JPEGs> <script>   # script commands: crates/lab/src/phone.rs
```

## Lumina Camera

A camera modelled on the Camera app of iOS 27, in Rust like the gallery: Camera2 through the NDK,
the preview drawn with wgpu, films encoded with `AMediaCodec`. Fitted to the POCO X8 Pro.

```sh
cargo xtask apk camera          # target/apk/LuminaCamera.apk
cargo test -p camera
cargo run --release -p camera --example shots -- photo.jpg out smooth   # a pretend phone, as pictures and numbers
```

| | |
|---|---|
| Modes | Time-lapse, slo-mo, video, photo, portrait, panorama, sphere; hold the shutter for a film, drag it for a burst |
| Zoom | Lens buttons that open into a wheel to turn; one logical camera from ultrawide to telephoto, so nothing reopens on the way |
| Video | Up to 4K at 60, HEVC, with pause. On MediaTek phones that offer 60 only through a switch of the maker (`hfpsMode`), the driver may accept it and still give 30. So several ways are tried in turn (the main lens as a camera of its own, the name of the app the driver is told it works for, the maker's number for filming, without steadying), each on a freshly opened camera and measured for less than a second, and the first that really gives 60 is remembered for each size. Why the name: Xiaomi's driver has a list of apps whose frame rate it lets choose the sensor's mode (`misensormodesettings.json`), and its own setting for that, `com.xiaomi.sessionparams.clientName`, is open to every app. On the phone it was made for this gives 60, in 4K and in HD. A recording waits until the session has proven itself. If none does, the app films at 30 and says so |
| Photo | JPEG, DNG, Live Photos, night (several exposures merged), styles, timer, level, grid, codes |
| HDR+ | Every photo is made of 4 to 13 raw exposures. "Maximum", the usual setting, lays them out finer than the sensor is, "On" averages them, which is quicker; brightness as in the preview, shadows and warmth by hand, as a DNG too if wanted. See below |
| GCam configs | `.agc` and `.xml` files of GCam ports are found on the phone and applied, see below |
| Night | 6 to 15 exposures of up to 1/3 s in the hand, 1 s when the phone stands; stars: 12 of up to 10 s, which the shutter ends early |
| Zoom of photos | Beyond 1.15x the raw exposures are laid out finer than the sensor, using the shake of the hand |
| Motion | Long exposure (what moves leaves traces, the rest stays sharp) and action pan (what is followed stays sharp) |
| Sphere | Dots in the room to aim at; the pictures are set right by what they have in common and saved as a 360° photo that viewers can turn (GPano) |
| Add Me | Two photos of the same place, taken by two people in turn, become one with everybody in it; the first lies over the view to aim by |
| By hand | ISO, shutter and focus; with one of ISO and shutter set, the other goes on following the light. Sharpness, noise and contrast of the finished photo |
| Ultra HDR | What a photo had to push down to fit into paper white goes along as a gain map, for screens that can show it |
| Cinematic Pan | Films of 60 pictures a second, steadied and shown at half the speed |
| Tools | A row of plain icons above the picture, and a glass sheet with all of them, three in a row; "Edit" chooses what stays in the row, the gear opens the settings. On black the controls are flat, glass is only drawn over the picture |
| Classic mode | In the sheet and in the settings: the shutter of iOS 6 with eight blades, see below |
| Preview | Moves at the full rate of the screen, 120 a second, whatever the camera gives |

How the preview gets to 120: the camera's thread measures how the view moved from picture to picture
(shift, turn and size, finer than a pixel; `crates/camera/src/flow.rs`). At every refresh the nearest picture is put
where it would have been at that moment. This costs one camera picture of delay. Things that move by
themselves inside the view still change at the rate of the camera.

Zooming: fingers, wheel and buttons only set where the zoom shall go; what is shown follows with weight
(`lens::Zoom`), so a finger that leaps still gives an even motion. On the way out the camera is asked for a
wider picture ahead of time. Drivers say which zoom a picture has, often a few pictures early or late, so
it is measured from the pictures themselves (`flow::Watch`). In the lab, with a finger leaping ten times a second, the largest change of
speed between two refreshes went from 10 – 19 % to about 0.5 % (`shots … zoom`).

Drawing at 120: a refresh leaves 8.3 ms. Pictures go to the graphics chip on the thread they come on, through memory
that is kept. What lies behind the glass is drawn small for the blur and once onto the screen itself, never into a
large picture of its own, and only where there is glass. The camera's picture has a shader that does nothing but
look it up, and what it hides is not drawn. Together this took more than half of the graphics chip's work away in
the lab (`shots … cost`). The drawing thread stays on the fast cores; it and the graphics chip both report their times to Android's
performance service. If one refresh in twenty is still missed, the app asks for root once, to give its threads a
least clock (`uclampset`; Android refuses this to plain apps), and on MediaTek the graphics chip one as well, given
back when the app leaves the foreground.
`adb logcat -s LuminaCamera` tells every ten seconds where the time went.

### Photos from raw exposures

The features people know from Google's camera, written anew in Rust from published papers; nothing is taken from
that app, neither code nor models.

* `series.rs` decides by light, shake and burnt-out parts of the preview how many exposures, how long and how
  sensitive. They go to the sensor in one burst, with the camera's own picture making switched off.
* `plus.rs` aligns and merges them tile by tile in the frequency domain (Hasinoff et al. 2016, *Burst photography
  for high dynamic range and low-light imaging on mobile cameras*), or lays them out finer than the sensor
  (Wronski et al. 2019, *Handheld multi-frame super-resolution*).
* `finish.rs` develops the result: shading, colours of the sensor for the light at hand, exposure fusion
  (Mertens et al. 2007) carried over by a guided filter. Detail is made stronger on four scales, each measured
  against the noise there (à-trous wavelets), and set so that the bursts of the HDR+ dataset have as much of it as
  Google's own results. Photos are saved as JPEG with quality 97 and full colour resolution.
  By day light is measured mostly in the middle and hardly in the sky, so somebody under trees or before a window
  does not turn dark; the brightness of the preview counts less the more light comes from behind. A cast of leaves
  is taken out as far as near-grey places show it, not from a sunset. Coloured rims at the edge of burnt-out sky go,
  a little of the finest grain stays so that skin and leaves do not melt, and in poor light wide spots of colour
  are removed too. The colours are a look of its own in the manner of compact cameras, made by eye.
  On top come saturation +21 and warmth +10 (`Prefs::default`), measured as in the editor of Lumina Photos; both have
  a tool in the panel and keep what is chosen. Films and spheres are left as they are.
* `traces.rs` makes long exposures and action pans, `sphere.rs` the 360° photo.
* `both.rs` finds how the second photo of Add Me lies on the first (squares that look alike, then the plane-to-plane
  map most of them agree on), looks for what differs, and takes from the second whatever stands out of its
  background there.
* Pictures the camera makes itself (HDR+ off, 50 MP) have about that much colour already, so there only what differs from
  +21 and +10 is added. Skin and yellow that the camera painted too strong are brought nearer to what faces are
  (`still::soothe`); other colours stay.
* **50 MP** (Photo, main lens, 1×): every photosite by itself instead of four joined. Xiaomi drivers list the size apart
  from Android's, and want their own kinds of session (`mivivendorstreamconfig.json` on the phone), for which the NDK has no
  word: `session.rs` writes them into the message to the camera service. That driver goes by the place of an output to see
  what it is for: preview for the screen, photo, pictures for the processor, raw. The NDK sorts them by address, so `lined`
  makes buffers until the addresses rise in that order; in any other, the photo never comes, or each picture of the preview is
  taken for one.
* To an app that it takes for its maker's, that driver gives a fake: it copies the 1440×1080 preview to the front of the 50 MP
  buffer, leaves the rest at zero, which looks green, and sends the photo to a camera only the system may open. Only *guests*
  get the photo itself. Android drops the mark of a guest, as the driver does not list it among its session settings, but a
  session of the usual kind may say what it is for (`com.xiaomi.sessionparams.operation`); the driver looks that up in
  `/odm/etc/camera/xiaomi/ecoModeconfig.json`, and marks the session by itself. No entry there has every photosite.
* So there are two groups of ways (`lens::wholes`), each tried with a test picture; the first good one is kept. Three need
  nothing: the guest's kind for settings by hand, and Xiaomi's own two with raw pictures. Four more need **Settings › 50 MP
  with Root**, which is off at first: `droid::door` lays a copy of that list, with two lines more (`lens::invited`), over the
  phone's own with a bind mount and restarts the camera driver. No file of the phone is changed; switching it off, or restarting
  the phone, brings the old list back. On a POCO X8 Pro the first of them gives real 8192×6144. Software for the phone that
  brings the two lines along needs no root: `lens::welcome` looks for them. What its makers have to change stands in
  [docs/50mp-rom.md](docs/50mp-rom.md).
* In dim light the sensor reads every photosite only if an output for raw pictures is set up in a session of the kind 0x9007;
  the others then make 12 MP larger. `whole.rs` refuses pictures with empty rows or columns and raw ones with numbers in the wrong
  order, brings photosites that stand in fours into the usual order, and finds out how many bits there are. How fine the details
  are is written into the log. A driver that crashes over a way is given time to come back. If none works, photos stay at 12 MP.
  Photos are taken half a stop darker and lifted afterwards, as bright places burn out sooner. 50 MP is for good light: in
  the dark the merged 12 MP are cleaner.

`config.rs` reads configs of GCam ports, which are Android settings files: a value for every lens in every profile.
Settings with a counterpart here are translated: sharpness, noise, chroma noise, contrast curve, black point,
shadows, lights, HDR ratio, saturation, number of exposures and JPEG quality. The two engines differ, so this comes
near and is not the same. Most other entries patch Google's library and mean nothing without it; the list shows how
many are in use. Corrections for one sensor (channel gains, hues, colour matrix) are off until asked for, as they
give a cast on another. Files their makers locked are refused. Finding them takes Android's "All files access",
as the answer of a file picker only reaches apps with Java code. A config can add exposures but not take any away.

The first exposures go without the preview, so it stands still for a fifth of a second. If the driver refuses raw
pictures, or for sizes above the sensor's usual one, the camera's own picture is taken as before.

```sh
cargo run --release -p camera --example plus -- burst_folder out.jpg [zoom=3] [night] [config=x.agc] [phone=0.35] [noise=1e-4] [warm=0.10] [vivid=0.21]   # a burst of hdrplusdata.org; phone: as the app does it, with the preview's mean brightness
cargo run --release -p camera --example shots -- photo.jpg out plus sphere              # the whole way with a pretend sensor
```

In the classic mode (`crates/camera/src/iris.rs`) a touch on the shutter closes eight curved blades over the
picture: 0.4 seconds to close with a turn of 38 degrees, 1.2 seconds shut, 0.7 seconds to open. The first frame after the touch
moves already. The picture is taken after 150 ms already, so that it shows what was meant, and the shutter is heard when the blades meet; finishing and saving
happen on another thread. A blade is painted once, as soon as the mode is on, and from then on only moved and
turned by the graphics chip. Eight blades that each lie on the one before have no order in which they can be painted at
once, so every quarter of the view has its own. Holding the shutter to film and sliding it for a burst are off in this mode, as
the picture is taken at the touch. With "Remove animations" set in Android there is a short dark blink instead.

Live Photos get their film from the preview: the app hands each picture to the encoder itself (`tape::Feeder`).
With an encoder among the camera's outputs MediaTek's driver switches the sensor to 16:9 and leaves a quarter of
every raw picture empty. Should a driver do so all the same, the empty rows are cut off (`series::filled`).

Android, and ColorOS more so, slows the screen itself to 60 while an app uses the camera. `crates/camera/src/hold.rs`
watches for that and asks the window for its rate anew each time, as a wish that was there before counts for
nothing; `crates/droid/src/rate.rs` holds the ways to ask, the last being root (SurfaceFlinger's own switch for a
fixed mode). The root shell gives the screen back as soon as the app leaves the foreground, also when the app is killed.

What it does not do: Cinematic and Spatial modes, Siri mode, HDR film. Slo-mo is 60 slowed down, as faster
sessions exist only in Java. The ultrawide lens of this phone films at up to 30, and no photo can be taken while filming at 60.

## Lumina Probe

`cargo xtask apk probe` builds an app that writes down what a phone's cameras can do: Camera2 characteristics
with the maker's own keys, encoders and, with root, the HAL, JAR and configuration files, the few libraries that choose the sensor's
mode or decide on sessions as a whole, and the log of the camera's drivers. Where Xiaomi's camera app is installed, it opens that and
writes down how the app sets the camera up while the owner takes a picture at 50 MP. The report is a ZIP
in Download; nothing is sent anywhere.

## Licences

Inter (OFL), Framework7 Icons (MIT), YuNet (MIT), SFace, MobileNetV2, U²-Net, LaMa, Depth Anything V2
Small and PP-OCRv3 (Apache 2.0) keep their own licences, see `licenses/`. Raw files are read by
[rawler](https://crates.io/crates/rawler) 0.8.0 (LGPL 2.1), unchanged; to use another version of it, change
`crates/lumina/Cargo.toml` and build again. Place names © [GeoNames](https://www.geonames.org), CC BY 4.0.
