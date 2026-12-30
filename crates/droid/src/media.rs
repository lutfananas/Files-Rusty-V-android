//! New pictures and films for the phone's library.
use crate::jvm::{Env, Obj, call, new, obj, sobj, str};
use anyhow::{Result, ensure};
use jni::objects::JObject;
use std::fs::File;
use std::os::fd::FromRawFd;

pub const IMAGES: &str = "content://media/external/images/media";
pub const VIDEOS: &str = "content://media/external/video/media";

pub fn parse<'a>(env: &mut Env<'a>, s: &str) -> Result<Obj<'a>> {
    let s = str(env, s)?;
    sobj(env, "android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[(&s).into()])
}
pub fn resolver<'a>(env: &mut Env<'a>, act: &Obj) -> Result<Obj<'a>> {
    obj(env, act, "getContentResolver", "()Landroid/content/ContentResolver;", &[])
}
pub fn clear(env: &mut Env) {
    let _ = env.exception_clear();
}
pub fn open_fd(env: &mut Env, act: &Obj, u: &Obj, mode: &str) -> Result<File> {
    let r = resolver(env, act)?;
    let mode = str(env, mode)?;
    let p = obj(env, &r, "openFileDescriptor", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/os/ParcelFileDescriptor;", &[u.into(), (&mode).into()])?;
    ensure!(!p.is_null(), "no descriptor");
    let fd = call(env, &p, "detachFd", "()I", &[])?.i()?;
    // SAFETY: detachFd hands the descriptor over to us.
    Ok(unsafe { File::from_raw_fd(fd) })
}
pub fn put(env: &mut Env, v: &Obj, key: &str, val: &str) -> Result<()> {
    let (k, s) = (str(env, key)?, str(env, val)?);
    call(env, v, "put", "(Ljava/lang/String;Ljava/lang/String;)V", &[(&k).into(), (&s).into()])?;
    Ok(())
}
/// A new, still hidden item in the library.
pub fn insert_row<'a>(env: &mut Env<'a>, act: &Obj, video: bool, name: &str, mime: &str, taken: i64) -> Result<Obj<'a>> {
    let r = resolver(env, act)?;
    let v = new(env, "android/content/ContentValues", "()V", &[])?;
    put(env, &v, "_display_name", name)?;
    put(env, &v, "mime_type", mime)?;
    put(env, &v, "relative_path", "DCIM/Lumina/")?;
    put(env, &v, "is_pending", "1")?;
    if taken > 0 {
        put(env, &v, "datetaken", &taken.to_string())?;
    }
    let base = parse(env, if video { VIDEOS } else { IMAGES })?;
    let u = obj(env, &r, "insert", "(Landroid/net/Uri;Landroid/content/ContentValues;)Landroid/net/Uri;", &[(&base).into(), (&v).into()])?;
    ensure!(!u.is_null(), "MediaStore refused the new file");
    Ok(u)
}
/// The finished item shows up for everyone. Returns its id.
pub fn publish(env: &mut Env, act: &Obj, u: &Obj) -> Result<u64> {
    let r = resolver(env, act)?;
    let v = new(env, "android/content/ContentValues", "()V", &[])?;
    put(env, &v, "is_pending", "0")?;
    call(env, &r, "update", "(Landroid/net/Uri;Landroid/content/ContentValues;Landroid/os/Bundle;)I", &[u.into(), (&v).into(), (&JObject::null()).into()])?;
    let id = env.call_static_method("android/content/ContentUris", "parseId", "(Landroid/net/Uri;)J", &[u.into()])?.j()?;
    Ok(id as u64)
}
