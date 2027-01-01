//! Everything about the cameras of a phone, gathered into one zip.
use crate::shell::{Shell, quote};
use crate::{dex, elf};
use anyhow::Result;
use std::collections::BTreeSet;
use std::io::{Seek, Write};
use zip::write::SimpleFileOptions;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Counts {
    pub root: bool,
    pub files: usize,
    pub libs: usize,
    pub hals: usize,
    pub jars: usize,
    pub configs: usize,
    pub sensors: Vec<String>,
    /// Different states the maker's own camera app was seen in.
    pub states: usize,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Step {
    Root,
    Maker,
    System,
    Files,
    Libs,
    Jars,
    Configs,
    Sensors,
    Cameras,
}
pub const STEPS: [Step; 9] = [Step::Root, Step::Maker, Step::System, Step::Cameras, Step::Files, Step::Libs, Step::Jars, Step::Configs, Step::Sensors];

const PLACES: &str = "/system /system_ext /product /vendor /odm /odm_dlkm /vendor_dlkm /system_dlkm /my_product /my_engineering /my_company /my_carrier /my_region /my_heytap /my_stock /my_preload /my_bigball /my_manifest";
const WORDS: [&str; 35] = [
    "camera", "imgsensor", "imgsys", "camx", "chi.", "mtkcam", "camsys", "libcam", "/cam", "_cam", "sensorlistener", "arcsoft", "megvii", "vidhance", "libaps", "apsclient", "libhdr", "bokeh", "eeprom", "tuning", "ispfeature", "libisp", "faceunity",
    "sensetime", "portrait", "superres", "nightscene", "mfnr", "aidepth", "ultrahdr", "videostab", "eis", "flashlight", "ocs", "ecoengine",
];
pub fn about_camera(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    // Short words only count as a whole part of the name.
    WORDS.iter().any(|w| if w.len() > 3 { p.contains(w) } else { p.split(['/', '_', '.', '-']).any(|s| s.strip_prefix("lib").unwrap_or(s) == *w) })
}

/// Drops what could point to the owner: serials, phone and network identities.
pub fn clean(t: &str) -> String {
    const LINES: [&str; 26] = [
        "serial", "imei", "meid", "imsi", "iccid", "msisdn", "ssid", "macaddr", "mac_addr", "wifimac", "btmac", "bdaddr", "gsm.", "ril.", "operator", "phone_number", "android_id", "account", "oaid", "duid", "guid", "udid", "androidboot.sn", "ro.boot.cpuid", "fingerprint.uid", "hostname",
    ];
    let mut out = String::with_capacity(t.len());
    for l in t.lines() {
        let low = l.to_ascii_lowercase();
        if LINES.iter().any(|w| low.contains(w)) {
            continue;
        }
        let mut first = true;
        for w in l.split(' ') {
            if !first {
                out.push(' ');
            }
            first = false;
            let core = w.trim_matches(|c: char| !c.is_ascii_alphanumeric());
            let mail = w.contains('@') && w.rsplit('@').next().is_some_and(|d| d.contains('.') && !d.contains('/') && d.chars().all(|c| c.is_ascii_alphabetic() || c == '.')) && !w.contains('/') && !w.contains("::");
            let mac = core.len() == 17 && core.split(':').count() == 6 && core.split(':').all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_hexdigit()));
            let ip = core.split('.').count() == 4 && core.split(['.', ':', '/']).take(4).all(|p| p.parse::<u8>().is_ok()) && !low.contains("version");
            out.push_str(if mail || mac || ip { "[-]" } else { w });
        }
        out.push('\n');
    }
    out
}

pub struct Report<W: Write + Seek> {
    zip: zip::ZipWriter<W>,
}
impl<W: Write + Seek> Report<W> {
    pub fn new(w: W) -> Self {
        Report { zip: zip::ZipWriter::new(w) }
    }
    pub fn add(&mut self, name: &str, data: &[u8]) -> Result<()> {
        self.zip.start_file(name, SimpleFileOptions::default())?;
        self.zip.write_all(data)?;
        Ok(())
    }
    pub fn text(&mut self, name: &str, t: &str) -> Result<()> {
        self.add(name, clean(t).as_bytes())
    }
    pub fn finish(self) -> Result<W> {
        Ok(self.zip.finish()?)
    }
}

/// Names of image sensors as makers write them: imx882, ov08d10, s5kjn1, gc08a8, hi1634, sc800cs…
pub fn sensors(t: &str) -> BTreeSet<String> {
    let mut s = BTreeSet::new();
    for w in t.to_ascii_lowercase().split(|c: char| !c.is_ascii_alphanumeric()) {
        let rest = |p: &str| w.strip_prefix(p).filter(|r| r.len() >= 2 && r.len() <= 7);
        let digits = |r: &str| r.chars().take_while(|c| c.is_ascii_digit()).count();
        let hit = rest("imx").is_some_and(|r| digits(r) == 3)
            || rest("ov").is_some_and(|r| digits(r) >= 2 && r.chars().filter(|c| c.is_ascii_digit()).count() >= 3)
            || rest("s5k").is_some_and(|r| r.chars().any(|c| c.is_ascii_digit()))
            || rest("gc").is_some_and(|r| digits(r) >= 2 && r.len() >= 3 && r.chars().filter(|c| c.is_ascii_digit()).count() >= 3)
            || rest("sc").is_some_and(|r| digits(r) >= 3 && r.ends_with(|c: char| c.is_ascii_alphabetic()) && r.len() <= 6)
            || rest("lyt").is_some_and(|r| digits(r) >= 3)
            || rest("hi").is_some_and(|r| digits(r) == 4);
        if hit {
            s.insert(w.to_owned());
        }
    }
    s
}

fn walk(d: &std::path::Path, deep: u32, out: &mut Vec<(u64, String)>) {
    let Ok(all) = std::fs::read_dir(d) else { return };
    for e in all.flatten() {
        // Links are left out, so nothing is counted twice and no circle is followed.
        let Ok(m) = e.metadata() else { continue };
        if m.is_dir() && deep < 24 && !e.file_name().to_string_lossy().contains('@') {
            walk(&e.path(), deep + 1, out);
        } else if m.is_file() {
            out.push((m.len(), e.path().to_string_lossy().into_owned()));
        }
    }
}

/// Words out of the file that lists the sensor's modes, as only its reader knows them.
const CHOOSERS: [&str; 2] = ["ThirdAppNameList", "VideoDefaultMdeo"];
/// Files that come along whole as well: they decide which sessions a camera takes, without a word
/// about why not.
const DECIDERS: [&str; 7] = ["/libmicamera_", "/libmtkcam_hal_android_device", "/libmtkcam_hal_core_device", "/libcom.xiaomi.sensorpolicy", "/libcom.xiaomi.metadatautils", "/libmetatagwrapper", "/libecoengine"];
fn decides(path: &str) -> bool {
    path.ends_with(".so") && DECIDERS.iter().any(|d| path.contains(d))
}

/// The maker's own camera app, where a ROM of somebody else kept it.
pub const MAKER: &str = "com.android.camera";
const MAKER_FILE: &str = "/product/priv-app/MiuiCamera/MiuiCamera.apk";
/// What tells one state of the camera service from another: kind of session, streams, and who.
fn state(dump: &str) -> Option<String> {
    let live = dump.split("static info").next()?;
    // Further down the past clients are listed as well.
    let who = live.split("Active Camera Clients").nth(1)?.split("Allowed user").next()?;
    let k: Vec<&str> = live.lines().map(str::trim).filter(|l| ["Operation mode", "Dims:", "Stream["].iter().any(|w| l.contains(w))).collect();
    let here = who.split(MAKER).skip(1).any(|r| !r.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '.'));
    (!k.is_empty() && here).then(|| k.join("\n"))
}
/// Opens the maker's camera app, if there is one, and writes down how it sets the camera up, until
/// the owner has taken a picture with every photosite or `wait` seconds are over. `back` brings
/// this app to the front again.
fn watch<W: Write + Seek>(sh: &mut Shell, r: &mut Report<W>, c: &mut Counts, back: &str, wait: u32, step: &mut dyn FnMut(Step, &Counts)) -> Result<()> {
    if !sh.root || sh.text(&format!("ls {MAKER_FILE}")).trim() != MAKER_FILE {
        return Ok(());
    }
    // Time to read what will happen.
    std::thread::sleep(std::time::Duration::from_secs(4));
    let said = sh.text(&format!("am start -a android.media.action.STILL_IMAGE_CAMERA -p {MAKER} 2>&1 || monkey -p {MAKER} 1 2>&1"));
    let (start, mut seen, mut full) = (std::time::Instant::now(), BTreeSet::new(), None);
    let mut idle = 0;
    while start.elapsed().as_secs() < wait as u64 {
        std::thread::sleep(std::time::Duration::from_millis(700));
        let d = sh.text("dumpsys -t 6 media.camera");
        match state(&d) {
            Some(s) => {
                idle = 0;
                let big = s.contains("8192") || s.contains("8160");
                if big && full.is_none() {
                    full = Some(std::time::Instant::now());
                }
                if seen.len() < 6 && seen.insert(s) {
                    c.states += 1;
                    r.text(&format!("maker/state{}{}.txt", c.states, if big { "-whole" } else { "" }), &d)?;
                    step(Step::Maker, c);
                }
            }
            None => idle += 1,
        }
        // A while for the picture itself; or the owner has left.
        if full.is_some_and(|t| t.elapsed().as_secs() >= 12) || idle >= 10 && (c.states > 0 || start.elapsed().as_secs() > 20) {
            break;
        }
    }
    r.text("maker/start.txt", &said)?;
    sh.text(back);
    Ok(())
}

const OURS: &str = "logcat -d -v time -s LuminaCamera:V | tail -3000; echo '--- crashes'; logcat -d -b crash -v time | grep -i lumina | tail -200";
/// Everything the camera's drivers and Android's camera service wrote, whatever they call themselves.
/// A driver that crashed is another process afterwards, so the end goes by the names it is known to
/// use, and has where it crashed.
const HAL: &str = "for p in $(ps -A -o PID,NAME | grep -iE 'camerahal|camera.provider|cameraserver' | awk '{print $1}'); do echo \"--- $(cat /proc/$p/cmdline | tr '\\0' ' ')\"; logcat -d -b main,system -v time --pid=$p | tail -12000; done; \
echo '--- by name'; logcat -d -b main,system,crash -v time | grep -iE '^[^ ]+ [^ ]+ [A-Z]/[^(]*(cam|mivi|mialgo|misensor|mtk|DEBUG|libc )' | tail -12000; \
for t in $(ls -t /data/tombstones/tombstone_* 2>/dev/null | grep -v pb | head -6); do if head -12 $t | grep -qi camera; then echo \"--- $t\"; grep -v '^ *[0-9a-f]\\{16\\} ' $t | head -70; fi; done";

pub fn run<W: Write + Seek>(sh: &mut Shell, r: &mut Report<W>, extra: Option<String>, back: Option<&str>, step: &mut dyn FnMut(Step, &Counts)) -> Result<Counts> {
    let mut c = Counts { root: sh.root, ..Default::default() };
    step(Step::Root, &c);

    // The log keeps only the newest: what Lumina Camera wrote is saved before the other app writes.
    let early = sh.text(OURS);
    r.text("lumina-camera-early.txt", &early)?;
    let hal = sh.text(HAL);
    r.text("maker/log-before.txt", &hal)?;
    if let Some(b) = back {
        step(Step::Maker, &c);
        watch(sh, r, &mut c, b, 60, step)?;
        let hal = sh.text(HAL);
        r.text("maker/log-after.txt", &hal)?;
    }

    step(Step::System, &c);
    // First of all, before other apps push it out of the log: what Lumina Camera wrote.
    let own = sh.text(OURS);
    r.text("lumina-camera.txt", &own)?;
    // How the driver took it: the sensor mode it chose, at what rate, and why.
    let driver = sh.text("logcat -d -v time | grep -E 'MI operationMode|select size|candidate \\[|sensorMode:[0-9]+ fps|reqFps|[hH]fps|CameraDeviceClient|Camera3-Device|E/mtkcam|APP_NAME|[Ss]ensorModeSelect' | grep -v processInstantResult | tail -1500");
    r.text("lumina-driver.txt", &driver)?;
    let props = sh.text("getprop");
    r.text("system/props.txt", &props)?;
    for (name, cmd) in [
        ("kernel.txt", "uname -r -m; cat /proc/cpuinfo | grep -iE 'hardware|processor|part' ; cat /proc/meminfo | head -3"),
        ("services.txt", "service list; echo; cmd -l"),
        ("lshal.txt", "lshal -itpc --neat 2>/dev/null || lshal"),
        ("interfaces.txt", "dumpsys -l; echo; ls /apex; echo; cat /apex/apex-info-list.xml"),
        ("codecs.txt", "dumpsys media.player | head -4000"),
        ("display.txt", "dumpsys SurfaceFlinger --displays | head -80; dumpsys display | grep -iE 'mode|refresh|hdr' | head -60; wm size; wm density"),
        ("camera_packages.txt", "for p in $(pm list packages | cut -d: -f2 | grep -iE 'camera|ocs|image|gallery|gcam'); do echo \"== $p\"; pm path $p; dumpsys package $p | grep -iE 'versionName|versionCode|codePath|usesLibr|permission.*camera|signatures' | head -20; done"),
        ("features.txt", "pm list features; pm list libraries"),
        ("mounts.txt", "df -h; mount | cut -c1-160"),
    ] {
        let t = sh.text(cmd);
        r.text(&format!("system/{name}"), &t)?;
    }

    step(Step::Cameras, &c);
    let dump = sh.text("dumpsys media.camera");
    r.text("camera/dumpsys.txt", &dump)?;
    if let Some(t) = extra {
        r.text("camera/camera2.txt", &t)?;
    }
    let t = sh.text("cmd media.camera watch dump 2>/dev/null | head -5; ls -la /dev/video* /dev/media* /dev/v4l-subdev* /dev/camera* /dev/isp* /dev/mtk*; ps -A -o NAME,ARGS | grep -iE 'camera|cam@|provider'");
    r.text("camera/devices.txt", &t)?;

    step(Step::Files, &c);
    let list = sh.text(&format!("for d in {PLACES}; do [ -d $d ] && find $d/ -type f -exec stat -c '%s %n' {{}} + ; done; for a in /apex/*; do case $a in *@*) ;; *) find $a/ -type f -exec stat -c '%s %n' {{}} + ;; esac; done"));
    let mut files: Vec<(u64, String)> = list.lines().filter_map(|l| l.split_once(' ').and_then(|(s, p)| Some((s.parse().ok()?, p.replace("//", "/"))))).collect();
    if files.is_empty() {
        // Without root the shell's own search gives up early.
        for d in PLACES.split_whitespace().chain(["/apex"]) {
            walk(d.as_ref(), 0, &mut files);
        }
    }
    files.sort_by(|a, b| a.1.cmp(&b.1));
    files.dedup();
    c.files = files.len();
    r.text("files/all.txt", &files.iter().map(|(s, p)| format!("{s:>11} {p}\n")).collect::<String>())?;
    let ours: Vec<&(u64, String)> = files.iter().filter(|f| about_camera(&f.1)).collect();
    let mut sums = String::new();
    for part in ours.chunks(60) {
        sums += &sh.text(&format!("sha256sum {}", part.iter().map(|f| quote(&f.1)).collect::<Vec<_>>().join(" ")));
    }
    r.add("files/camera_sha256.txt", sums.as_bytes())?;
    step(Step::Files, &c);

    step(Step::Libs, &c);
    let mut libs = String::new();
    let mut room = 48 << 20;
    for (size, p) in &ours {
        let hal = p.contains("/hw/") || p.contains("provider") || p.contains("android.hardware");
        if *size > 64 << 20 || !(p.ends_with(".so") || p.contains("/bin/")) {
            continue;
        }
        let Ok(all) = sh.run(&format!("cat {}", quote(p))) else { continue };
        // The few that choose the sensor's mode come along whole: how they do it is written nowhere.
        if all.len() < room && (decides(p) || CHOOSERS.iter().any(|w| all.windows(w.len()).any(|a| a == w.as_bytes()))) {
            room -= all.len();
            r.add(&format!("hal/files{p}"), &all)?;
        }
        let Some(l) = elf::read(&all) else { continue };
        c.libs += 1;
        c.hals += hal as usize;
        libs += &format!("== {p}\n   {} bit, {size} bytes, soname {}\n   needs {}\n", l.bits, l.soname, l.needs.join(" "));
        // Everything a public door offers; of the rest, enough to recognise it.
        let most = if hal { 4000 } else { 1200 };
        for o in l.offers.iter().take(most) {
            libs += "   + ";
            libs += o;
            libs.push('\n');
        }
        if l.offers.len() > most {
            libs += &format!("   … {} more\n", l.offers.len() - most);
        }
        step(Step::Libs, &c);
    }
    r.add("hal/libraries.txt", libs.as_bytes())?;
    let hals: String = files.iter().filter(|f| f.1.contains("/hw/") || f.1.contains("/vintf/")).map(|(s, p)| format!("{s:>11} {p}\n")).collect();
    r.add("hal/all_hal_files.txt", hals.as_bytes())?;

    step(Step::Jars, &c);
    let (mut names, mut full) = (String::new(), String::new());
    let mut table = String::new();
    for (size, p) in files.iter().filter(|f| f.1.ends_with(".jar")) {
        c.jars += 1;
        let whole = about_camera(p);
        let inside = |n: &str| whole || (about_camera(&n.replace('.', "/")) && !n.starts_with("android.R$"));
        let got = (*size < 200 << 20).then(|| sh.run(&format!("cat {}", quote(p))).ok()).flatten().and_then(|b| dex::archive(&b, &inside));
        let v = got.unwrap_or_default();
        table += &format!("{size:>11} {:>6} classes  {p}\n", v.len());
        let own: Vec<&dex::Class> = v.iter().filter(|k| inside(&k.name)).collect();
        // The names alone show what the ROM added; Android's own are known.
        names += &format!("== {p}\n");
        for k in v.iter().filter(|k| !["android.", "java", "sun.", "libcore.", "kotlin", "org.", "dalvik."].iter().any(|s| k.name.starts_with(s))) {
            names += &k.name;
            names.push('\n');
        }
        if !own.is_empty() {
            full += &format!("== {p}\n");
            for k in own {
                full += &format!("class {} : {}\n", k.name, k.parent);
                for o in &k.offers {
                    full += &format!("    {o}\n");
                }
            }
        }
        step(Step::Jars, &c);
    }
    r.add("jar/list.txt", table.as_bytes())?;
    r.add("jar/classes.txt", names.as_bytes())?;
    r.add("jar/camera_api.txt", full.as_bytes())?;
    let apks: String = files.iter().filter(|f| f.1.ends_with(".apk") || f.1.ends_with(".apex")).map(|(s, p)| format!("{s:>11} {p}\n")).collect();
    r.add("jar/apks.txt", apks.as_bytes())?;

    step(Step::Configs, &c);
    for (size, p) in &files {
        let low = p.to_ascii_lowercase();
        let plain = [".xml", ".json", ".cfg", ".conf", ".txt", ".prop", ".rc", ".ini"].iter().any(|e| low.ends_with(e));
        let part = |s: &str| low.contains(s);
        let wanted = plain && (about_camera(p) || part("/vintf/") || part("media_codecs") || part("media_profiles") || part("public.libraries") || part("thermal") && part("camera") || low.ends_with("/build.prop"));
        if !wanted || *size > 3 << 20 || c.configs >= 1500 {
            continue;
        }
        if let Ok(b) = sh.run(&format!("cat {}", quote(p)))
            && !b.is_empty()
        {
            r.text(&format!("config{p}"), &String::from_utf8_lossy(&b))?;
            c.configs += 1;
            step(Step::Configs, &c);
        }
    }

    step(Step::Sensors, &c);
    let kernel = sh.text(
        "for f in /sys/class/video4linux/*/name /proc/driver/camera_info /proc/driver/camera_info2 /proc/camera/* /proc/oplusCamera/* /sys/class/camera/*/*name*; do [ -f $f ] && echo \"$f: $(head -c 4000 $f | tr '\\0' ' ')\"; done; lsmod | grep -iE 'cam|sensor|isp|eeprom|flash|imx|ov[0-9]|s5k'; find /proc/device-tree/ -iname '*cam*' 2>/dev/null | head -400; find /proc/device-tree/ -ipath '*cam*' -name compatible 2>/dev/null | head -200 | while read f; do echo \"$f: $(tr '\\0' ' ' < $f)\"; done",
    );
    r.text("sensor/kernel.txt", &kernel)?;
    let dmesg = sh.text("dmesg | grep -iE 'imgsensor|camera|cam_cal|seninf|eeprom|imx[0-9]|ov[0-9]|s5k|gc[0-9]|sc[0-9]{3}' | tail -3000");
    r.text("sensor/dmesg.txt", &dmesg)?;
    let logcat = sh.text("logcat -d -v brief '*:I' | grep -iE '^./[^(]*(cam|sensor|aps|isp|mtk|hal)' | grep -iE 'cam|sensor|imx|ov[0-9]|s5k' | tail -4000");
    r.text("sensor/logcat.txt", &logcat)?;
    let mut found = sensors(&kernel);
    found.extend(sensors(&dmesg));
    found.extend(sensors(&logcat));
    found.extend(sensors(&props));
    // Tuning files of all sensors the ROM could drive say less, so they only help when nothing else did.
    if found.is_empty() {
        found = sensors(&ours.iter().map(|f| f.1.as_str()).collect::<Vec<_>>().join("\n"));
    }
    c.sensors = found.into_iter().collect();
    r.text("sensor/found.txt", &(c.sensors.join("\n") + "\n"))?;
    r.text("summary.txt", &format!("{c:#?}\n"))?;
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn personal_things_stay_out() {
        let t = "[ro.serialno]: [ABC]\n[gsm.sim.state]: [READY]\n[ro.board.platform]: [mt6899]\nclient me@mail.com at aa:bb:cc:dd:ee:ff from 192.168.1.5\nandroid.hardware.camera.provider@2.7::ICameraProvider/internal/0\nversion 1.2.3.4\n";
        assert_eq!(clean(t), "[ro.board.platform]: [mt6899]\nclient [-] at [-] from [-]\nandroid.hardware.camera.provider@2.7::ICameraProvider/internal/0\nversion 1.2.3.4\n");
    }
    #[test]
    fn knows_when_the_makers_app_has_the_camera() {
        let at = |who: &str, rest: &str| format!("Active Camera Clients:\n[(Camera ID: 2, Client Package Name: {who}, x)]\nAllowed user IDs: 0\n CONNECT com.android.camera (PID 1)\n  Operation mode: CUSTOM (33011)\n  Stream[1]: Output\n      Dims: 8192 x 6144, format 0x21, dataspace 0x0\n      Frames produced: {rest}\n== internal/0 static info: ==\n Dims: 1\n");
        let s = state(&at("com.android.camera", "5")).unwrap();
        assert!(s.contains("33011") && s.contains("8192") && !s.contains("Dims: 1\n"));
        // Only new streams make a new state; others' sessions do not count.
        assert_eq!(state(&at("com.android.camera", "9")), Some(s));
        assert_eq!((state(&at("org.other", "5")), state(&at("com.android.cameraextensions", "5")), state("== static info")), (None, None, None));
        assert!(decides("/vendor/lib64/libmicamera_hal_core.so") && decides("/vendor/lib64/libecoengine.so") && !decides("/vendor/lib64/libcamlog.so") && !decides("/x/libmicamera_a.json"));
    }
    #[test]
    fn knows_sensor_names() {
        let s = sensors("probe imx882_main ov08d10-wide S5KJN1 gc08a8 sc800cs history hi hi1634 scale ovh over gcc screen imx");
        assert_eq!(s.into_iter().collect::<Vec<_>>(), ["gc08a8", "hi1634", "imx882", "ov08d10", "s5kjn1", "sc800cs"]);
    }
    #[test]
    fn picks_camera_files() {
        assert!(about_camera("/vendor/lib64/hw/android.hardware.camera.provider@2.7-impl-mediatek.so"));
        assert!(about_camera("/odm/lib64/libarcsoft_portrait.so"));
        assert!(about_camera("/vendor/lib64/libecoengine.so"));
        assert!(about_camera("/vendor/lib64/lib_eis.so"));
        assert!(!about_camera("/system/lib64/libweistring.so"));
        assert!(!about_camera("/system/framework/services.jar"));
    }
    #[test]
    fn shell_answers_binary_and_survives_odd_names() {
        let mut s = Shell::open(&std::env::temp_dir()).unwrap();
        assert_eq!(s.run("printf 'a\\000b'").unwrap(), b"a\0b");
        assert_eq!(s.run(&format!("printf %s {}", quote("it's $HOME `x`"))).unwrap(), b"it's $HOME `x`");
        assert_eq!(s.run("exit 3").unwrap(), b"");
    }
}
