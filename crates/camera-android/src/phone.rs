//! What the camera needs from Android besides the camera: the library, permissions, sounds, the gallery.
use crate::clock;
use anyhow::{Context, Result, ensure};
use camera::rig::Store;
use droid::jvm::{Obj, call, new, obj, sobj, str, strings, text};
use droid::media::{clear, insert_row, open_fd, parse, publish, resolver};
use droid::shell::Env;
use jni::objects::{GlobalRef, JObject, JValue};
use lumina::platform::Haptic;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

const CAMERA: &str = "android.permission.CAMERA";
const MICROPHONE: &str = "android.permission.RECORD_AUDIO";
const GALLERY: &str = "app.lumina.photos";

pub struct Phone {
    env: Env,
    /// Maker and model, for raw files.
    pub model: (String, String),
    /// Local time minus UTC, in seconds.
    pub offset: i64,
    dir: PathBuf,
    click: Mutex<Option<GlobalRef>>,
}
impl Phone {
    pub fn new(env: Env) -> Self {
        let model = env.jvm.with(|e, _| {
            let mut f = |n: &str| -> Result<String> { let s = e.get_static_field("android/os/Build", n, "Ljava/lang/String;")?.l()?; Ok(text(e, &s).unwrap_or_default()) };
            Ok((f("MANUFACTURER")?, f("MODEL")?))
        });
        let offset = env.jvm.with(|e, _| {
            let z = sobj(e, "java/util/TimeZone", "getDefault", "()Ljava/util/TimeZone;", &[])?;
            Ok(call(e, &z, "getOffset", "(J)I", &[JValue::Long(clock::wall())])?.i()? as i64 / 1000)
        });
        let dir = env.droid.internal_data_path().unwrap_or_else(|| "/data/local/tmp".into());
        let click = env.jvm.with(|e, _| {
            let s = new(e, "android/media/MediaActionSound", "()V", &[])?;
            for i in 0..4 {
                call(e, &s, "load", "(I)V", &[JValue::Int(i)])?;
            }
            Ok(e.new_global_ref(s)?)
        });
        Phone { model: model.unwrap_or_default(), offset: offset.unwrap_or(0), dir, click: Mutex::new(click.ok()), env }
    }
    pub fn file(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
    /// Camera and microphone.
    pub fn allowed(&self) -> (bool, bool) {
        let has = |p: &str| self.env.jvm.with(|e, act| {
            let p = str(e, p)?;
            Ok(call(e, act, "checkSelfPermission", "(Ljava/lang/String;)I", &[(&p).into()])?.i()? == 0)
        }).unwrap_or(false);
        (has(CAMERA), has(MICROPHONE))
    }
    pub fn ask(&self) {
        self.env.on_main("permissions", |e, act| {
            let a = strings(e, &[CAMERA, MICROPHONE])?;
            call(e, act, "requestPermissions", "([Ljava/lang/String;I)V", &[(&a).into(), JValue::Int(1)])?;
            Ok(())
        });
    }
    /// Android's page where the owner lets the app look at all files: configs are no media, and the
    /// answer of a file picker would only reach an app with Java code.
    pub fn ask_shelf(&self) {
        self.env.on_main("files", |e, act| {
            let p = obj(e, act, "getPackageName", "()Ljava/lang/String;", &[])?;
            let name = text(e, &p).context("no name")?;
            let u = parse(e, &format!("package:{name}"))?;
            let a = str(e, "android.settings.MANAGE_APP_ALL_FILES_ACCESS_PERMISSION")?;
            let i = new(e, "android/content/Intent", "(Ljava/lang/String;Landroid/net/Uri;)V", &[(&a).into(), (&u).into()])?;
            if call(e, act, "startActivity", "(Landroid/content/Intent;)V", &[(&i).into()]).is_err() {
                // Some systems only have the page for all apps.
                clear(e);
                let a = str(e, "android.settings.MANAGE_ALL_FILES_ACCESS_PERMISSION")?;
                let i = new(e, "android/content/Intent", "(Ljava/lang/String;)V", &[(&a).into()])?;
                call(e, act, "startActivity", "(Landroid/content/Intent;)V", &[(&i).into()])?;
            }
            Ok(())
        });
    }
    /// The screen stays on, and volume keys belong to the camera.
    pub fn stay_awake(&self) {
        self.env.on_main("screen", |e, act| {
            let w = obj(e, act, "getWindow", "()Landroid/view/Window;", &[])?;
            call(e, &w, "addFlags", "(I)V", &[JValue::Int(128)])?;
            Ok(())
        });
    }
    /// A new place in the library for a film.
    pub fn film(&self) -> Result<(String, File)> {
        let taken = clock::wall();
        let name = camera::name(taken + self.offset * 1000).replacen("IMG", "VID", 1) + ".mp4";
        self.env.jvm.with(|e, act| {
            let u = insert_row(e, act, true, &name, "video/mp4", taken)?;
            let f = open_fd(e, act, &u, "rw")?;
            let s = obj(e, &u, "toString", "()Ljava/lang/String;", &[])?;
            Ok((text(e, &s).context("no address")?, f))
        })
    }
    pub fn publish(&self, uri: &str) -> Result<()> {
        self.env.jvm.with(|e, act| {
            let u = parse(e, uri)?;
            publish(e, act, &u).map(|_| ())
        })
    }
    /// Takes back a row of our own that never got a film.
    pub fn discard(&self, uri: &str) {
        self.env.jvm.quiet("discard", |e, act| {
            let (u, r) = (parse(e, uri)?, resolver(e, act)?);
            call(e, &r, "delete", "(Landroid/net/Uri;Landroid/os/Bundle;)I", &[(&u).into(), (&JObject::null()).into()])?;
            Ok(())
        });
    }
    pub fn haptic(&self, h: Haptic) {
        let c = match h {
            Haptic::Tick => 4,
            Haptic::Tap => 6,
            Haptic::Success => 16,
        };
        self.env.on_main("haptics", move |e, act| {
            let w = obj(e, act, "getWindow", "()Landroid/view/Window;", &[])?;
            let v = obj(e, &w, "getDecorView", "()Landroid/view/View;", &[])?;
            call(e, &v, "performHapticFeedback", "(I)Z", &[JValue::Int(c)])?;
            Ok(())
        });
    }
    /// "Remove animations" in Android's settings sets this scale to 0.
    pub fn calm(&self) -> bool {
        self.env.jvm.with(|e, act| {
            let r = resolver(e, act)?;
            let name = str(e, "animator_duration_scale")?;
            Ok(e.call_static_method("android/provider/Settings$Global", "getFloat", "(Landroid/content/ContentResolver;Ljava/lang/String;F)F", &[(&r).into(), (&name).into(), JValue::Float(1.0)])?.f()? == 0.0)
        }).unwrap_or(false)
    }
    pub fn sound(&self, which: u8) {
        // Android's own: 0 shutter, 1 focus, 2 film starts, 3 film ends.
        let n = [0, 2, 3, 1][which.min(3) as usize];
        if let Some(s) = &*self.click.lock().unwrap() {
            self.env.jvm.quiet("sound", |e, _| {
                call(e, s.as_obj(), "play", "(I)V", &[JValue::Int(n)])?;
                Ok(())
            });
        }
    }
    fn view(&self, uri: Option<&str>, only_ours: bool) -> Result<()> {
        self.env.jvm.with(|e, act| {
            let a = str(e, "android.intent.action.VIEW")?;
            let i = new(e, "android/content/Intent", "(Ljava/lang/String;)V", &[(&a).into()])?;
            let u = parse(e, uri.unwrap_or(droid::media::IMAGES))?;
            let film = uri.is_some_and(|u| u.contains("/video/"));
            let t = str(e, if film { "video/*" } else { "image/*" })?;
            call(e, &i, "setDataAndType", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;", &[(&u).into(), (&t).into()])?;
            call(e, &i, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(1)])?;
            if only_ours {
                let p = str(e, GALLERY)?;
                call(e, &i, "setPackage", "(Ljava/lang/String;)Landroid/content/Intent;", &[(&p).into()])?;
            }
            call(e, act, "startActivity", "(Landroid/content/Intent;)V", &[(&i).into()])?;
            Ok(())
        })
    }
    /// A picture, or the gallery itself: ours if it is installed, else what the phone has.
    pub fn open(&self, uri: Option<&str>) {
        if uri.is_none() {
            let ours = self.env.jvm.with(|e, act| {
                let m = obj(e, act, "getPackageManager", "()Landroid/content/pm/PackageManager;", &[])?;
                let p = str(e, GALLERY)?;
                let i = obj(e, &m, "getLaunchIntentForPackage", "(Ljava/lang/String;)Landroid/content/Intent;", &[(&p).into()])?;
                ensure!(!i.is_null(), "not installed");
                call(e, act, "startActivity", "(Landroid/content/Intent;)V", &[(&i).into()])?;
                Ok(())
            });
            if ours.is_ok() {
                return;
            }
        }
        if let Err(e) = self.view(uri, true).or_else(|_| self.view(uri, false)) {
            droid::log::warn!("gallery: {e:#}");
        }
    }
    /// What a code holds: addresses open, everything else is copied.
    pub fn link(&self, t: &str) {
        let t = t.trim().to_owned();
        let known = ["http://", "https://", "tel:", "mailto:", "sms:", "geo:", "smsto:"].iter().any(|p| t.to_ascii_lowercase().starts_with(p));
        self.env.on_main("code", move |e, act: &Obj| {
            if known {
                let (a, u) = (str(e, "android.intent.action.VIEW")?, parse(e, &t)?);
                let i = new(e, "android/content/Intent", "(Ljava/lang/String;Landroid/net/Uri;)V", &[(&a).into(), (&u).into()])?;
                if call(e, act, "startActivity", "(Landroid/content/Intent;)V", &[(&i).into()]).is_ok() {
                    return Ok(());
                }
                clear(e);
            }
            let (n, t) = (str(e, "QR")?, str(e, &t)?);
            let d = sobj(e, "android/content/ClipData", "newPlainText", "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;", &[(&n).into(), (&t).into()])?;
            let c = droid::jvm::service(e, act, "clipboard")?;
            call(e, &c, "setPrimaryClip", "(Landroid/content/ClipData;)V", &[(&d).into()])?;
            Ok(())
        });
    }
}
impl Store for Phone {
    fn save(&self, data: &[u8], name: &str, mime: &str, taken: i64) -> Result<String> {
        self.env.jvm.with(|e, act| {
            let u = insert_row(e, act, false, name, mime, taken)?;
            let done = open_fd(e, act, &u, "w").and_then(|mut f| Ok(f.write_all(data)?)).and_then(|()| publish(e, act, &u));
            if let Err(err) = done {
                // No empty tile is left behind.
                clear(e);
                let r = resolver(e, act)?;
                call(e, &r, "delete", "(Landroid/net/Uri;Landroid/os/Bundle;)I", &[(&u).into(), (&JObject::null()).into()])?;
                return Err(err);
            }
            let s = obj(e, &u, "toString", "()Ljava/lang/String;", &[])?;
            text(e, &s).context("no address")
        })
    }
    fn load(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::read(self.file(name)).ok()
    }
    fn keep(&self, name: &str, data: &[u8]) {
        // Whole or not at all.
        let (new, to) = (self.file(&format!("{name}.new")), self.file(name));
        if let Err(e) = std::fs::write(&new, data).and_then(|()| std::fs::rename(&new, &to)) {
            droid::log::warn!("{name}: {e}");
        }
    }
    fn wake(&self) {
        self.env.wake();
    }
    fn shelf(&self) -> Option<PathBuf> {
        let ok = self.env.jvm.with(|e, _| Ok(e.call_static_method("android/os/Environment", "isExternalStorageManager", "()Z", &[])?.z()?)).unwrap_or(false);
        ok.then(|| "/sdcard".into())
    }
    fn offset(&self) -> i64 {
        self.offset
    }
}
