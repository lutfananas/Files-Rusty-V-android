# 50 MP for camera apps that are not system apps (POCO X8 Pro, "klee", MT6899)

For whoever builds a ROM for this phone with Xiaomi's camera driver (`libmicamera_*`, `libecoengine.so`).
Two entries in one JSON file. No app becomes a system app, no permission is added, no library is patched.

## Why it does not work now

* The driver gives the finished 50 MP picture only to sessions it takes for a *guest's* (an app that is not
  Xiaomi's). All others get a copied preview, and the photo itself goes to a camera with `SYSTEM_CAMERA`.
* A guest names what it wants in the session key `com.xiaomi.sessionparams.operation`. `libecoengine.so`
  looks that number up in `ecoModeconfig.json`.
* That file has no entry for the two 50 MP modes, although the driver has them: `0x9007` (ManualSuperHD) and
  `0x9004` (SuperHD) in `mivivendorstreamconfig.json`.

## What to change

File: `/odm/etc/camera/xiaomi/ecoModeconfig.json`. (The driver falls back to `/vendor/etc/camera/xiaomi/` if the
file is missing in `/odm`.) Add these two entries at the start of `ModeList` → `Mode`, and leave all others as they are:

```json
{
    "Source":{
        "SdkOpMode": "0xff5a",
        "RoleId": [0,20]
    },
    "Target":{
        "VendorOpMode": "0x9007",
        "FeatureMask" : "0x200002",
        "Signature": "ManualSuperHD"
    }
},
{
    "Source":{
        "SdkOpMode": "0xff5b",
        "RoleId": [0,20]
    },
    "Target":{
        "VendorOpMode": "0x9004",
        "FeatureMask" : "0x200002",
        "Signature": "SuperHD"
    }
},
```

`0xff5a` and `0xff5b` are new numbers, free in the stock file, so nothing that works today changes. `0xff5a` is the one
that is proven; in any light it makes the sensor read all photosites if the app also sets up a RAW16 output.

Then:

1. Check that `mivivendorstreamconfig.json` in the same folder has modes `0x9007` and `0x9004` with `CameraUser` 0 and
   role 0 (the stock file does).
2. Rebuild the `odm` image (EROFS). Keep owner `root:root`, mode `0644` and the SELinux label the file has now.
3. Sign or disable verified boot as you do for any other change to `odm`.

## For apps written in Java or Kotlin

The lens alone is camera `2`. `vendor.camera.aux.packagelist` (here in `my_product/build.prop`) lists
`org.codeaurora.snapcam,com.android.camera,com.oplus.camera`. Where the framework goes by that list, other Java apps see only
the first cameras, and have to be added. Apps that use the NDK, such as Lumina Camera, do not need it.

## How to test

1. Restart the phone, and open Lumina Camera **without root**, with *50 MP with Root* switched off.
2. Switch 50 MP on, and take a photo in good light. It must be 8192 × 6144.
3. `adb logcat -s LuminaCamera` shows `the driver's list for guests: has every photosite already`.
4. `adb shell dumpsys media.camera` shows, under "Mivi Algo Info", a line for the photo with `sensorMode:{7 7 7 }`. With
   `0 0 0` the sensor did not read its photosites one by one, whatever the size of the file.

## What an app has to do

The entries open the door; the app has to ask for it. GCam ports, Open Camera and the like do not do so by themselves and
stay at 12 MP.

| | |
|---|---|
| Camera | `2` (role 0), ordinary session, operation mode 0 |
| Session setting, and in each request | `com.xiaomi.sessionparams.operation` (int32) = `0xff5a` |
| Outputs, in this order | preview `PRIVATE` 1440×1080; photo `YUV_420_888` 8192×6144; preview `YUV_420_888` 1440×1080; `RAW16` 8192×6144 |
| Photo request | targets the first two outputs; the RAW output is set up, but never asked for |

The order matters: the driver goes by the place of an output to see what it is for. 8192×6144 is not in Android's list of
sizes, so the camera service rounds it down unless the buffer has a usage that forbids it; Lumina Camera reads with the CPU
and adds bit 20. The app packs the JPEG itself.

In Kotlin the key is `CaptureRequest.Key("com.xiaomi.sessionparams.operation", IntArray::class.java)`, set through
`SessionConfiguration.setSessionParameters`. This Kotlin form has not been tried.

## What not to do

* Do not give `SYSTEM_CAMERA` to other apps, and do not make them privileged: it is not needed.
* Do not change the entry for `0xff0a`: apps with Xiaomi's SDK use it for 12 MP.
* Do not point an entry at `0x8005` or `0x900e`: in our tests both crashed the driver.

## What is proven

On a POCO X8 Pro with a ColorOS 17 / Android 17 port, with a file of the same entries laid over the original and the driver
restarted: both photos of `0xff5a` came back as 8192 × 6144, and the driver's own trace names `ManualSuperHD` and
three pictures in sensor mode 7. A rebuilt `odm` image has not been tried yet, and neither has `0xff5b`.
