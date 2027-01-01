//! Puts another file in the place of one that the camera driver reads when it starts, as root. The
//! phone's own file is not touched: the new one is laid over it in memory, and a restart of the phone
//! takes it away. Only for owners who switched that on.
use crate::log;
use anyhow::{Context, Result, bail, ensure};
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Most of the time goes to the owner, who may be asked whether this app may be root, and to the
/// driver, which takes some seconds to start.
const LONGEST: Duration = Duration::from_secs(45);

/// `N`: what makes a command act for the whole phone, and not only for this app. `restart` stops the
/// camera driver; Android starts it again at once. It is found by the library that reads the file.
const HEAD: &str = r#"N="nsenter -t 1 -m --"
$N true 2>/dev/null || N=
named() { pidof camerahalserver; }
loaded() { grep -l libecoengine.so /proc/[0-9]*/maps 2>/dev/null | cut -d/ -f3; }
restart() {
drivers=named
old=$(named)
[ -n "$old" ] || { drivers=loaded; old=$(loaded); }
[ -n "$old" ] || { echo "no camera driver is running"; return 1; }
kill $old
for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do
sleep 0.5
[ $i = 6 ] && kill -9 $old 2>/dev/null
new=$($drivers)
[ -n "$new" ] && [ "$new" != "$old" ] && { echo "driver $old is $new now"; return 0; }
done
echo "the camera driver did not come back"
return 1
}
"#;
const READ: &str = r#"[ "$(id -u)" = 0 ] || exit 3
$N cat "$F""#;
/// Takes the new text from its input. In `/dev` nothing survives a restart; if files there cannot get
/// the label the driver needs, one in the folder for tests can.
const LAY: &str = r#"label=$(ls -Z "$F" 2>/dev/null | cut -d' ' -f1)
I=/dev/.lumina-guests
cat > $I || { echo "no place for it"; exit 4; }
for T in $I /data/local/tmp/.lumina-guests; do
[ $T = $I ] || cat $I > $T || continue
chmod 644 $T || continue
case "$label" in *:*) chcon "$label" $T || continue;; esac
$N mount -o bind $T "$F" && laid=1 && break
done
[ -n "$laid" ] || { echo "could not be laid over"; exit 4; }
$N grep -q "$M" "$F" || { $N umount "$F"; echo "is not what it should be"; exit 5; }
restart || { $N umount "$F"; exit 6; }
for p in $new; do
grep -q "$M" "/proc/$p/root$F" || { $N umount "$F"; echo "the driver does not see it"; exit 6; }
done
"#;
const LIFT: &str = r#"[ "$(id -u)" = 0 ] || exit 3
$N grep -q "$M" "$F" || exit 0
$N umount "$F" && restart"#;

/// What a script says, run as root. It is stopped if it takes too long.
fn root(script: &str, file: &str, mark: &str, input: &str) -> Result<String> {
    // Neither has anything in it that the shell would take for more than text.
    ensure!([file, mark].iter().all(|s| s.bytes().all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))), "a strange name");
    let script = format!("F={file}\nM={mark}\n{HEAD}{script}");
    let mut child = ["su", "/system/bin/su", "/debug_ramdisk/su"]
        .iter()
        .find_map(|su| Command::new(su).args(["-c", &script]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok())
        .context("no root")?;
    let (mut to, mut from) = (child.stdin.take().context("no input")?, child.stdout.take().context("no output")?);
    let input = input.to_owned();
    std::thread::spawn(move || to.write_all(input.as_bytes()));
    let said = std::thread::spawn(move || {
        let mut v = vec![];
        let _ = from.read_to_end(&mut v);
        String::from_utf8_lossy(&v).into_owned()
    });
    let start = Instant::now();
    let code = loop {
        if let Some(c) = child.try_wait()? {
            break c;
        }
        if start.elapsed() > LONGEST {
            let _ = child.kill();
            let _ = child.wait();
            bail!("root did not answer");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let said = said.join().unwrap_or_default();
    ensure!(code.success(), "{}", if matches!(code.code(), Some(4..=6)) { said.trim() } else { "root not granted" });
    Ok(said)
}
/// Lays what `change` makes of the file over it, and starts the driver anew so that it reads it.
/// False if that had been done before, which the text `mark` in it tells. Nobody may have a camera open.
pub fn open(file: &str, mark: &str, change: impl FnOnce(&str) -> Option<String>) -> Result<bool> {
    let old = root(READ, file, mark, "")?;
    if old.contains(mark) {
        return Ok(false);
    }
    let new = change(&old).with_context(|| format!("{file} is not as expected, {} letters", old.len()))?;
    let said = root(LAY, file, mark, &new)?;
    log::info!("door: {}", said.trim().replace('\n', ", "));
    Ok(true)
}
/// Takes it away again.
pub fn shut(file: &str, mark: &str) -> Result<()> {
    let said = root(LIFT, file, mark, "")?;
    log::info!("door: shut, {}", said.trim());
    Ok(())
}
