//! How the phone is held: for the light on glass edges, and for the camera's level.
use ndk_sys as sys;
use std::ffi::{c_int, c_void};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

const GRAVITY: c_int = 9;
static X: AtomicU32 = AtomicU32::new(0);
static Y: AtomicU32 = AtomicU32::new(0);
static Z: AtomicU32 = AtomicU32::new(0);
static SEEN: AtomicU32 = AtomicU32::new(0);
/// Which way the phone points, from its gyroscope.
const POINTING: c_int = 15;
static HELD: std::sync::Mutex<Option<[f32; 4]>> = std::sync::Mutex::new(None);

pub struct Tilt {
    queue: *mut sys::ASensorEventQueue,
    sensor: *const sys::ASensor,
    gyro: *const sys::ASensor,
    mgr: *mut sys::ASensorManager,
}

unsafe extern "C" fn read(_: c_int, _: c_int, data: *mut c_void) -> c_int {
    // SAFETY: `data` is the queue this callback was registered with, on its own thread.
    unsafe {
        let q = *(data as *const *mut sys::ASensorEventQueue);
        let mut e: sys::ASensorEvent = std::mem::zeroed();
        while sys::ASensorEventQueue_getEvents(q, &mut e, 1) > 0 {
            if e.type_ == POINTING {
                let d = e.__bindgen_anon_1.__bindgen_anon_1.data;
                *HELD.lock().unwrap() = Some([d[0], d[1], d[2], d[3]]);
                continue;
            }
            let v = e.__bindgen_anon_1.__bindgen_anon_1.acceleration.__bindgen_anon_1.__bindgen_anon_1;
            X.store(v.x.to_bits(), Relaxed);
            Y.store(v.y.to_bits(), Relaxed);
            Z.store(v.z.to_bits(), Relaxed);
            SEEN.store(1, Relaxed);
        }
    }
    1
}

impl Tilt {
    pub fn new(package: &std::ffi::CStr) -> Self {
        // SAFETY: plain sensor setup; the queue stays on this thread's looper and `slot` is never freed.
        unsafe {
            let mgr = sys::ASensorManager_getInstanceForPackage(package.as_ptr());
            let sensor = sys::ASensorManager_getDefaultSensor(mgr, GRAVITY);
            let slot: &'static mut *mut sys::ASensorEventQueue = Box::leak(Box::new(std::ptr::null_mut()));
            let looper = sys::ALooper_forThread();
            if !sensor.is_null() && !looper.is_null() {
                *slot = sys::ASensorManager_createEventQueue(mgr, looper, -2, Some(read), slot as *mut _ as *mut c_void);
            }
            Tilt { queue: *slot, sensor, gyro: sys::ASensorManager_getDefaultSensor(mgr, POINTING), mgr }
        }
    }
    pub fn on(&mut self, on: bool) {
        if self.queue.is_null() || self.sensor.is_null() {
            return;
        }
        // SAFETY: both pointers were checked and live as long as `self`.
        unsafe {
            if on {
                sys::ASensorEventQueue_enableSensor(self.queue, self.sensor);
                sys::ASensorEventQueue_setEventRate(self.queue, self.sensor, 66_000);
            } else {
                sys::ASensorEventQueue_disableSensor(self.queue, self.sensor);
            }
        }
    }
    /// Follows where the phone points, for as long as that is needed.
    pub fn follow(&mut self, on: bool) {
        if self.queue.is_null() || self.gyro.is_null() {
            return;
        }
        // SAFETY: as above.
        unsafe {
            if on {
                sys::ASensorEventQueue_enableSensor(self.queue, self.gyro);
                sys::ASensorEventQueue_setEventRate(self.queue, self.gyro, 8_000);
            } else {
                sys::ASensorEventQueue_disableSensor(self.queue, self.gyro);
                *HELD.lock().unwrap() = None;
            }
        }
    }
    /// The turn from the phone to the world as a quaternion (x, y, z, w), while it is followed.
    pub fn held() -> Option<[f32; 4]> {
        *HELD.lock().unwrap()
    }
    /// Where gravity pulls, in m/s², once the sensor has spoken.
    pub fn gravity() -> Option<[f32; 3]> {
        (SEEN.load(Relaxed) == 1).then(|| [&X, &Y, &Z].map(|v| f32::from_bits(v.load(Relaxed))))
    }
    /// A new light direction, only when it moved enough to see: a resting phone draws nothing.
    pub fn changed(&self, now: [f32; 2]) -> Option<[f32; 2]> {
        if SEEN.load(Relaxed) == 0 {
            return None;
        }
        let (x, y) = (f32::from_bits(X.load(Relaxed)) / 9.81, f32::from_bits(Y.load(Relaxed)) / 9.81);
        // Light comes from above; tilting slides it around the rim.
        let (tx, ty) = (-0.45 + x * 0.9, -0.55 - y * 0.55);
        let l = tx.hypot(ty).max(0.1);
        let t = [tx / l, ty / l];
        let d = (t[0] - now[0]).hypot(t[1] - now[1]);
        (d > 0.05).then(|| [now[0] + (t[0] - now[0]) * 0.4, now[1] + (t[1] - now[1]) * 0.4])
    }
}
impl Drop for Tilt {
    fn drop(&mut self) {
        if !self.queue.is_null() {
            self.on(false);
            // SAFETY: created by this manager and not used again.
            unsafe { sys::ASensorManager_destroyEventQueue(self.mgr, self.queue) };
        }
    }
}
