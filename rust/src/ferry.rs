//! Ferry on Android: rustyfiles' AirDrop-like sending between the devices of one network, through its own crate `rf-nearby`
//! (mDNS / DNS-SD discovery, QUIC with mutual TLS 1.3, BLAKE3-checked files, six-digit pairing). Because it is the very same crate
//! the Windows, macOS and Linux apps use, an Android phone and a rustyfiles PC see each other and send both ways
//! (docs/nearby-protocol.md upstream).
//!
//! Everything `rf-nearby` tells the app arrives here on its own threads and goes to the app as one call,
//! `FerryListener.onEvent(kind, json)`, so the Kotlin side is a single `when` over a handful of kinds.

use std::sync::{Arc, Mutex};

use rf_nearby::{EstimateSource, LinkKind, NearbyListener, NetStatus, Offer, Peer, SpeedResult, TransferResult, Visibility};
use serde_json::{Value, json};

/// Where the events go: the Java listener in the app, a channel in the tests.
pub trait Sink: Send + Sync {
    fn emit(&self, kind: &str, json: String);
}

pub fn peer_json(p: &Peer) -> Value {
    json!({
        "id": p.id,
        "name": p.name,
        "os": p.os,
        "trusted": p.trusted,
        "link": match p.link_kind { LinkKind::Unknown => "unknown", LinkKind::Wifi => "wifi", LinkKind::Ethernet => "ethernet", LinkKind::Other => "other" },
        "linkMbps": p.link_mbps,
        "estimateBps": p.estimate_bps,
        "estimateSource": match p.estimate_source { EstimateSource::Unknown => "unknown", EstimateSource::Link => "link", EstimateSource::Transfer => "transfer", EstimateSource::Measured => "measured" },
        "rttMs": p.rtt_ms,
    })
}

pub fn peers_json(peers: &[Peer]) -> String {
    Value::Array(peers.iter().map(peer_json).collect()).to_string()
}

fn offer_json(o: &Offer) -> String {
    json!({
        "id": o.id,
        "transfer": o.transfer,
        "fromId": o.from_id,
        "fromName": o.from_name,
        "fromOs": o.from_os,
        "trusted": o.trusted,
        "names": o.names,
        "fileCount": o.file_count,
        "totalBytes": o.total_bytes,
    })
    .to_string()
}

pub fn visibility_code(v: Visibility) -> i32 {
    match v {
        Visibility::Off => 0,
        Visibility::Trusted => 1,
        Visibility::Everyone => 2,
    }
}

pub fn visibility_of(code: i32) -> Visibility {
    match code {
        0 => Visibility::Off,
        2 => Visibility::Everyone,
        _ => Visibility::Trusted,
    }
}

/// `rf-nearby`'s listener, turned into events for a [`Sink`].
pub struct Bridge<S: Sink>(pub S);

impl<S: Sink> NearbyListener for Bridge<S> {
    fn peers_changed(&self, peers: Vec<Peer>) {
        self.0.emit("peers", peers_json(&peers));
    }
    fn offer(&self, offer: Offer) {
        self.0.emit("offer", offer_json(&offer));
    }
    fn receiving(&self, offer: Offer) {
        self.0.emit("receiving", offer_json(&offer));
    }
    fn progress(&self, transfer: u64, done: u64, total: u64) {
        self.0.emit("progress", json!({ "transfer": transfer, "done": done, "total": total }).to_string());
    }
    fn finished(&self, transfer: u64, r: TransferResult) {
        self.0.emit("finished", json!({ "transfer": transfer, "ok": r.ok, "cancelled": r.cancelled, "error": r.error, "paths": r.paths }).to_string());
    }
    fn pairing_code(&self, peer: String, code: String) {
        self.0.emit("pairingCode", json!({ "peer": peer, "code": code }).to_string());
    }
    fn paired(&self, peer: String, ok: bool) {
        self.0.emit("paired", json!({ "peer": peer, "ok": ok }).to_string());
    }
    fn visibility_changed(&self, v: Visibility) {
        self.0.emit("visibility", json!({ "visibility": visibility_code(v) }).to_string());
    }
    fn speed_measured(&self, peer: String, r: SpeedResult) {
        self.0.emit("speed", json!({ "peer": peer, "ok": r.ok, "upBps": r.up_bps, "downBps": r.down_bps, "rttMs": r.rtt_ms, "error": r.error }).to_string());
    }
    fn status(&self, s: NetStatus) {
        let v = match s {
            NetStatus::Ready => json!({ "ready": true, "reason": null }),
            NetStatus::DiscoveryUnavailable { reason } => json!({ "ready": false, "reason": reason }),
        };
        self.0.emit("status", v.to_string());
    }
}

/// The one Ferry of the process (the app starts it once and stops it when Ferry is turned off).
pub static FERRY: Mutex<Option<Arc<rf_nearby::Nearby>>> = Mutex::new(None);

pub fn current() -> Option<Arc<rf_nearby::Nearby>> {
    FERRY.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

// ---------------------------------------------------------------- JNI

pub mod jni_api {
    use super::*;
    use crate::{opt_string, string, string_array, throw, ERR_GENERIC};
    use jni::objects::{GlobalRef, JClass, JObject, JObjectArray, JString, JValue};
    use jni::sys::{jboolean, jint, jlong, jstring};
    use jni::{JNIEnv, JavaVM};
    use std::panic::{AssertUnwindSafe, catch_unwind};

    /// The app's `FerryListener`, called from rf-nearby's threads (attached to the JVM once, as daemons).
    struct JavaSink {
        vm: JavaVM,
        listener: GlobalRef,
    }

    impl Sink for JavaSink {
        fn emit(&self, kind: &str, json: String) {
            let Ok(mut env) = self.vm.attach_current_thread_as_daemon() else { return };
            let _ = env.with_local_frame(8, |env| -> jni::errors::Result<()> {
                let k = env.new_string(kind)?;
                let j = env.new_string(&json)?;
                env.call_method(self.listener.as_obj(), "onEvent", "(Ljava/lang/String;Ljava/lang/String;)V", &[JValue::Object(&k), JValue::Object(&j)])?;
                Ok(())
            });
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_describe();
                let _ = env.exception_clear();
            }
        }
    }

    fn with_ferry<T>(env: &mut JNIEnv, fallback: T, f: impl FnOnce(&mut JNIEnv, &rf_nearby::Nearby) -> anyhow::Result<T>) -> T {
        let Some(n) = current() else {
            throw(env, ERR_GENERIC, "Ferry is not running");
            return fallback;
        };
        match catch_unwind(AssertUnwindSafe(|| f(env, &n))) {
            Ok(Ok(v)) => v,
            Ok(Err(e)) => {
                throw(env, ERR_GENERIC, &format!("{e:#}"));
                fallback
            }
            Err(_) => {
                throw(env, ERR_GENERIC, "internal error in Ferry");
                fallback
            }
        }
    }

    fn jstr(env: &mut JNIEnv, s: String) -> jstring {
        env.new_string(s).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_rustyfiles_android_core_FerryCore_start<'l>(
        mut env: JNIEnv<'l>,
        _: JClass<'l>,
        name: JString<'l>,
        state_dir: JString<'l>,
        inbox: JString<'l>,
        auto_accept_trusted: jboolean,
        everyone_minutes: jint,
        listener: JObject<'l>,
    ) -> jboolean {
        let r = (|| -> anyhow::Result<()> {
            let mut slot = FERRY.lock().unwrap_or_else(|e| e.into_inner());
            if slot.is_some() {
                return Ok(());
            }
            let cfg = rf_nearby::Config {
                name: string(&mut env, &name)?,
                os: "Android".into(),
                state_dir: string(&mut env, &state_dir)?,
                inbox: string(&mut env, &inbox)?,
                auto_accept_trusted: auto_accept_trusted != 0,
                port: 0,
                discovery: true,
                everyone_minutes: everyone_minutes.max(0) as u32,
                local_only: false,
            };
            let sink = JavaSink { vm: env.get_java_vm()?, listener: env.new_global_ref(&listener)? };
            let n = rf_nearby::Nearby::start(cfg, Arc::new(Bridge(sink)))?;
            *slot = Some(n);
            Ok(())
        })();
        match r {
            Ok(()) => 1,
            Err(e) => {
                throw(&mut env, ERR_GENERIC, &format!("{e:#}"));
                0
            }
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_rustyfiles_android_core_FerryCore_stop<'l>(_env: JNIEnv<'l>, _: JClass<'l>) {
        let n = FERRY.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(n) = n {
            n.stop();
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_rustyfiles_android_core_FerryCore_isRunning<'l>(_env: JNIEnv<'l>, _: JClass<'l>) -> jboolean {
        current().is_some() as jboolean
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_rustyfiles_android_core_FerryCore_info<'l>(mut env: JNIEnv<'l>, _: JClass<'l>) -> jstring {
        let s = with_ferry(&mut env, String::new(), |_, n| {
            Ok(json!({ "id": n.id(), "fingerprint": n.fingerprint(), "port": n.port(), "visibility": visibility_code(n.visibility()) }).to_string())
        });
        jstr(&mut env, s)
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_rustyfiles_android_core_FerryCore_setVisibility<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, v: jint) {
        with_ferry(&mut env, (), |_, n| Ok(n.set_visibility(visibility_of(v))));
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_rustyfiles_android_core_FerryCore_refresh<'l>(mut env: JNIEnv<'l>, _: JClass<'l>) {
        with_ferry(&mut env, (), |_, n| Ok(n.refresh()));
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_rustyfiles_android_core_FerryCore_peers<'l>(mut env: JNIEnv<'l>, _: JClass<'l>) -> jstring {
        let s = with_ferry(&mut env, String::from("[]"), |_, n| Ok(peers_json(&n.peers())));
        jstr(&mut env, s)
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_rustyfiles_android_core_FerryCore_trusted<'l>(mut env: JNIEnv<'l>, _: JClass<'l>) -> jstring {
        let s = with_ferry(&mut env, String::from("[]"), |_, n| Ok(peers_json(&n.trusted())));
        jstr(&mut env, s)
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_rustyfiles_android_core_FerryCore_send<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, peer: JString<'l>, paths: JObjectArray<'l>) -> jlong {
        with_ferry(&mut env, -1, |env, n| {
            let p = string(env, &peer)?;
            let paths = string_array(env, &paths)?;
            Ok(n.send(p, paths)? as jlong)
        })
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_rustyfiles_android_core_FerryCore_sendToAddress<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, address: JString<'l>, paths: JObjectArray<'l>) -> jlong {
        with_ferry(&mut env, -1, |env, n| {
            let a = string(env, &address)?;
            let paths = string_array(env, &paths)?;
            Ok(n.send_to_address(a, paths)? as jlong)
        })
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_rustyfiles_android_core_FerryCore_accept<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, offer: jlong, dest: JString<'l>) {
        with_ferry(&mut env, (), |env, n| {
            let d = string(env, &dest)?;
            n.accept(offer as u64, d);
            Ok(())
        });
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_rustyfiles_android_core_FerryCore_reject<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, offer: jlong) {
        with_ferry(&mut env, (), |_, n| Ok(n.reject(offer as u64)));
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_rustyfiles_android_core_FerryCore_pair<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, peer: JString<'l>) {
        with_ferry(&mut env, (), |env, n| {
            let p = string(env, &peer)?;
            Ok(n.pair(p)?)
        });
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_rustyfiles_android_core_FerryCore_pairWithAddress<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, address: JString<'l>, peer: JString<'l>) {
        with_ferry(&mut env, (), |env, n| {
            let a = string(env, &address)?;
            let p = opt_string(env, &peer)?.unwrap_or_default();
            Ok(n.pair_with_address(a, p)?)
        });
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_rustyfiles_android_core_FerryCore_confirmPairing<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, peer: JString<'l>, ok: jboolean) {
        with_ferry(&mut env, (), |env, n| {
            let p = string(env, &peer)?;
            n.confirm_pairing(p, ok != 0);
            Ok(())
        });
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_rustyfiles_android_core_FerryCore_forget<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, peer: JString<'l>) {
        with_ferry(&mut env, (), |env, n| {
            let p = string(env, &peer)?;
            Ok(n.forget(p)?)
        });
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_rustyfiles_android_core_FerryCore_cancel<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, transfer: jlong) {
        with_ferry(&mut env, (), |_, n| Ok(n.cancel(transfer as u64)));
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_rustyfiles_android_core_FerryCore_setLink<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, kind: jint, mbps: jint) {
        let k = match kind {
            1 => LinkKind::Wifi,
            2 => LinkKind::Ethernet,
            3 => LinkKind::Other,
            _ => LinkKind::Unknown,
        };
        with_ferry(&mut env, (), |_, n| Ok(n.set_link(k, mbps.max(0) as u32)));
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_rustyfiles_android_core_FerryCore_measureSpeed<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, peer: JString<'l>) -> jlong {
        with_ferry(&mut env, -1, |env, n| {
            let p = string(env, &peer)?;
            Ok(n.measure_speed(p)? as jlong)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    struct Chan(Mutex<mpsc::Sender<(String, String)>>);
    impl Sink for Chan {
        fn emit(&self, kind: &str, json: String) {
            let _ = self.0.lock().unwrap().send((kind.to_string(), json));
        }
    }

    fn start(name: &str, dir: &std::path::Path) -> (Arc<rf_nearby::Nearby>, mpsc::Receiver<(String, String)>) {
        let (tx, rx) = mpsc::channel();
        let cfg = rf_nearby::Config {
            name: name.into(),
            os: "Android".into(),
            state_dir: dir.join("state").display().to_string(),
            inbox: dir.join("inbox").display().to_string(),
            auto_accept_trusted: false,
            port: 0,
            discovery: false,
            everyone_minutes: 0,
            local_only: true,
        };
        (rf_nearby::Nearby::start(cfg, Arc::new(Bridge(Chan(Mutex::new(tx))))).unwrap(), rx)
    }

    fn wait(rx: &mpsc::Receiver<(String, String)>, kind: &str) -> Value {
        let end = std::time::Instant::now() + Duration::from_secs(30);
        while std::time::Instant::now() < end {
            if let Ok((k, j)) = rx.recv_timeout(Duration::from_millis(200))
                && k == kind
            {
                return serde_json::from_str(&j).unwrap();
            }
        }
        panic!("no {kind} event");
    }

    /// Two Ferry instances on this machine: one offers a folder, the other takes it; the events the app reads come through as
    /// JSON with the fields the Kotlin side expects.
    #[test]
    fn sends_a_folder_between_two_devices() {
        let root = std::env::temp_dir().join(format!("rf-android-ferry-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (a, b) = (root.join("a"), root.join("b"));
        std::fs::create_dir_all(a.join("send/photos")).unwrap();
        std::fs::write(a.join("send/photos/one.jpg"), vec![7u8; 300_000]).unwrap();
        std::fs::write(a.join("send/note.txt"), b"hi from android").unwrap();
        let (na, ra) = start("Phone", &a);
        let (nb, rb) = start("PC", &b);
        assert_eq!(wait(&ra, "status")["ready"], true);
        nb.set_visibility(Visibility::Everyone);
        let tid = na.send_to_address(format!("127.0.0.1:{}", nb.port()), vec![a.join("send").display().to_string()]).unwrap();
        let offer = wait(&rb, "offer");
        assert_eq!(offer["fromName"], "Phone");
        assert_eq!(offer["fromOs"], "Android");
        assert_eq!(offer["fileCount"], 2);
        assert_eq!(offer["names"][0], "send");
        let dest = b.join("got");
        std::fs::create_dir_all(&dest).unwrap();
        nb.accept(offer["id"].as_u64().unwrap(), dest.display().to_string());
        let done = wait(&ra, "finished");
        assert_eq!(done["transfer"], tid);
        assert_eq!(done["ok"], true, "{done}");
        let got = wait(&rb, "finished");
        assert_eq!(got["ok"], true, "{got}");
        assert_eq!(std::fs::read_to_string(dest.join("send/note.txt")).unwrap(), "hi from android");
        assert_eq!(std::fs::read(dest.join("send/photos/one.jpg")).unwrap().len(), 300_000);
        na.stop();
        nb.stop();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn visibility_codes_round_trip() {
        for v in [Visibility::Off, Visibility::Trusted, Visibility::Everyone] {
            assert_eq!(visibility_of(visibility_code(v)), v);
        }
    }
}
