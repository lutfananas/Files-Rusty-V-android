//! The whole native surface is one function: a JSON request in, a JSON reply out.
//!
//! No raw pointer ever reaches Kotlin. Running jobs are addressed by an id that the caller picks,
//! so a late "cancel" for a finished job is harmless instead of a use-after-free.

use jni::{
    objects::{JClass, JString},
    sys::jstring,
    JNIEnv,
};
use nexus_core::{
    archive, entry, fuzzy, index::Index, ops, preview, sysinfo, Error, ErrorKind, Job, Kind, ListOptions, Result,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    panic::{catch_unwind, AssertUnwindSafe},
    path::PathBuf,
    sync::{Arc, LazyLock, Mutex, MutexGuard, RwLock},
};

static JOBS: LazyLock<Mutex<HashMap<u64, Arc<Job>>>> = LazyLock::new(Default::default);
static INDEX: RwLock<Option<Arc<Index>>> = RwLock::new(None);

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Request {
    List {
        path: PathBuf,
        #[serde(default)]
        options: ListOptions,
    },
    Stat {
        path: PathBuf,
    },
    CreateDir {
        parent: PathBuf,
        name: String,
    },
    CreateFile {
        parent: PathBuf,
        name: String,
    },
    Rename {
        path: PathBuf,
        name: String,
    },
    Copy {
        sources: Vec<PathBuf>,
        dest: PathBuf,
        conflict: ops::Conflict,
        job: u64,
    },
    Move {
        sources: Vec<PathBuf>,
        dest: PathBuf,
        conflict: ops::Conflict,
        job: u64,
    },
    Delete {
        paths: Vec<PathBuf>,
        job: u64,
    },
    Measure {
        paths: Vec<PathBuf>,
        job: u64,
    },
    Zip {
        sources: Vec<PathBuf>,
        dest: PathBuf,
        name: String,
        job: u64,
    },
    Unzip {
        archive: PathBuf,
        dest: PathBuf,
        job: u64,
    },
    Sha256 {
        path: PathBuf,
        job: u64,
    },
    ReadText {
        path: PathBuf,
        max: usize,
    },
    WriteText {
        path: PathBuf,
        text: String,
    },
    IndexBuild {
        root: PathBuf,
        cache: PathBuf,
        job: u64,
    },
    IndexLoad {
        cache: PathBuf,
    },
    IndexSearch {
        query: String,
        kind: Option<Kind>,
        limit: usize,
    },
    IndexStats {
        largest: usize,
    },
    Rank {
        query: String,
        names: Vec<String>,
    },
    System,
    Progress {
        job: u64,
    },
    Cancel {
        job: u64,
    },
}

/// Registers a job for the duration of a call, also when the call fails or panics.
struct JobGuard(u64, Arc<Job>);

fn jobs() -> MutexGuard<'static, HashMap<u64, Arc<Job>>> {
    // The map stays valid even if a holder panicked.
    JOBS.lock().unwrap_or_else(|e| e.into_inner())
}

impl JobGuard {
    fn new(id: u64) -> Self {
        let job = Arc::new(Job::default());
        jobs().insert(id, job.clone());
        JobGuard(id, job)
    }
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        jobs().remove(&self.0);
    }
}

fn index() -> Result<Arc<Index>> {
    INDEX
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .ok_or_else(|| Error::new(ErrorKind::NotFound, "Files are not indexed yet"))
}

fn set_index(i: Index) -> usize {
    let len = i.len();
    *INDEX.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(i));
    len
}

fn to_json(v: impl Serialize) -> Result<Value> {
    serde_json::to_value(v).map_err(|e| Error::new(ErrorKind::Io, e.to_string()))
}

fn handle(request: Request) -> Result<Value> {
    use Request::*;
    match request {
        List { path, options } => to_json(entry::list_dir(&path, &options)?),
        Stat { path } => to_json(entry::Entry::from_path(&path)?),
        CreateDir { parent, name } => to_json(ops::create_dir(&parent, &name)?),
        CreateFile { parent, name } => to_json(ops::create_file(&parent, &name)?),
        Rename { path, name } => to_json(ops::rename(&path, &name)?),
        Copy { sources, dest, conflict, job } => to_json(ops::copy(&sources, &dest, conflict, &JobGuard::new(job).1)?),
        Move { sources, dest, conflict, job } => {
            to_json(ops::move_to(&sources, &dest, conflict, &JobGuard::new(job).1)?)
        }
        Delete { paths, job } => to_json(ops::delete(&paths, &JobGuard::new(job).1)?),
        Measure { paths, job } => {
            let job = JobGuard::new(job);
            ops::measure_all(&paths, &job.1)?;
            to_json(job.1.progress())
        }
        Zip { sources, dest, name, job } => to_json(archive::create(&sources, &dest, &name, &JobGuard::new(job).1)?),
        Unzip { archive, dest, job } => to_json(archive::extract(&archive, &dest, &JobGuard::new(job).1)?),
        Sha256 { path, job } => to_json(preview::sha256(&path, &JobGuard::new(job).1)?),
        ReadText { path, max } => to_json(preview::read_text(&path, max)?),
        WriteText { path, text } => to_json(ops::write_text(&path, &text)?),
        IndexBuild { root, cache, job } => {
            let built = Index::build(&root, &JobGuard::new(job).1)?;
            // Without the cache the next start is merely slower.
            let _ = built.save(&cache);
            to_json(set_index(built))
        }
        IndexLoad { cache } => to_json(set_index(Index::load(&cache)?)),
        IndexSearch { query, kind, limit } => to_json(index()?.search(&query, kind, limit)),
        IndexStats { largest } => to_json(index()?.stats(largest)),
        Rank { query, names } => to_json(fuzzy::rank(&query, &names)),
        System => to_json(sysinfo::snapshot()),
        Progress { job } => {
            let job = jobs().get(&job).cloned();
            to_json(job.map(|j| j.progress()))
        }
        Cancel { job } => {
            if let Some(j) = jobs().get(&job) {
                j.cancel();
            }
            Ok(Value::Null)
        }
    }
}

/// Always answers with `{"ok": …}` or `{"error": {"kind", "message"}}`.
pub fn dispatch(request: &str) -> String {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let request = serde_json::from_str(request).map_err(|e| Error::invalid(e.to_string()))?;
        handle(request)
    }))
    .unwrap_or_else(|_| Err(Error::new(ErrorKind::Io, "The engine hit an internal error")));
    match result {
        Ok(v) => json!({ "ok": v }),
        Err(e) => json!({ "error": { "kind": e.kind.as_str(), "message": e.message } }),
    }
    .to_string()
}

#[no_mangle]
pub extern "system" fn Java_dev_nexus_engine_NativeBridge_call<'l>(
    mut env: JNIEnv<'l>,
    _class: JClass<'l>,
    request: JString<'l>,
) -> jstring {
    let reply = match env.get_string(&request) {
        Ok(s) => dispatch(&String::from(s)),
        Err(e) => json!({ "error": { "kind": "INVALID_INPUT", "message": e.to_string() } }).to_string(),
    };
    // Null leaves the pending Java exception (out of memory) to surface in Kotlin.
    env.new_string(reply).map_or(std::ptr::null_mut(), |s| s.into_raw())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, thread, time::Duration};

    fn call(v: Value) -> Value {
        serde_json::from_str(&dispatch(&v.to_string())).unwrap()
    }

    #[test]
    fn replies_are_enveloped() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.txt"), "x").unwrap();
        let r = call(json!({"op": "list", "path": d.path(), "options": {"sort": "SIZE", "showHidden": true}}));
        assert_eq!(r["ok"][0]["name"], "a.txt");
        assert_eq!(r["ok"][0]["kind"], "DOCUMENT");
        let r = call(json!({"op": "list", "path": d.path().join("gone")}));
        assert_eq!(r["error"]["kind"], "NOT_FOUND");
        assert_eq!(call(json!({"op": "nonsense"}))["error"]["kind"], "INVALID_INPUT");
        assert!(dispatch("not json").contains("INVALID_INPUT"));
        assert_eq!(call(json!({"op": "rank", "query": "b", "names": ["a", "b"]}))["ok"], json!([1]));
    }

    #[test]
    fn index_lifecycle_and_unknown_jobs() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("nota.pdf"), "x").unwrap();
        let cache = tempfile::tempdir().unwrap();
        let c = cache.path().join("i");
        assert_eq!(call(json!({"op": "indexBuild", "root": d.path(), "cache": c, "job": 90}))["ok"], 1);
        assert_eq!(call(json!({"op": "indexLoad", "cache": c}))["ok"], 1);
        let r = call(json!({"op": "indexSearch", "query": "nota", "kind": null, "limit": 5}));
        assert_eq!(r["ok"][0]["name"], "nota.pdf");
        assert_eq!(call(json!({"op": "progress", "job": 12345})), json!({"ok": null}));
        assert_eq!(call(json!({"op": "cancel", "job": 12345})), json!({"ok": null}));
    }

    #[test]
    fn a_running_job_can_be_cancelled_from_another_thread() {
        let d = tempfile::tempdir().unwrap();
        let big = d.path().join("big");
        // Sparse, so it costs no disk space on the source side.
        fs::File::create(&big).unwrap().set_len(4 << 30).unwrap();
        let req = json!({"op": "sha256", "path": big, "job": 7});
        let t = thread::spawn(move || call(req));
        while call(json!({"op": "progress", "job": 7}))["ok"]["bytesDone"].as_u64().unwrap_or(0) == 0 {
            thread::sleep(Duration::from_millis(2));
        }
        call(json!({"op": "cancel", "job": 7}));
        assert_eq!(t.join().unwrap()["error"]["kind"], "CANCELLED");
        assert_eq!(call(json!({"op": "progress", "job": 7})), json!({"ok": null}));
    }
}
