//! What `dumpsys SERVICE ARGS` prints, without starting a process for it.
//!
//! The binder library of the system is loaded at run time. Where that fails, `dumpsys` is started.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::io::{PipeWriter, Read};
use std::os::fd::AsRawFd;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

type CheckService = unsafe extern "C" fn(*const c_char) -> *mut c_void;
type Dump = unsafe extern "C" fn(*mut c_void, c_int, *const *const c_char, u32) -> c_int;

unsafe extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
}

struct Binder {
    check_service: CheckService,
    dump: Dump,
}

fn binder() -> Option<&'static Binder> {
    static BINDER: OnceLock<Option<Binder>> = OnceLock::new();
    BINDER
        .get_or_init(|| {
            const RTLD_NOW: c_int = 2;
            let symbol = |library, name: &CStr| {
                // SAFETY: the library handle is valid and the name ends in NUL.
                let found = unsafe { dlsym(library, name.as_ptr()) };
                (!found.is_null()).then_some(found)
            };
            // SAFETY: a library of the system, whose initialisers have no requirements.
            let library = unsafe { dlopen(c"libbinder_ndk.so".as_ptr(), RTLD_NOW) };
            if library.is_null() {
                return None;
            }
            let check_service = symbol(library, c"AServiceManager_checkService")?;
            let dump = symbol(library, c"AIBinder_dump")?;
            // SAFETY: the signatures are those of android/binder_manager.h and binder_ibinder.h.
            unsafe {
                Some(Binder {
                    check_service: std::mem::transmute::<*mut c_void, CheckService>(check_service),
                    dump: std::mem::transmute::<*mut c_void, Dump>(dump),
                })
            }
        })
        .as_ref()
}

pub struct Service {
    name: &'static str,
    /// Kept for the life of the process, which is why nothing releases it.
    direct: Option<(&'static Binder, *mut c_void)>,
}

impl Service {
    pub fn find(name: &'static str) -> Self {
        let direct = binder().and_then(|b| {
            let c_name = CString::new(name).ok()?;
            // SAFETY: the name ends in NUL; the result is null or a strong reference that is ours.
            let service = unsafe { (b.check_service)(c_name.as_ptr()) };
            (!service.is_null()).then_some((b, service))
        });
        Self { name, direct }
    }

    pub fn is_direct(&self) -> bool {
        self.direct.is_some()
    }

    /// Replaces the contents of `out`. It stays empty when the service gives no answer.
    pub fn dump(&self, args: &[&str], out: &mut Vec<u8>) {
        out.clear();
        if self.direct.is_some_and(|(b, service)| dump_direct(b, service, args, out).is_some()) {
            return;
        }
        out.clear();
        let child = Command::new("dumpsys").arg(self.name).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output();
        if let Ok(child) = child {
            out.extend_from_slice(&child.stdout);
        }
    }
}

fn dump_direct(b: &Binder, service: *mut c_void, args: &[&str], out: &mut Vec<u8>) -> Option<()> {
    let args: Vec<CString> = args.iter().map(|a| CString::new(*a)).collect::<Result<_, _>>().ok()?;
    let pointers: Vec<*const c_char> = args.iter().map(|a| a.as_ptr()).collect();
    let (mut reader, writer) = std::io::pipe().ok()?;
    // The call returns after the service has written everything, and a pipe holds only 64 KB, so
    // another thread has to read meanwhile.
    std::thread::scope(|scope| {
        let reading = scope.spawn(move || reader.read_to_end(out));
        let call = |writer: PipeWriter| {
            // SAFETY: the service reference, the descriptor and the arguments outlive the call.
            unsafe { (b.dump)(service, writer.as_raw_fd(), pointers.as_ptr(), pointers.len() as u32) }
            // The writer closes here, which ends the reading thread.
        };
        let status = call(writer);
        let read = reading.join().ok()?;
        (status == 0 && read.is_ok()).then_some(())
    })
}
