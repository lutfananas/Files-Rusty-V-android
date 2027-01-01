//! The kind of a camera session. Android lets apps name one of the phone's maker, above 0x8000; the
//! Java side has a place for it (`SessionConfiguration`), the NDK always says 0. So the number is
//! put into the message on its way from this process to the camera service: `libbinder` hands every
//! message to the kernel with one call of `ioctl`, and only while a session is being set up, and
//! only on that thread, this looks at it first. Messages that do not look as expected stay as they are.
use droid::log;
use std::cell::Cell;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::OnceLock;

thread_local! {
    /// The kind to ask for, and whether it was written.
    static KIND: Cell<(i32, bool)> = const { Cell::new((0, false)) };
}
type Ioctl = unsafe extern "C" fn(c_int, c_int, *mut c_void) -> c_int;
static REAL: OnceLock<Ioctl> = OnceLock::new();

/// Runs `f`, which sets up a session, with this kind. False if the kind could not be passed on.
pub fn of_kind<R>(kind: i32, f: impl FnOnce() -> R) -> (R, bool) {
    if kind == 0 {
        return (f(), true);
    }
    if !listening() {
        return (f(), false);
    }
    KIND.set((kind, false));
    let r = f();
    let done = KIND.replace((0, false)).1;
    (r, done)
}

/// The kernel's `binder_write_read` and the head of its `binder_transaction_data`, as in
/// <linux/android/binder.h>.
#[repr(C)]
struct Talk {
    write_size: u64,
    write_done: u64,
    write: *mut u8,
    read_size: u64,
    read_done: u64,
    read: *mut u8,
}
#[repr(C)]
struct Sent {
    target: u64,
    cookie: u64,
    code: u32,
    flags: u32,
    pid: i32,
    uid: u32,
    size: u64,
    offsets_size: u64,
    data: *mut u8,
    offsets: *mut u8,
}
/// `_IOWR('b', 1, struct binder_write_read)`.
const WRITE_READ: u32 = 0xc030_6201;
/// `BC_TRANSACTION` and `BC_TRANSACTION_SG`, whose sizes are part of them.
const SEND: [u32; 2] = [0x4040_6300, 0x4048_6311];

unsafe extern "C" fn listen(fd: c_int, what: c_int, arg: *mut c_void) -> c_int {
    let (kind, done) = KIND.get();
    if kind != 0 && !done && what as u32 == WRITE_READ && !arg.is_null() {
        // SAFETY: the argument of this call is this structure; what it points to belongs to this
        // thread until the call returns.
        unsafe {
            let t = &*(arg as *const Talk);
            let all = t.write_size as usize;
            let mut at = t.write_done as usize;
            // A row of commands, each with as many bytes behind it as its bits 16 to 29 say.
            while !t.write.is_null() && at + 4 <= all {
                let c = (t.write.add(at) as *const u32).read_unaligned();
                let n = (c >> 16 & 0x3fff) as usize;
                if at + 4 + n > all {
                    break;
                }
                if SEND.contains(&c) {
                    let s = (t.write.add(at + 4) as *const Sent).read_unaligned();
                    if !s.data.is_null() && s.size > 0 && camera::lens::rename(std::slice::from_raw_parts_mut(s.data, s.size as usize), kind) {
                        KIND.set((kind, true));
                    }
                }
                at += 4 + n;
            }
        }
    }
    // SAFETY: set before this function is ever called.
    unsafe { REAL.get().unwrap()(fd, what, arg) }
}

/// Puts [`listen`] in the place where `libbinder` keeps the address of `ioctl`. Once.
fn listening() -> bool {
    static DONE: OnceLock<bool> = OnceLock::new();
    *DONE.get_or_init(|| {
        let mut slot = 0usize;
        // SAFETY: only reads the tables of loaded libraries.
        unsafe { libc::dl_iterate_phdr(Some(look), (&raw mut slot).cast()) };
        // SAFETY: the slot holds the address of a function with this shape; it is a word of its own,
        // so others see the old or the new one. Its page is writable only for the moment.
        let ok = slot != 0 && unsafe {
            let p = slot as *mut usize;
            let page = libc::sysconf(libc::_SC_PAGESIZE) as usize;
            let start = (slot & !(page - 1)) as *mut c_void;
            let now = p.read();
            now != 0 && REAL.set(std::mem::transmute::<usize, Ioctl>(now)).is_ok() && libc::mprotect(start, page, libc::PROT_READ | libc::PROT_WRITE) == 0 && {
                (*(p as *const std::sync::atomic::AtomicUsize)).store(listen as *const () as usize, std::sync::atomic::Ordering::SeqCst);
                libc::mprotect(start, page, libc::PROT_READ);
                true
            }
        };
        log::info!("sessions of the maker's kind: {}", if ok { "can be asked for" } else { "no way to ask" });
        ok
    })
}
/// Finds where `libbinder.so` keeps the address of `ioctl`.
unsafe extern "C" fn look(i: *mut libc::dl_phdr_info, _: usize, out: *mut c_void) -> c_int {
    // SAFETY: the tables of a loaded library, read as <elf.h> describes them.
    unsafe {
        let i = &*i;
        if i.dlpi_name.is_null() || !CStr::from_ptr(i.dlpi_name as *const c_char).to_bytes().ends_with(b"/libbinder.so") {
            return 0;
        }
        let base = i.dlpi_addr as usize;
        let heads = std::slice::from_raw_parts(i.dlpi_phdr, i.dlpi_phnum as usize);
        let Some(d) = heads.iter().find(|h| h.p_type == libc::PT_DYNAMIC) else { return 0 };
        let mut d = (base + d.p_vaddr as usize) as *const [usize; 2];
        // Names, symbols, and the two tables of addresses to fill in: where and how long.
        let (mut names, mut symbols, mut tables) = (0, 0, [(0usize, 0usize); 2]);
        while (*d)[0] != 0 {
            let [tag, v] = *d;
            match tag {
                5 => names = base + v,
                6 => symbols = base + v,
                23 => tables[0].0 = base + v,
                2 => tables[0].1 = v,
                7 => tables[1].0 = base + v,
                8 => tables[1].1 = v,
                _ => {}
            }
            d = d.add(1);
        }
        if names == 0 || symbols == 0 {
            return 0;
        }
        for (at, len) in tables.into_iter().filter(|t| t.0 != 0) {
            for r in std::slice::from_raw_parts(at as *const [u64; 3], len / 24) {
                let n = (r[1] >> 32) as usize;
                // A symbol has 24 bytes and begins with the place of its name.
                let name = *((symbols + n * 24) as *const u32) as usize;
                if n != 0 && CStr::from_ptr((names + name) as *const c_char).to_bytes() == b"ioctl" {
                    *(out as *mut usize) = base + r[0] as usize;
                    return 1;
                }
            }
        }
        1
    }
}
