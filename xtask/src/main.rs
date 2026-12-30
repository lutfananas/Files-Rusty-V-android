//! Builds the APK without Gradle:  cargo xtask apk [photos|camera|probe] [arm64|x86_64]...  (default photos, arm64)
use anyhow::{Context, Result, bail, ensure};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const MIN_SDK: u32 = 31;
const TARGET_SDK: u32 = 37;

/// Name on the command line, package, library, folder, finished file.
const APPS: [(&str, &str, &str, &str, &str); 3] = [
    ("photos", "lumina-android", "liblumina_android.so", "crates/android", "Lumina.apk"),
    ("camera", "camera-android", "libcamera_android.so", "crates/camera-android", "LuminaCamera.apk"),
    ("probe", "probe", "libprobe.so", "crates/probe", "LuminaProbe.apk"),
];

fn run(c: &mut Command) -> Result<()> {
    let s = c.status().with_context(|| format!("cannot start {:?}", c.get_program()))?;
    ensure!(s.success(), "{:?} failed", c.get_program());
    Ok(())
}
/// The highest-numbered entry of a directory such as build-tools/.
fn newest(dir: &Path) -> Result<PathBuf> {
    let key = |p: &PathBuf| p.file_name().unwrap().to_string_lossy().split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse::<u32>().ok()).collect::<Vec<_>>();
    let all = std::fs::read_dir(dir).with_context(|| format!("{} is missing", dir.display()))?;
    all.filter_map(|e| Some(e.ok()?.path())).max_by_key(key).with_context(|| format!("{} is empty", dir.display()))
}
fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some("apk") {
        bail!("usage: cargo xtask apk [photos|camera|probe] [arm64|x86_64]...");
    }
    let named = args.get(1).and_then(|a| APPS.iter().find(|p| p.0 == a));
    let (_, package, lib, folder, file) = *named.unwrap_or(&APPS[0]);
    let mut abis: Vec<&str> = args[1 + named.is_some() as usize..].iter().map(String::as_str).collect();
    if abis.is_empty() {
        abis.push("arm64");
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let sdk = PathBuf::from(std::env::var("ANDROID_HOME").or_else(|_| std::env::var("ANDROID_SDK_ROOT")).unwrap_or_else(|_| "/opt/android-sdk".into()));
    let tools = newest(&sdk.join("build-tools"))?;
    let platform = newest(&sdk.join("platforms"))?.join("android.jar");
    let ndk = std::env::var("ANDROID_NDK_HOME").map(PathBuf::from).or_else(|_| newest(&sdk.join("ndk")))?;
    let host = newest(&ndk.join("toolchains/llvm/prebuilt"))?;
    let out = root.join("target/apk");
    std::fs::create_dir_all(&out)?;

    let mut libs = vec![];
    for abi in &abis {
        let (triple, dir) = match *abi {
            "arm64" => ("aarch64-linux-android", "arm64-v8a"),
            "x86_64" => ("x86_64-linux-android", "x86_64"),
            other => bail!("unknown ABI {other}"),
        };
        let clang = host.join(format!("bin/{triple}{MIN_SDK}-clang"));
        let var = triple.replace('-', "_");
        let mut c = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
        c.current_dir(root).args(["build", "--release", "-p", package, "--lib", "--target", triple]);
        c.env(format!("CARGO_TARGET_{}_LINKER", var.to_uppercase()), &clang);
        c.env(format!("CC_{var}"), &clang).env(format!("AR_{var}"), host.join("bin/llvm-ar"));
        if *abi == "arm64" {
            // Every phone with Android 12 has these; the recognition models gain a lot from them.
            c.env(format!("CARGO_TARGET_{}_RUSTFLAGS", var.to_uppercase()), "-C link-arg=-Wl,-z,max-page-size=16384");
        }
        run(&mut c)?;
        libs.push((format!("lib/{dir}/{lib}"), root.join(format!("target/{triple}/release/{lib}"))));
    }

    let (res, raw, zipped, signed) = (out.join("res.zip"), out.join("raw.apk"), out.join("unsigned.apk"), out.join(file));
    let app = root.join(folder);
    run(Command::new(tools.join("aapt2")).arg("compile").arg("--dir").arg(app.join("res")).arg("-o").arg(&res))?;
    let version = env!("CARGO_PKG_VERSION");
    let code = version.split('.').filter_map(|n| n.parse::<u32>().ok()).fold(0, |a, n| a * 100 + n);
    run(Command::new(tools.join("aapt2"))
        .args(["link", "--min-sdk-version", &MIN_SDK.to_string(), "--target-sdk-version", &TARGET_SDK.to_string()])
        .args(["--version-code", &code.to_string(), "--version-name", version])
        .arg("-I").arg(&platform).arg("--manifest").arg(app.join("AndroidManifest.xml")).arg("-o").arg(&raw).arg(&res))?;

    // Libraries stay uncompressed so the system can run them straight from the APK.
    let mut old = ZipArchive::new(std::fs::File::open(&raw)?)?;
    let mut new = ZipWriter::new(std::fs::File::create(&zipped)?);
    for i in 0..old.len() {
        new.raw_copy_file(old.by_index_raw(i)?)?;
    }
    let mut buf = vec![];
    for (name, path) in &libs {
        buf.clear();
        std::fs::File::open(path)?.read_to_end(&mut buf)?;
        new.start_file(name.as_str(), SimpleFileOptions::default().compression_method(CompressionMethod::Stored).large_file(false))?;
        new.write_all(&buf)?;
    }
    new.finish()?;
    let aligned = out.join("aligned.apk");
    run(Command::new(tools.join("zipalign")).args(["-f", "-P", "16", "4"]).arg(&zipped).arg(&aligned))?;

    // Your own key can be given; otherwise one is made once and kept out of git.
    let (store, pass) = match (std::env::var("LUMINA_KEYSTORE"), std::env::var("LUMINA_KEYSTORE_PASS")) {
        (Ok(s), Ok(p)) => (PathBuf::from(s), p),
        _ => (root.join("keystore/local.jks"), "lumina-local".to_owned()),
    };
    if !store.exists() {
        std::fs::create_dir_all(store.parent().unwrap())?;
        run(Command::new("keytool").args(["-genkeypair", "-alias", "lumina", "-keyalg", "RSA", "-keysize", "3072", "-validity", "10000", "-dname", "CN=Lumina local build"]).arg("-keystore").arg(&store).args(["-storepass", &pass, "-keypass", &pass]))?;
    }
    run(Command::new(tools.join("apksigner")).arg("sign").arg("--ks").arg(&store).arg("--ks-pass").arg("env:LUMINA_PASS").env("LUMINA_PASS", &pass).arg("--out").arg(&signed).arg(&aligned))?;
    run(Command::new(tools.join("apksigner")).arg("verify").arg(&signed))?;
    println!("{} ({:.1} MB)", signed.display(), std::fs::metadata(&signed)?.len() as f64 / 1e6);
    Ok(())
}
