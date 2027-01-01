//! What each camera says about itself, through the NDK.
use anyhow::{Result, ensure};
use ndk_sys as sys;
use std::ffi::{CStr, CString};
use std::ptr::{NonNull, null, null_mut};

#[link(name = "camera2ndk")]
unsafe extern "C" {}

pub struct Manager(pub NonNull<sys::ACameraManager>);
// SAFETY: the camera manager may be used from any thread.
unsafe impl Send for Manager {}
unsafe impl Sync for Manager {}
impl Drop for Manager {
    fn drop(&mut self) {
        // SAFETY: made by `new`, freed once.
        unsafe { sys::ACameraManager_delete(self.0.as_ptr()) }
    }
}
impl Manager {
    pub fn new() -> Option<Self> {
        // SAFETY: plain constructor.
        NonNull::new(unsafe { sys::ACameraManager_create() }).map(Manager)
    }
    pub fn ids(&self) -> Vec<String> {
        let mut l = null_mut();
        // SAFETY: the list is read before it is freed.
        unsafe {
            if sys::ACameraManager_getCameraIdList(self.0.as_ptr(), &mut l).0 != 0 || l.is_null() {
                return vec![];
            }
            let v = (0..(*l).numCameras.max(0) as usize).map(|i| CStr::from_ptr(*(*l).cameraIds.add(i)).to_string_lossy().into_owned()).collect();
            sys::ACameraManager_deleteCameraIdList(l);
            v
        }
    }
    pub fn traits(&self, id: &str) -> Result<Meta> {
        let (id, mut m) = (CString::new(id)?, null_mut());
        // SAFETY: `m` is checked and then owned by `Meta`.
        let r = unsafe { sys::ACameraManager_getCameraCharacteristics(self.0.as_ptr(), id.as_ptr(), &mut m) };
        ensure!(r.0 == 0 && !m.is_null(), "camera {id:?}: {}", r.0);
        Ok(Meta(m, true))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    U8(Vec<u8>),
    I32(Vec<i32>),
    F32(Vec<f32>),
    I64(Vec<i64>),
    F64(Vec<f64>),
    Ratio(Vec<(i32, i32)>),
}
/// A set of properties: of a camera, or of a finished picture.
pub struct Meta(*mut sys::ACameraMetadata, bool);
// SAFETY: only read after it is made.
unsafe impl Send for Meta {}
unsafe impl Sync for Meta {}
impl Drop for Meta {
    fn drop(&mut self) {
        if self.1 {
            // SAFETY: owned.
            unsafe { sys::ACameraMetadata_free(self.0) }
        }
    }
}
impl Meta {
    /// # Safety
    /// `p` has to stay valid for the life of the result.
    pub unsafe fn borrowed(p: *const sys::ACameraMetadata) -> Self {
        Meta(p.cast_mut(), false)
    }
    pub fn tags(&self) -> Vec<u32> {
        let (mut n, mut p) = (0, null());
        // SAFETY: the array belongs to the metadata and is copied.
        unsafe {
            if sys::ACameraMetadata_getAllTags(self.0, &mut n, &mut p).0 != 0 || p.is_null() {
                return vec![];
            }
            std::slice::from_raw_parts(p, n.max(0) as usize).to_vec()
        }
    }
    pub fn get(&self, tag: u32) -> Option<Val> {
        // SAFETY: an entry says itself how long it is and of which kind; it is copied at once.
        unsafe {
            let mut e: sys::ACameraMetadata_const_entry = std::mem::zeroed();
            if sys::ACameraMetadata_getConstEntry(self.0, tag, &mut e).0 != 0 {
                return None;
            }
            let n = e.count as usize;
            if n == 0 {
                return Some(Val::U8(vec![]));
            }
            Some(match e.type_ {
                0 => Val::U8(std::slice::from_raw_parts(e.data.u8_, n).to_vec()),
                1 => Val::I32(std::slice::from_raw_parts(e.data.i32_, n).to_vec()),
                2 => Val::F32(std::slice::from_raw_parts(e.data.f, n).to_vec()),
                3 => Val::I64(std::slice::from_raw_parts(e.data.i64_, n).to_vec()),
                4 => Val::F64(std::slice::from_raw_parts(e.data.d, n).to_vec()),
                5 => Val::Ratio(std::slice::from_raw_parts(e.data.r, n).iter().map(|r| (r.numerator, r.denominator)).collect()),
                _ => return None,
            })
        }
    }
    pub fn i32s(&self, tag: u32) -> Vec<i32> {
        match self.get(tag) {
            Some(Val::I32(v)) => v,
            Some(Val::U8(v)) => v.into_iter().map(i32::from).collect(),
            _ => vec![],
        }
    }
    pub fn i64s(&self, tag: u32) -> Vec<i64> {
        if let Some(Val::I64(v)) = self.get(tag) { v } else { vec![] }
    }
    pub fn f32s(&self, tag: u32) -> Vec<f32> {
        match self.get(tag) {
            Some(Val::F32(v)) => v,
            Some(Val::Ratio(v)) => v.into_iter().map(|(a, b)| a as f32 / b.max(1) as f32).collect(),
            _ => vec![],
        }
    }
    pub fn int(&self, tag: u32) -> Option<i32> {
        self.i32s(tag).first().copied()
    }
}

/// Numbers of the tags used here; the NDK's own names, without their long prefix.
pub mod tag {
    use ndk_sys::acamera_metadata_tag as T;
    /// Left out of the NDK's list: what the sensor manages beyond 60 pictures a second.
    pub const SESSION_KEYS: u32 = T::ACAMERA_REQUEST_AVAILABLE_SESSION_KEYS.0;
    /// MediaTek's own switch for sixty pictures a second, `com.mediatek.streamingfeature.hfpsMode`:
    /// the plain exposure ranges stop at 30 there. The second tag holds width, height, rate.
    pub const MTK_SIXTY: u32 = 0x8008_0002;
    pub const MTK_SIXTY_SIZES: u32 = 0x8008_0004;
    /// Xiaomi's `com.xiaomi.sessionparams.operation`: what an app will use the camera for.
    pub const XIAOMI_USAGE: u32 = 0x9101_00c5;
    /// `com.xiaomi.sessionparams.clientName`: the app it does so for.
    pub const XIAOMI_NAME: u32 = 0x9101_00c7;
    /// `com.xiaomi.scaler.availableSuperResolutionStreamConfigurations`: format, width, height and
    /// direction of pictures with every photosite, and whether its sensor joins four into one.
    pub const XIAOMI_WHOLE: u32 = 0x9101_0039;
    pub const XIAOMI_JOINS: u32 = 0x9101_0037;
    /// `xiaomi.remosaic.enabled` and `com.xiaomi.control.qcfa.isSuperRemosaic`: bring the colours of
    /// single photosites into the usual order.
    pub const XIAOMI_ORDER: [u32; 2] = [0x9100_009b, 0xf003_0001];
    /// `com.mediatek.control.capture.remosaicenable`, a whole number: the same to the chip's driver.
    pub const MTK_ORDER: u32 = 0x800b_0006;
    /// `com.xiaomi.camera.sdk.enabled`, for apps of others, and for those among them that take their
    /// pictures uncompressed `com.xiaomi.sessionparams.thirdPartyYUVSnapshot`.
    pub const XIAOMI_GUEST: u32 = 0x9101_00bb;
    pub const XIAOMI_LOOSE: u32 = 0x9101_00ca;
    /// In results: `xiaomi.streaming.sensormode`, `xiaomi.quadraw.mode`, `xiaomi.remosaic.detected`.
    pub const XIAOMI_MODES: [u32; 3] = [0x9100_0184, 0x9100_00c9, 0x9100_0099];
    pub const FAST: u32 = T::ACAMERA_CONTROL_AE_ANTIBANDING_MODE.0 + 35;
    macro_rules! tags { ($($n:ident = $t:ident),* $(,)?) => { $(pub const $n: u32 = T::$t.0;)* } }
    tags! {
        FACING = ACAMERA_LENS_FACING,
        FOCALS = ACAMERA_LENS_INFO_AVAILABLE_FOCAL_LENGTHS,
        APERTURES = ACAMERA_LENS_INFO_AVAILABLE_APERTURES,
        STEADY = ACAMERA_LENS_INFO_AVAILABLE_OPTICAL_STABILIZATION,
        CLOSEST = ACAMERA_LENS_INFO_MINIMUM_FOCUS_DISTANCE,
        SENSOR_MM = ACAMERA_SENSOR_INFO_PHYSICAL_SIZE,
        ARRAY = ACAMERA_SENSOR_INFO_ACTIVE_ARRAY_SIZE,
        TURN = ACAMERA_SENSOR_ORIENTATION,
        LEVEL = ACAMERA_INFO_SUPPORTED_HARDWARE_LEVEL,
        CAPS = ACAMERA_REQUEST_AVAILABLE_CAPABILITIES,
        STREAMS = ACAMERA_SCALER_AVAILABLE_STREAM_CONFIGURATIONS,
        SHORTEST = ACAMERA_SCALER_AVAILABLE_MIN_FRAME_DURATIONS,
        ZOOMS = ACAMERA_CONTROL_ZOOM_RATIO_RANGE,
        FPS = ACAMERA_CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES,
        VSTAB = ACAMERA_CONTROL_AVAILABLE_VIDEO_STABILIZATION_MODES,
        EV = ACAMERA_CONTROL_AE_COMPENSATION_RANGE,
        EV_STEP = ACAMERA_CONTROL_AE_COMPENSATION_STEP,
        AF = ACAMERA_CONTROL_AF_AVAILABLE_MODES,
        ISO = ACAMERA_SENSOR_INFO_SENSITIVITY_RANGE,
        SHUTTER = ACAMERA_SENSOR_INFO_EXPOSURE_TIME_RANGE,
        FLASH = ACAMERA_FLASH_INFO_AVAILABLE,
        PHYSICAL = ACAMERA_LOGICAL_MULTI_CAMERA_PHYSICAL_IDS,
        REGIONS = ACAMERA_CONTROL_MAX_REGIONS,
    }
}

/// The useful part, in plain numbers.
#[derive(Debug, Clone, Default)]
pub struct Cam {
    pub id: String,
    /// 0 front, 1 back, 2 outside.
    pub facing: i32,
    pub focal: f32,
    /// Focal length as on a 35 mm camera.
    pub mm: f32,
    pub aperture: f32,
    pub turn: i32,
    pub level: i32,
    pub array: (i32, i32),
    pub zoom: (f32, f32),
    pub physical: Vec<String>,
    pub flash: bool,
    pub ois: bool,
    pub caps: Vec<i32>,
    pub fps: Vec<(i32, i32)>,
    /// Format, width, height of every output.
    pub streams: Vec<(i32, i32, i32)>,
    /// Format, width, height, shortest time per frame in nanoseconds.
    pub shortest: Vec<(i32, i32, i32, i64)>,
    /// Width, height, least and most frames per second.
    pub fast: Vec<(i32, i32, i32, i32)>,
    pub vstab: Vec<i32>,
    /// Whether MediaTek's switch for sixty pictures a second is there, and what it says it can do.
    pub sixty: Option<Vec<i32>>,
    /// Whether Xiaomi's number for the usage is part of the setup.
    pub xiaomi: bool,
    /// Whether the name of the app is.
    pub named: bool,
    /// The JPEG of every photosite. Xiaomi lists it apart from the usual sizes.
    pub whole: Option<(i32, i32)>,
    pub ev: (i32, i32, f32),
    pub af: Vec<i32>,
    pub iso: (i32, i32),
    pub shutter: (i64, i64),
    pub closest: f32,
    /// Exposure and focus areas.
    pub regions: (i32, i32),
}
pub const PRIVATE: i32 = 0x22;
pub const YUV: i32 = 0x23;
pub const JPEG: i32 = 0x100;
pub const RAW16: i32 = 0x20;
impl Cam {
    pub fn read(id: &str, m: &Meta) -> Self {
        let f = |t| m.f32s(t).first().copied().unwrap_or(0.0);
        let mm = m.f32s(tag::SENSOR_MM);
        let diagonal = mm.iter().map(|v| v * v).sum::<f32>().sqrt();
        let focal = f(tag::FOCALS);
        let a = m.i32s(tag::ARRAY);
        let pair = |v: Vec<i32>| (v.first().copied().unwrap_or(0), v.get(1).copied().unwrap_or(0));
        let z = m.f32s(tag::ZOOMS);
        let (s, d) = (m.i64s(tag::SHUTTER), m.i64s(tag::SHORTEST));
        let (e, r) = (pair(m.i32s(tag::EV)), m.i32s(tag::REGIONS));
        // 33 is how the system itself calls JPEG.
        let most = |v: Vec<i32>| v.chunks_exact(4).filter(|c| c[0] == 33 && c[3] == 0).map(|c| (c[1], c[2])).max_by_key(|s| s.0 as i64 * s.1 as i64);
        let usual = m.i32s(tag::STREAMS).chunks_exact(4).filter(|c| c[0] == JPEG && c[3] == 0).map(|c| c[1] as i64 * c[2] as i64).max().unwrap_or(0);
        let whole = most(m.i32s(tag::XIAOMI_WHOLE)).filter(|s| m.int(tag::XIAOMI_JOINS) == Some(1) && s.0 as i64 * s.1 as i64 > usual * 2);
        let physical = match m.get(tag::PHYSICAL) {
            Some(Val::U8(v)) => v.split(|c| *c == 0).filter(|p| !p.is_empty()).map(|p| String::from_utf8_lossy(p).into_owned()).collect(),
            _ => vec![],
        };
        Cam {
            id: id.into(),
            facing: m.int(tag::FACING).unwrap_or(1),
            focal,
            mm: if diagonal > 0.0 { focal * 43.27 / diagonal } else { 0.0 },
            aperture: f(tag::APERTURES),
            turn: m.int(tag::TURN).unwrap_or(90),
            level: m.int(tag::LEVEL).unwrap_or(0),
            array: if a.len() == 4 { (a[2], a[3]) } else { (0, 0) },
            zoom: if z.len() == 2 { (z[0], z[1]) } else { (1.0, 1.0) },
            physical,
            flash: m.int(tag::FLASH) == Some(1),
            ois: m.i32s(tag::STEADY).contains(&1),
            caps: m.i32s(tag::CAPS),
            fps: m.i32s(tag::FPS).chunks_exact(2).map(|c| (c[0], c[1])).collect(),
            // The fourth number is 1 for what goes back into the camera.
            streams: m.i32s(tag::STREAMS).chunks_exact(4).filter(|c| c[3] == 0).map(|c| (c[0], c[1], c[2])).collect(),
            shortest: d.chunks_exact(4).map(|c| (c[0] as i32, c[1] as i32, c[2] as i32, c[3])).collect(),
            fast: m.i32s(tag::FAST).chunks_exact(5).map(|c| (c[0], c[1], c[2], c[3])).collect(),
            vstab: m.i32s(tag::VSTAB),
            sixty: m.i32s(tag::SESSION_KEYS).contains(&(tag::MTK_SIXTY as i32)).then(|| m.i32s(tag::MTK_SIXTY_SIZES)),
            xiaomi: m.i32s(tag::SESSION_KEYS).contains(&(tag::XIAOMI_USAGE as i32)),
            named: m.i32s(tag::SESSION_KEYS).contains(&(tag::XIAOMI_NAME as i32)),
            whole,
            ev: (e.0, e.1, f(tag::EV_STEP)),
            af: m.i32s(tag::AF),
            iso: pair(m.i32s(tag::ISO)),
            shutter: (s.first().copied().unwrap_or(0), s.get(1).copied().unwrap_or(0)),
            closest: f(tag::CLOSEST),
            regions: (r.first().copied().unwrap_or(0), r.get(2).copied().unwrap_or(0)),
        }
    }
    /// Most frames per second for a stream, by its shortest frame time and the exposure ranges.
    pub fn rate(&self, format: i32, w: i32, h: i32) -> f32 {
        let d = self.shortest.iter().find(|s| (s.0, s.1, s.2) == (format, w, h)).map_or(0, |s| s.3);
        let most = self.fps.iter().map(|f| f.1).max().unwrap_or(30) as f32;
        // Drivers round: 16666667 means 60.
        if d > 0 { (1e9 / d as f64 + 0.5).floor().min(most as f64) as f32 } else { most }
    }
    pub fn has(&self, format: i32, w: i32, h: i32) -> bool {
        self.streams.contains(&(format, w, h))
    }
    pub fn largest(&self, format: i32) -> Option<(i32, i32)> {
        self.streams.iter().filter(|s| s.0 == format).map(|s| (s.1, s.2)).max_by_key(|s| s.0 as i64 * s.1 as i64)
    }
}
