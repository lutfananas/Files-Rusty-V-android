//! The Android app's bridge to rustyfiles' archive engine.
//!
//! The interface of rustyfiles (GPUI) does not run on Android, but its archive engine, `rf-archive`, is plain Rust: the same code
//! that opens zip, 7z, rar, iso and the tar family like folders on Windows and macOS does it here. The app calls the functions at
//! the end of this file through JNI (`com.rustyfiles.android.core.RustyCore`); everything above them is plain Rust, tested with
//! `cargo test` on the build machine.
//!
//! Answers cross JNI as JSON strings (one call per listing, not one per entry), errors as a `RustyException` with a code the app
//! can act on (a password is needed, the password is wrong, the user cancelled).

mod en;
pub mod ferry;

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use jni::JNIEnv;
use jni::objects::{JClass, JObject, JObjectArray, JString, JValue};
use jni::sys::{jboolean, jint, jstring};
use serde::Serialize;

/// Error codes of `RustyException.code` (the same numbers are in RustyException.kt).
pub const ERR_GENERIC: i32 = 0;
pub const ERR_PASSWORD_REQUIRED: i32 = 1;
pub const ERR_PASSWORD_WRONG: i32 = 2;
pub const ERR_CANCELLED: i32 = 3;
pub const ERR_UNSUPPORTED: i32 = 4;

/// The most entries one listing hands to the app: a crafted archive with millions of names would otherwise build a JSON string
/// bigger than the app's heap. rf-archive itself stops a tar listing at two million.
const MAX_LIST_ENTRIES: usize = 500_000;

// ---------------------------------------------------------------- plain Rust, tested below

/// rf-archive writes its messages in Turkish and translates them through a function the app sets once; this is ours.
fn english(text: &'static str) -> &'static str {
    en::EN.iter().find(|(tr, _)| *tr == text).map_or(text, |(_, en)| en)
}

fn init() {
    rf_archive::tr::set_translator(english);
}

/// One archive member, as the app's list shows it.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub size: u64,
    pub packed: u64,
    pub dir: bool,
    pub modified: i64,
    pub encrypted: bool,
}

#[derive(Debug, Serialize)]
pub struct Listing {
    pub entries: Vec<Entry>,
    /// More entries than [`MAX_LIST_ENTRIES`]: the rest were left out.
    pub truncated: bool,
}

#[derive(Debug, Serialize)]
pub struct Extracted {
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    pub renamed: u64,
    pub skipped: u64,
    /// The folder that holds the result (with `smart`, possibly a new folder named after the archive).
    pub folder: String,
}

#[derive(Debug, Serialize)]
pub struct Compressed {
    pub path: String,
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    pub archive_bytes: u64,
}

fn options(password: Option<String>, only: Vec<String>) -> rf_archive::Options {
    rf_archive::Options { password: password.filter(|p| !p.is_empty()), only, ..Default::default() }
}

pub fn is_archive(path: &Path) -> bool {
    rf_archive::is_supported(path)
}

pub fn list(path: &Path, password: Option<String>) -> Result<Listing> {
    if !is_archive(path) {
        bail!(Unsupported);
    }
    let all = rf_archive::list_with(path, &options(password, Vec::new()))?;
    let truncated = all.len() > MAX_LIST_ENTRIES;
    let entries = all
        .into_iter()
        .take(MAX_LIST_ENTRIES)
        .map(|e| Entry { path: e.path, size: e.size, packed: e.packed, dir: e.is_dir, modified: e.modified_ms, encrypted: e.encrypted })
        .collect();
    Ok(Listing { entries, truncated })
}

pub fn needs_password(path: &Path) -> Result<bool> {
    rf_archive::needs_password(path)
}

/// Extracts `archive` into `dest`. `smart`: into a new folder named after the archive unless it holds a single folder already
/// (rustyfiles' "Extract here, smart"). Files whose names are taken are kept both (`name (2).ext`): nothing is ever replaced.
pub fn extract(
    archive: &Path,
    dest: &Path,
    password: Option<String>,
    only: Vec<String>,
    smart: bool,
    progress: &mut dyn FnMut(rf_archive::Progress),
    cancelled: &dyn Fn() -> bool,
) -> Result<Extracted> {
    if !is_archive(archive) {
        bail!(Unsupported);
    }
    let opts = options(password, only);
    let (s, folder) = if smart {
        rf_archive::extract_smart_with(archive, dest, &opts, progress, cancelled)?
    } else {
        (rf_archive::extract_with(archive, dest, &opts, progress, cancelled)?, dest.to_path_buf())
    };
    Ok(Extracted { files: s.files, dirs: s.dirs, bytes: s.bytes, renamed: s.renamed, skipped: s.skipped, folder: folder.display().to_string() })
}

/// `format`: 0 zip, 1 7z, 2 tar.zst, 3 tar, 4 tar.gz. `level` 0..=9.
pub fn compress(
    sources: &[PathBuf],
    dest: &Path,
    format: i32,
    level: u32,
    password: Option<String>,
    progress: &mut dyn FnMut(rf_archive::Progress),
    cancelled: &dyn Fn() -> bool,
) -> Result<Compressed> {
    let format = match format {
        0 => rf_archive::Format::Zip,
        1 => rf_archive::Format::SevenZ,
        2 => rf_archive::Format::TarZst,
        3 => rf_archive::Format::Tar,
        4 => rf_archive::Format::TarGz,
        other => bail!("unknown archive format {other}"),
    };
    let opts = rf_archive::CompressOptions { password: password.filter(|p| !p.is_empty()), ..Default::default() };
    let s = rf_archive::compress_with(sources, dest, format, level.min(9), &opts, progress, cancelled)?;
    Ok(Compressed { path: s.path.display().to_string(), files: s.files, dirs: s.dirs, bytes: s.bytes, archive_bytes: s.archive_bytes })
}

/// Not an archive type rf-archive reads.
#[derive(Debug)]
struct Unsupported;

impl std::fmt::Display for Unsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Unsupported archive type")
    }
}
impl std::error::Error for Unsupported {}

/// The `RustyException.code` for an error.
pub fn code_of(e: &anyhow::Error) -> i32 {
    if let Some(p) = e.downcast_ref::<rf_archive::PasswordError>() {
        return match p {
            rf_archive::PasswordError::Required => ERR_PASSWORD_REQUIRED,
            rf_archive::PasswordError::Wrong => ERR_PASSWORD_WRONG,
        };
    }
    if e.downcast_ref::<rf_archive::Cancelled>().is_some() {
        return ERR_CANCELLED;
    }
    if e.downcast_ref::<Unsupported>().is_some() {
        return ERR_UNSUPPORTED;
    }
    ERR_GENERIC
}

// ---------------------------------------------------------------- JNI

const EXCEPTION: &str = "com/rustyfiles/android/core/RustyException";

/// Throws `RustyException(code, message)` into the calling Java thread (falls back to RuntimeException if that fails).
fn throw(env: &mut JNIEnv, code: i32, message: &str) {
    if env.exception_check().unwrap_or(false) {
        return; // a Java exception is already pending: keep it
    }
    let thrown = (|| -> jni::errors::Result<()> {
        let msg = env.new_string(message)?;
        let obj = env.new_object(EXCEPTION, "(ILjava/lang/String;)V", &[JValue::Int(code), JValue::Object(&msg)])?;
        env.throw(jni::objects::JThrowable::from(obj))
    })();
    if thrown.is_err() {
        let _ = env.exception_clear();
        let _ = env.throw_new("java/lang/RuntimeException", message);
    }
}

fn opt_string(env: &mut JNIEnv, s: &JString) -> Result<Option<String>> {
    if s.is_null() {
        return Ok(None);
    }
    Ok(Some(env.get_string(s)?.into()))
}

fn string(env: &mut JNIEnv, s: &JString) -> Result<String> {
    opt_string(env, s)?.ok_or_else(|| anyhow::anyhow!("a required string argument is null"))
}

fn string_array(env: &mut JNIEnv, arr: &JObjectArray) -> Result<Vec<String>> {
    if arr.is_null() {
        return Ok(Vec::new());
    }
    let n = env.get_array_length(arr)?;
    let mut out = Vec::with_capacity(n.max(0) as usize);
    for i in 0..n {
        let item = env.get_object_array_element(arr, i)?;
        let js = JString::from(item);
        if !js.is_null() {
            out.push(env.get_string(&js)?.into());
        }
        env.delete_local_ref(js)?;
    }
    Ok(out)
}

/// Runs `f`, turning an error or a panic into a Java exception and its value into a Java string.
fn answer<'l, T: Serialize>(env: &mut JNIEnv<'l>, f: impl FnOnce(&mut JNIEnv<'l>) -> Result<T>) -> jstring {
    init();
    let out = catch_unwind(AssertUnwindSafe(|| f(env)));
    let json = match out {
        Ok(Ok(v)) => serde_json::to_string(&v).map_err(anyhow::Error::from),
        Ok(Err(e)) => Err(e),
        Err(_) => Err(anyhow::anyhow!("internal error in the archive engine")),
    };
    match json.and_then(|s| env.new_string(s).map_err(anyhow::Error::from)) {
        Ok(js) => js.into_raw(),
        Err(e) => {
            throw(env, code_of(&e), &format!("{e:#}"));
            std::ptr::null_mut()
        }
    }
}

/// Progress and Cancel through the app's `ProgressListener` (`onProgress(long, long, String)`, `isCancelled()`), on the calling
/// thread. Progress is sent at most every 100 ms; a listener that throws counts as Cancel.
struct Listener<'a, 'l> {
    env: RefCell<JNIEnv<'l>>,
    obj: &'a JObject<'l>,
    last: RefCell<Option<Instant>>,
}

impl<'a, 'l> Listener<'a, 'l> {
    fn new(env: &mut JNIEnv<'l>, obj: &'a JObject<'l>) -> Self {
        // SAFETY: the clone is used only on this thread, inside this native call, and never at the same time as `env`.
        Listener { env: RefCell::new(unsafe { env.unsafe_clone() }), obj, last: RefCell::new(None) }
    }

    fn progress(&self, p: rf_archive::Progress) {
        if self.obj.is_null() {
            return;
        }
        let now = Instant::now();
        let mut last = self.last.borrow_mut();
        let done = p.total_bytes > 0 && p.done_bytes >= p.total_bytes;
        if !done && last.is_some_and(|t| now.duration_since(t) < Duration::from_millis(100)) {
            return;
        }
        *last = Some(now);
        let mut env = self.env.borrow_mut();
        if let Ok(cur) = env.new_string(&p.current) {
            let _ = env.call_method(
                self.obj,
                "onProgress",
                "(JJLjava/lang/String;)V",
                &[JValue::Long(p.done_bytes as i64), JValue::Long(p.total_bytes as i64), JValue::Object(&cur)],
            );
            let _ = env.delete_local_ref(cur);
        }
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
    }

    fn cancelled(&self) -> bool {
        if self.obj.is_null() {
            return false;
        }
        let mut env = self.env.borrow_mut();
        match env.call_method(self.obj, "isCancelled", "()Z", &[]).and_then(|v| v.z()) {
            Ok(c) => c,
            Err(_) => {
                let _ = env.exception_clear();
                true
            }
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rustyfiles_android_core_RustyCore_version<'l>(env: JNIEnv<'l>, _: JClass<'l>) -> jstring {
    let v = format!("rf-android {} · rf-archive (rustyfiles 7a4d0cd)", env!("CARGO_PKG_VERSION"));
    env.new_string(v).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rustyfiles_android_core_RustyCore_isArchive<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, path: JString<'l>) -> jboolean {
    match string(&mut env, &path) {
        Ok(p) => is_archive(Path::new(&p)) as jboolean,
        Err(_) => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rustyfiles_android_core_RustyCore_needsPassword<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, path: JString<'l>) -> jboolean {
    init();
    let r = catch_unwind(AssertUnwindSafe(|| string(&mut env, &path).and_then(|p| needs_password(Path::new(&p)))));
    match r {
        Ok(Ok(b)) => b as jboolean,
        Ok(Err(e)) => {
            throw(&mut env, code_of(&e), &format!("{e:#}"));
            0
        }
        Err(_) => {
            throw(&mut env, ERR_GENERIC, "internal error in the archive engine");
            0
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rustyfiles_android_core_RustyCore_listArchive<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    path: JString<'l>,
    password: JString<'l>,
) -> jstring {
    answer(&mut env, |env| {
        let p = string(env, &path)?;
        let pw = opt_string(env, &password)?;
        list(Path::new(&p), pw)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rustyfiles_android_core_RustyCore_extract<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    archive: JString<'l>,
    dest: JString<'l>,
    password: JString<'l>,
    only: JObjectArray<'l>,
    smart: jboolean,
    listener: JObject<'l>,
) -> jstring {
    answer(&mut env, |env| {
        let a = string(env, &archive)?;
        let d = string(env, &dest)?;
        let pw = opt_string(env, &password)?;
        let only = string_array(env, &only)?;
        let l = Listener::new(env, &listener);
        extract(Path::new(&a), Path::new(&d), pw, only, smart != 0, &mut |p| l.progress(p), &|| l.cancelled())
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rustyfiles_android_core_RustyCore_compress<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    sources: JObjectArray<'l>,
    dest: JString<'l>,
    format: jint,
    level: jint,
    password: JString<'l>,
    listener: JObject<'l>,
) -> jstring {
    answer(&mut env, |env| {
        let src: Vec<PathBuf> = string_array(env, &sources)?.into_iter().map(PathBuf::from).collect();
        let d = string(env, &dest)?;
        let pw = opt_string(env, &password)?;
        let l = Listener::new(env, &listener);
        compress(&src, Path::new(&d), format, level.clamp(0, 9) as u32, pw, &mut |p| l.progress(p), &|| l.cancelled())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rf-android-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn make_zip(path: &Path) {
        let f = fs::File::create(path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let o = zip::write::SimpleFileOptions::default();
        z.add_directory("docs/", o).unwrap();
        z.start_file("docs/a.txt", o).unwrap();
        z.write_all(b"hello").unwrap();
        z.start_file("b.txt", o).unwrap();
        z.write_all(b"world!").unwrap();
        z.finish().unwrap();
    }

    #[test]
    fn lists_a_zip() {
        let d = tmp("list");
        let z = d.join("t.zip");
        make_zip(&z);
        let l = list(&z, None).unwrap();
        assert!(!l.truncated);
        let mut names: Vec<_> = l.entries.iter().map(|e| (e.path.trim_end_matches('/').to_string(), e.dir, e.size)).collect();
        names.sort();
        assert_eq!(names, vec![("b.txt".into(), false, 6), ("docs".into(), true, 0), ("docs/a.txt".into(), false, 5)]);
        let json = serde_json::to_string(&l).unwrap();
        assert!(json.contains("\"path\":\"b.txt\""));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn extracts_all_and_only_some() {
        let d = tmp("extract");
        let z = d.join("t.zip");
        make_zip(&z);
        let out = d.join("out");
        let s = extract(&z, &out, None, Vec::new(), false, &mut |_| {}, &|| false).unwrap();
        assert_eq!(s.files, 2);
        assert_eq!(fs::read_to_string(out.join("docs/a.txt")).unwrap(), "hello");
        // again into the same folder: nothing is replaced, the new files are renamed
        let s2 = extract(&z, &out, None, Vec::new(), false, &mut |_| {}, &|| false).unwrap();
        assert_eq!(s2.renamed, 2);
        let only = d.join("only");
        let s3 = extract(&z, &only, None, vec!["docs".into()], false, &mut |_| {}, &|| false).unwrap();
        assert_eq!(s3.files, 1);
        assert!(!only.join("b.txt").exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn smart_extract_makes_a_named_folder() {
        let d = tmp("smart");
        let z = d.join("photos.zip");
        make_zip(&z);
        let s = extract(&z, &d, None, Vec::new(), true, &mut |_| {}, &|| false).unwrap();
        assert!(s.folder.ends_with("photos"), "{}", s.folder);
        assert!(d.join("photos/b.txt").exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn compress_then_list_round_trip_with_password() {
        let d = tmp("compress");
        fs::create_dir_all(d.join("src/sub")).unwrap();
        fs::write(d.join("src/sub/x.txt"), b"abc").unwrap();
        for (fmt, ext) in [(0, "zip"), (1, "7z"), (2, "tar.zst"), (3, "tar"), (4, "tar.gz")] {
            let dest = d.join(format!("out.{ext}"));
            let c = compress(&[d.join("src")], &dest, fmt, 5, None, &mut |_| {}, &|| false).unwrap();
            assert_eq!(c.files, 1, "{ext}");
            let l = list(Path::new(&c.path), None).unwrap();
            assert!(l.entries.iter().any(|e| e.path.ends_with("sub/x.txt")), "{ext}");
        }
        let enc = compress(&[d.join("src")], &d.join("secret.7z"), 1, 5, Some("pw".into()), &mut |_| {}, &|| false).unwrap();
        let e = list(Path::new(&enc.path), None).unwrap_err();
        assert_eq!(code_of(&e), ERR_PASSWORD_REQUIRED);
        let e = list(Path::new(&enc.path), Some("nope".into())).unwrap_err();
        assert_eq!(code_of(&e), ERR_PASSWORD_WRONG);
        assert!(list(Path::new(&enc.path), Some("pw".into())).is_ok());
        assert!(needs_password(Path::new(&enc.path)).unwrap());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn cancel_and_unsupported_have_codes() {
        let d = tmp("cancel");
        let z = d.join("t.zip");
        make_zip(&z);
        let e = extract(&z, &d.join("o"), None, Vec::new(), false, &mut |_| {}, &|| true).unwrap_err();
        assert_eq!(code_of(&e), ERR_CANCELLED);
        let e = list(&d.join("notes.txt"), None).unwrap_err();
        assert_eq!(code_of(&e), ERR_UNSUPPORTED);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn messages_are_in_english() {
        init();
        assert_eq!(english("Parola yanlış"), "Wrong password");
        assert_eq!(english("not a key"), "not a key");
    }
}
