//! Calling Android's framework from Rust. There is no Java code in this app.
use anyhow::{Result, anyhow};
use jni::objects::{GlobalRef, JObject, JObjectArray, JString, JValue, JValueOwned};
use jni::{JNIEnv, JavaVM};
use std::sync::Arc;

pub use jni::objects::JObject as Obj;
pub type Env<'a> = JNIEnv<'a>;

pub struct Jvm {
    vm: JavaVM,
    activity: GlobalRef,
}
impl Jvm {
    /// # Safety
    /// Both pointers must come from the running activity.
    pub unsafe fn new(vm: *mut std::ffi::c_void, activity: *mut std::ffi::c_void) -> Result<Arc<Self>> {
        let vm = unsafe { JavaVM::from_raw(vm.cast()) }?;
        let env = vm.attach_current_thread_permanently()?;
        let activity = env.new_global_ref(unsafe { JObject::from_raw(activity.cast()) })?;
        drop(env);
        Ok(Arc::new(Self { vm, activity }))
    }
    /// Runs `f` with a JNI environment. Local references are freed afterwards and a pending
    /// Java exception becomes an error, so neither can leak into the next call.
    pub fn with<T>(&self, f: impl FnOnce(&mut Env, &JObject) -> Result<T>) -> Result<T> {
        let mut env = self.vm.attach_current_thread_permanently()?;
        let r = env.with_local_frame(48, |env| f(env, self.activity.as_obj()));
        if env.exception_check()? {
            let what = env.exception_occurred()?;
            env.exception_clear()?;
            let text = env.call_method(&what, "toString", "()Ljava/lang/String;", &[]).and_then(|v| v.l()).ok().and_then(|s| text(&mut env, &s));
            let _ = env.exception_clear();
            return Err(anyhow!("{}", text.unwrap_or_else(|| "Java exception".into())));
        }
        r
    }
    /// Same, for calls whose failure is only worth a line in the log.
    pub fn quiet(&self, what: &str, f: impl FnOnce(&mut Env, &JObject) -> Result<()>) {
        if let Err(e) = self.with(f) {
            log::warn!("{what}: {e}");
        }
    }
}

pub fn text(env: &mut Env, s: &JObject) -> Option<String> {
    if s.is_null() {
        return None;
    }
    let s: &JString = s.into();
    env.get_string(s).ok().map(|s| s.into())
}
pub fn call<'a>(env: &mut Env<'a>, o: &JObject, name: &str, sig: &str, args: &[JValue]) -> Result<JValueOwned<'a>> {
    env.call_method(o, name, sig, args).map_err(|e| anyhow!("{name}: {e}"))
}
pub fn obj<'a>(env: &mut Env<'a>, o: &JObject, name: &str, sig: &str, args: &[JValue]) -> Result<JObject<'a>> {
    Ok(call(env, o, name, sig, args)?.l()?)
}
pub fn sobj<'a>(env: &mut Env<'a>, class: &str, name: &str, sig: &str, args: &[JValue]) -> Result<JObject<'a>> {
    env.call_static_method(class, name, sig, args).and_then(|v| v.l()).map_err(|e| anyhow!("{class}.{name}: {e}"))
}
pub fn new<'a>(env: &mut Env<'a>, class: &str, sig: &str, args: &[JValue]) -> Result<JObject<'a>> {
    env.new_object(class, sig, args).map_err(|e| anyhow!("new {class}: {e}"))
}
pub fn str<'a>(env: &mut Env<'a>, s: &str) -> Result<JObject<'a>> {
    Ok(env.new_string(s)?.into())
}
pub fn strings<'a>(env: &mut Env<'a>, v: &[&str]) -> Result<JObjectArray<'a>> {
    let a = env.new_object_array(v.len() as i32, "java/lang/String", JObject::null())?;
    for (i, s) in v.iter().enumerate() {
        let s = env.new_string(s)?;
        env.set_object_array_element(&a, i as i32, &s)?;
        env.delete_local_ref(s)?;
    }
    Ok(a)
}
pub fn service<'a>(env: &mut Env<'a>, activity: &JObject, name: &str) -> Result<JObject<'a>> {
    let n = str(env, name)?;
    obj(env, activity, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[(&n).into()])
}
