//! One long-lived shell, as root when the owner allows it. Answers come through a file, so that
//! binary output arrives whole and the superuser app asks only once.
use anyhow::{Context, Result, bail};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

pub struct Shell {
    child: Child,
    to: ChildStdin,
    lines: Receiver<String>,
    file: PathBuf,
    n: u32,
    pub root: bool,
}
impl Drop for Shell {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
/// For use between single quotes.
pub fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}
impl Shell {
    fn start(program: &[&str], dir: &Path, wait: Duration) -> Result<Self> {
        let mut child = Command::new(program[0]).args(&program[1..]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().with_context(|| program[0].to_owned())?;
        let (to, from) = (child.stdin.take().context("no input")?, child.stdout.take().context("no output")?);
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for l in BufReader::new(from).lines().map_while(|l| l.ok()) {
                if tx.send(l).is_err() {
                    break;
                }
            }
        });
        let file = dir.join(format!("answer-{}", child.id()));
        // Made by us: root only fills it, which keeps it readable for the app.
        std::fs::write(&file, b"")?;
        let mut me = Shell { child, to, lines, file, n: 0, root: false };
        let who = me.within("id -u", wait)?;
        me.root = who.trim_ascii() == b"0";
        Ok(me)
    }
    /// Root if it can be had, else the app's own rights. Asking may take the owner a while.
    pub fn open(dir: &Path) -> Result<Self> {
        for su in ["su", "/system/bin/su", "/debug_ramdisk/su", "/sbin/su"] {
            if let Ok(s) = Self::start(&[su], dir, Duration::from_secs(60))
                && s.root
            {
                return Ok(s);
            }
        }
        Self::start(&["sh"], dir, Duration::from_secs(10))
    }
    pub fn run(&mut self, cmd: &str) -> Result<Vec<u8>> {
        self.within(cmd, Duration::from_secs(90))
    }
    pub fn text(&mut self, cmd: &str) -> String {
        match self.run(cmd) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(e) => format!("({e})\n"),
        }
    }
    fn within(&mut self, cmd: &str, wait: Duration) -> Result<Vec<u8>> {
        self.n += 1;
        let mark = format!("--done-{}-{}--", self.child.id(), self.n);
        // The limit inside ends a stuck tool; the one below a stuck shell.
        let secs = wait.as_secs().max(2) - 1;
        writeln!(self.to, "timeout {secs} sh -c {} > {} 2>/dev/null < /dev/null; echo {mark}", quote(cmd), quote(&self.file.to_string_lossy()))?;
        self.to.flush()?;
        loop {
            match self.lines.recv_timeout(wait + Duration::from_secs(5)) {
                Ok(l) if l.contains(&mark) => return Ok(std::fs::read(&self.file)?),
                Ok(_) => {}
                Err(_) => bail!("no answer"),
            }
        }
    }
}
