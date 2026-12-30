//! Shared albums over the local network. The phone itself is the server; guests use any browser.
//! The pages carry no script at all, so nothing a guest types can ever run anywhere.
use crate::library;
use crate::platform::{Media, Platform};
use crate::work::Waker;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const FILE: &str = "shared.json";
pub const DAY30: i64 = 30 * 86_400_000;
const MAX_POSTS: usize = 5000;
const MAX_MEMBERS: usize = 200;
const MAX_COMMENTS: usize = 500;
const MAX_FILE: u64 = 4 << 30;
const MAX_THREADS: usize = 24;
/// The owner of the phone.
pub const HOST: u32 = 0;
pub const EMOJI: [&str; 8] = ["❤️", "👍", "😂", "😍", "😮", "😢", "👏", "🎉"];

#[derive(Clone, Copy, PartialEq, PartialOrd, Debug, Default, Serialize, Deserialize)]
pub enum Level {
    /// See, react and comment.
    #[default]
    View,
    /// Also add photos and videos.
    Add,
    /// Also remove what others added.
    Manage,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Member {
    pub id: u32,
    pub name: String,
    key: String,
    pub level: Level,
    pub seen: i64,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Comment {
    pub id: u32,
    pub from: u32,
    pub text: String,
    pub at: i64,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Post {
    pub media: Media,
    pub from: u32,
    pub at: i64,
    pub reactions: BTreeMap<u32, String>,
    pub comments: Vec<Comment>,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Shared {
    pub id: u32,
    pub name: String,
    pub token: String,
    pub on: bool,
    /// What people who join may do.
    pub level: Level,
    /// The link stops working then.
    pub until: Option<i64>,
    /// Files keep the place they were taken.
    pub places: bool,
    pub members: Vec<Member>,
    pub posts: Vec<Post>,
    next: u32,
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub albums: Vec<Shared>,
    /// How the owner is called by the guests.
    pub host: String,
    port: u16,
}

impl Shared {
    pub fn live(&self, now: i64) -> bool {
        self.on && self.until.is_none_or(|t| t > now)
    }
    fn number(&mut self) -> u32 {
        self.next += 1;
        self.next
    }
    pub fn post(&self, media: u64) -> Option<&Post> {
        self.posts.iter().find(|p| p.media.id == media)
    }
    fn post_mut(&mut self, media: u64) -> Option<&mut Post> {
        self.posts.iter_mut().find(|p| p.media.id == media)
    }
    pub fn who(&self, id: u32, host: &str) -> String {
        if id == HOST {
            return host.to_owned();
        }
        self.members.iter().find(|m| m.id == id).map_or_else(|| crate::util::tr("Former member", "Mantan anggota").to_owned(), |m| m.name.clone())
    }
    pub fn react(&mut self, media: u64, who: u32, e: &str) {
        let Some(p) = self.post_mut(media) else { return };
        // The same one again takes it back.
        if p.reactions.get(&who).is_some_and(|x| x == e) || !is_emoji(e) {
            p.reactions.remove(&who);
        } else {
            p.reactions.insert(who, e.to_owned());
        }
    }
    pub fn comment(&mut self, media: u64, who: u32, text: &str, at: i64) {
        let text = clean(text, 500);
        let id = self.number();
        if let Some(p) = self.post_mut(media).filter(|p| !text.is_empty() && p.comments.len() < MAX_COMMENTS) {
            p.comments.push(Comment { id, from: who, text, at });
        }
    }
    pub fn renew(&mut self) -> Result<()> {
        self.token = secret()?;
        self.members.clear();
        Ok(())
    }
}
impl State {
    pub fn album(&self, id: u32) -> Option<&Shared> {
        self.albums.iter().find(|a| a.id == id)
    }
    pub fn album_mut(&mut self, id: u32) -> Option<&mut Shared> {
        self.albums.iter_mut().find(|a| a.id == id)
    }
    pub fn create(&mut self, name: String, media: Vec<Media>, now: i64) -> Result<u32> {
        let id = self.albums.iter().map(|a| a.id).max().unwrap_or(0) + 1;
        let mut a = Shared { id, name, token: secret()?, on: true, level: Level::Add, ..Default::default() };
        a.add(media, HOST, now);
        self.albums.push(a);
        Ok(id)
    }
    pub fn host_name(&self) -> String {
        if self.host.is_empty() { crate::util::tr("Owner", "Pemilik").to_owned() } else { self.host.clone() }
    }
}
impl Shared {
    pub fn add(&mut self, media: Vec<Media>, from: u32, at: i64) {
        for m in media {
            if self.posts.len() < MAX_POSTS && self.post(m.id).is_none() {
                self.posts.push(Post { media: m, from, at, ..Default::default() });
            }
        }
    }
}

/// 128 random bits, as text that is easy to put in a link.
fn secret() -> Result<String> {
    let mut b = [0u8; 16];
    File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(b.iter().fold(String::new(), |mut s, x| {
        let _ = write!(s, "{x:02x}");
        s
    }))
}
/// One line of text without control characters.
fn clean(s: &str, most: usize) -> String {
    let t: String = s.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !c.is_control() && !matches!(*c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')).take(most).collect();
    t.trim().to_owned()
}
pub fn is_emoji(s: &str) -> bool {
    !s.is_empty() && s.len() <= 40 && s.chars().all(|c| matches!(c as u32, 0xA9 | 0xAE | 0x200D | 0x203C..=0x3299 | 0xFE0F | 0x1F000..=0x1FAFF | 0xE0020..=0xE007F)) && s.chars().any(|c| !matches!(c as u32, 0x200D | 0xFE0F))
}

// ------------------------------------------------------------------------- the service
pub struct Hub {
    dir: PathBuf,
    state: Mutex<State>,
    /// Goes up with every change.
    pub ver: AtomicU64,
    /// Guests added files the library does not list yet.
    pub fresh: AtomicBool,
    port: AtomicUsize,
    stop: AtomicBool,
    threads: AtomicUsize,
    plat: Arc<dyn Platform>,
    wake: Waker,
    small: Mutex<HashMap<(u64, u32), Arc<Vec<u8>>>>,
}
impl Hub {
    pub fn new(plat: Arc<dyn Platform>, wake: Waker) -> Arc<Hub> {
        let dir = plat.data_dir();
        let state: State = library::load(&dir, FILE);
        // Uploads that were cut off.
        let _ = std::fs::remove_dir_all(dir.join("incoming"));
        Arc::new(Hub { dir, state: Mutex::new(state), ver: AtomicU64::new(1), fresh: AtomicBool::new(false), port: AtomicUsize::new(0), stop: AtomicBool::new(false), threads: AtomicUsize::new(0), plat, wake, small: Mutex::default() })
    }
    pub fn look(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Changes something and writes it down.
    pub fn change<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        let mut s = self.look();
        let r = f(&mut s);
        if let Err(e) = library::store(&self.dir, FILE, &*s) {
            log::error!("{FILE}: {e}");
        }
        drop(s);
        self.ver.fetch_add(1, Relaxed);
        (self.wake)();
        r
    }
    /// Listens while there is something to share, and only then.
    pub fn sync(self: &Arc<Self>) {
        let now = self.plat.now();
        let want = self.look().albums.iter().any(|a| a.live(now));
        if !want {
            self.stop.store(true, Relaxed);
            return;
        }
        self.stop.store(false, Relaxed);
        if self.port.load(Relaxed) != 0 {
            return;
        }
        let last = self.look().port;
        // The same port as last time, so that links stay good.
        let Ok(l) = TcpListener::bind(("0.0.0.0", last)).or_else(|_| TcpListener::bind(("0.0.0.0", 0))).inspect_err(|e| log::error!("shared albums: {e}")) else { return };
        let Ok(port) = l.local_addr().map(|a| a.port()) else { return };
        if port != last {
            self.change(|s| s.port = port);
        }
        if l.set_nonblocking(true).is_err() {
            return;
        }
        self.port.store(port as usize, Relaxed);
        let hub = self.clone();
        std::thread::spawn(move || {
            while !hub.stop.load(Relaxed) {
                match l.accept() {
                    Ok((s, _)) if hub.threads.load(Relaxed) < MAX_THREADS => {
                        hub.threads.fetch_add(1, Relaxed);
                        let h = hub.clone();
                        std::thread::spawn(move || {
                            // Counted down even if something in there panics.
                            struct Leave(Arc<Hub>);
                            impl Drop for Leave {
                                fn drop(&mut self) {
                                    self.0.threads.fetch_sub(1, Relaxed);
                                }
                            }
                            let l = Leave(h);
                            if let Err(e) = l.0.serve(s) {
                                log::debug!("guest: {e:#}");
                            }
                        });
                    }
                    Ok(_) => {}
                    Err(_) => std::thread::sleep(Duration::from_millis(60)),
                }
            }
            drop(l);
            hub.port.store(0, Relaxed);
            // Switched on again while this was ending.
            if !hub.stop.load(Relaxed) {
                hub.sync();
            }
        });
    }
    pub fn link(&self, album: u32) -> Option<String> {
        let port = self.port.load(Relaxed);
        let ip = self.plat.address()?;
        let s = self.look();
        let a = s.album(album)?;
        (port != 0).then(|| format!("http://{ip}:{port}/{}", a.token))
    }

    fn serve(&self, s: TcpStream) -> Result<()> {
        s.set_nonblocking(false)?;
        s.set_read_timeout(Some(Duration::from_secs(20)))?;
        s.set_write_timeout(Some(Duration::from_secs(60)))?;
        s.set_nodelay(true)?;
        let mut out = s.try_clone()?;
        let mut r = BufReader::with_capacity(64 << 10, s);
        let q = match Request::read(&mut r) {
            Ok(q) => q,
            Err(e) => {
                let _ = head(&mut out, 400, "text/plain", 0, "");
                return Err(e);
            }
        };
        let res = self.answer(&q, &mut r, &mut out);
        if let Err(e) = &res {
            log::debug!("{} {}: {e:#}", q.method, q.path.len());
        }
        // What is left of a refused upload must be read, or the browser never shows the answer.
        let _ = r.get_ref().set_read_timeout(Some(Duration::from_millis(300)));
        let _ = out.shutdown(std::net::Shutdown::Write);
        let _ = std::io::copy(&mut r.take(1 << 20), &mut std::io::sink());
        res
    }
    fn answer(&self, q: &Request, r: &mut BufReader<TcpStream>, out: &mut TcpStream) -> Result<()> {
        let now = self.plat.now();
        let parts: Vec<&str> = q.path.split('/').filter(|p| !p.is_empty()).collect();
        let token = parts.first().copied().unwrap_or("");
        let l = Lang(q.indonesian);
        let id = self.look().albums.iter().find(|a| a.live(now) && same(&a.token, token)).map(|a| a.id);
        let Some(id) = id else {
            return page(out, 404, l, l.t("Not found", "Tidak ditemukan"), &format!("<main class=c><h1>{}</h1><p>{}</p></main>", l.t("This link does not work", "Tautan ini tidak berlaku"), l.t("The album is no longer shared, or the link has changed.", "Album tidak lagi dibagikan, atau tautannya sudah diganti.")));
        };
        let base = format!("/{token}");
        let key = q.cookie.as_deref().unwrap_or("");
        let me = self.look().album(id).and_then(|a| a.members.iter().find(|m| same(&m.key, key)).cloned());
        let what = parts.get(1).copied().unwrap_or("");
        let num = |i: usize| parts.get(i).and_then(|v| v.parse::<u64>().ok());
        let post = q.method == "POST";
        ensure!(post || q.method == "GET" || q.method == "HEAD", "method");

        let Some(me) = me else {
            if post && what == "join" {
                let f = q.form(r)?;
                let name = clean(f.get("name").map_or("", String::as_str), 40);
                let key = secret()?;
                let ok = !name.is_empty() && self.change(|s| {
                    let Some(a) = s.album_mut(id).filter(|a| a.members.len() < MAX_MEMBERS) else { return false };
                    let (n, level) = (a.number(), a.level);
                    a.members.push(Member { id: n, name, key: key.clone(), level, seen: now });
                    true
                });
                let extra = if ok { format!("Set-Cookie: m={key}; Path={base}; HttpOnly; SameSite=Lax; Max-Age=5184000\r\n") } else { String::new() };
                return go(out, &base, &extra);
            }
            if !what.is_empty() {
                return go(out, &base, "");
            }
            let s = self.look();
            let a = s.album(id).context("gone")?;
            let html = format!(
                "<main class=c><h1>{}</h1><p>{}</p><form method=post action=\"{base}/join\"><input name=name maxlength=40 required autofocus autocomplete=name placeholder=\"{}\"><button>{}</button></form><p class=s>{}</p></main>",
                esc(&a.name),
                esc(&match l.0 { true => format!("{} mengajak Anda ke album ini.", s.host_name()), false => format!("{} invites you to this album.", s.host_name()) }),
                l.t("Your name", "Nama Anda"), l.t("Join", "Gabung"),
                l.t("Works while the phone and you are on the same Wi-Fi.", "Berfungsi selama Anda dan ponsel itu di Wi-Fi yang sama."),
            );
            let name = a.name.clone();
            drop(s);
            return page(out, 200, l, &name, &html);
        };

        if post {
            let back = num(2).map_or(base.clone(), |p| format!("{base}/v/{p}"));
            match what {
                "react" => {
                    let f = q.form(r)?;
                    let own = clean(f.get("own").map_or("", String::as_str), 12);
                    let e = if own.is_empty() { f.get("e").cloned().unwrap_or_default() } else { own };
                    let p = num(2).context("post")?;
                    self.change(|s| s.album_mut(id).map(|a| a.react(p, me.id, &e)));
                    go(out, &back, "")
                }
                "comment" => {
                    let f = q.form(r)?;
                    let p = num(2).context("post")?;
                    let t = f.get("t").cloned().unwrap_or_default();
                    self.change(|s| s.album_mut(id).map(|a| a.comment(p, me.id, &t, now)));
                    go(out, &format!("{back}#c"), "")
                }
                // Your own, or anyone's if you manage the album.
                "uncomment" => {
                    let (p, c) = (num(2).context("post")?, num(3).context("comment")?);
                    self.change(|s| s.album_mut(id).and_then(|a| a.post_mut(p)).map(|p| p.comments.retain(|x| x.id as u64 != c || !(x.from == me.id || me.level >= Level::Manage))));
                    go(out, &format!("{back}#c"), "")
                }
                "remove" => {
                    let p = num(2).context("post")?;
                    self.change(|s| s.album_mut(id).map(|a| a.posts.retain(|x| x.media.id != p || !(x.from == me.id || me.level >= Level::Manage))));
                    go(out, &base, "")
                }
                "add" if me.level >= Level::Add => {
                    let r = self.receive(q, r, id, me.id);
                    match r {
                        Ok(n) => go(out, &format!("{base}?n={n}"), ""),
                        Err(e) => {
                            log::warn!("upload: {e:#}");
                            page(out, 400, l, "", &format!("<main class=c><h1>{}</h1><p>{}</p><a class=b href=\"{base}\">OK</a></main>", l.t("Could not add this", "Tidak bisa ditambahkan"), l.t("Only photos and videos up to 4 GB can be added.", "Hanya foto dan video hingga 4 GB yang bisa ditambahkan.")))
                        }
                    }
                }
                _ => go(out, &base, ""),
            }
        } else {
            let find = |p: u64| self.look().album(id).and_then(|a| Some((a.post(p)?.media.clone(), a.places)));
            match what {
                "" => {
                    if now - me.seen > 60_000 {
                        self.change(|s| s.album_mut(id).and_then(|a| a.members.iter_mut().find(|m| m.id == me.id)).map(|m| m.seen = now));
                    }
                    let (name, html) = self.album_page(id, &me, &base, q, l)?;
                    page(out, 200, l, &name, &html)
                }
                "v" => match self.post_page(id, num(2).unwrap_or(0), &me, &base, l, now) {
                    Some((name, html)) => page(out, 200, l, &name, &html),
                    None => go(out, &base, ""),
                },
                "t" | "p" => {
                    let (m, _) = find(num(2).context("post")?).context("not in this album")?;
                    let px = if what == "t" { 480 } else { 1600 };
                    let Some(d) = self.preview(&m, px) else { return head(out, 404, "text/plain", 0, "") };
                    head(out, 200, "image/jpeg", d.len() as u64, "Cache-Control: private, max-age=86400\r\n")?;
                    if q.method != "HEAD" {
                        out.write_all(&d)?;
                    }
                    Ok(())
                }
                "o" => {
                    let (m, places) = find(num(2).context("post")?).context("not in this album")?;
                    self.original(&m, places, q, out)
                }
                _ => go(out, &base, ""),
            }
        }
    }
    fn preview(&self, m: &Media, px: u32) -> Option<Arc<Vec<u8>>> {
        if let Some(d) = self.small.lock().unwrap_or_else(|e| e.into_inner()).get(&(m.id, px)) {
            return Some(d.clone());
        }
        let img = if m.video { self.plat.still(m, 0, px, false)? } else { self.plat.decode(m, px)? };
        let d = Arc::new(crate::meta::jpeg(&img, 84, None).ok()?);
        let mut c = self.small.lock().unwrap_or_else(|e| e.into_inner());
        if c.values().map(|v| v.len()).sum::<usize>() > 32 << 20 {
            c.clear();
        }
        c.insert((m.id, px), d.clone());
        Some(d)
    }
    /// The file itself, in full size, whole or in parts as players ask for it.
    fn original(&self, m: &Media, places: bool, q: &Request, out: &mut TcpStream) -> Result<()> {
        let mut f = self.plat.file(m)?;
        let len = f.seek(SeekFrom::End(0))?;
        let fixes = if places { vec![] } else { hide_places(&mut f, len, m.video)? };
        let (from, to, code) = match q.range {
            Some((a, b)) if len > 0 => {
                let (a, b) = match (a, b) {
                    (Some(a), b) => (a, b.unwrap_or(len - 1).min(len - 1)),
                    (None, Some(n)) => (len - n.min(len), len - 1),
                    _ => (0, len - 1),
                };
                if a > b {
                    return head(out, 416, "text/plain", 0, &format!("Content-Range: bytes */{len}\r\n"));
                }
                (a, b + 1, 206)
            }
            _ => (0, len, 200),
        };
        let mime = if safe_mime(&m.mime) { m.mime.as_str() } else { "application/octet-stream" };
        let name: String = m.name.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' }).take(80).collect();
        let mut x = format!("Accept-Ranges: bytes\r\nCache-Control: private, max-age=3600\r\nContent-Disposition: {}; filename=\"{name}\"\r\n", if q.query.contains("save") { "attachment" } else { "inline" });
        if code == 206 {
            let _ = write!(x, "Content-Range: bytes {from}-{}/{len}\r\n", to - 1);
        }
        head(out, code, mime, to - from, &x)?;
        if q.method == "HEAD" {
            return Ok(());
        }
        f.seek(SeekFrom::Start(from))?;
        let (mut at, mut b) = (from, vec![0u8; 256 << 10]);
        while at < to {
            let n = f.read(&mut b[..((to - at).min(256 << 10)) as usize])?;
            ensure!(n > 0, "the file got shorter");
            for (p, v) in &fixes {
                for (i, x) in v.iter().enumerate() {
                    let k = p + i as u64;
                    if k >= at && k < at + n as u64 {
                        b[(k - at) as usize] = *x;
                    }
                }
            }
            out.write_all(&b[..n])?;
            at += n as u64;
        }
        Ok(())
    }
    /// Files from a guest: into a folder of our own first, into the library only when they are
    /// really photos or videos.
    fn receive(&self, q: &Request, r: &mut BufReader<TcpStream>, album: u32, from: u32) -> Result<usize> {
        let b = q.boundary.as_deref().context("no form")?;
        ensure!(q.length <= MAX_FILE, "too large");
        r.get_ref().set_read_timeout(Some(Duration::from_secs(60)))?;
        let dir = self.dir.join("incoming");
        std::fs::create_dir_all(&dir)?;
        let mut form = Parts::new(r.take(q.length), b)?;
        let mut n = 0;
        while let Some(name) = form.next()? {
            let tmp = Temp(dir.join(secret()?));
            let mut f = File::create(&tmp.0)?;
            let size = form.copy(&mut f)?;
            f.sync_all()?;
            drop(f);
            if size == 0 {
                continue; // no file chosen
            }
            let mut start = vec![];
            File::open(&tmp.0)?.take(64).read_to_end(&mut start)?;
            let (mime, ext) = sniff(&start).context("neither photo nor video")?;
            let video = mime.starts_with("video/");
            let stem: String = Path::new(&name).file_stem().and_then(|s| s.to_str()).unwrap_or("").chars().map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | ' ') { c } else { '_' }).take(60).collect();
            let name = format!("{}.{ext}", if stem.trim().is_empty() { "shared" } else { stem.trim() });
            let id = self.plat.add_file(&tmp.0, &name, mime)?;
            let now = self.plat.now();
            let m = Media { id, video, taken: now, added: now, size, name, mime: mime.into(), ..Default::default() };
            self.change(|s| s.album_mut(album).map(|a| a.add(vec![m], from, now)));
            self.fresh.store(true, Relaxed);
            n += 1;
        }
        (self.wake)();
        Ok(n)
    }

    // -- pages
    fn album_page(&self, id: u32, me: &Member, base: &str, q: &Request, l: Lang) -> Result<(String, String)> {
        let s = self.look();
        let a = s.album(id).context("gone")?;
        let host = s.host_name();
        let kind = q.arg("type").unwrap_or_default();
        let by = q.arg("by").and_then(|v| v.parse::<u32>().ok());
        let mut h = format!("<header><h1>{}</h1><p>{} · {} {}</p></header>", esc(&a.name), esc(&host), a.posts.len(), l.t("items", "item"));
        if q.arg("n").and_then(|v| v.parse::<u32>().ok()).is_some_and(|n| n > 0) {
            let _ = write!(h, "<p class=ok>{}</p>", l.t("Added. Thank you!", "Sudah ditambahkan. Terima kasih!"));
        }
        if me.level >= Level::Add {
            let _ = write!(h, "<form class=up method=post enctype=multipart/form-data action=\"{base}/add\"><input type=file name=f accept=\"image/*,video/*\" multiple required><button>{}</button></form>", l.t("Add to Album", "Tambah ke Album"));
        }
        let link = |t: &str, b: Option<u32>, name: &str| {
            let on = kind == t && by == b;
            let b = b.map_or(String::new(), |b| format!("&by={b}"));
            format!("<a class=\"f{}\" href=\"{base}?type={t}{b}\">{}</a>", if on { " on" } else { "" }, esc(name))
        };
        let mut froms: Vec<u32> = a.posts.iter().map(|p| p.from).collect();
        froms.sort_unstable();
        froms.dedup();
        h.push_str("<nav>");
        for (t, n) in [("", l.t("All", "Semua")), ("photo", l.t("Photos", "Foto")), ("video", l.t("Videos", "Video"))] {
            h += &link(t, None, n);
        }
        if froms.len() > 1 {
            for f in &froms {
                h += &link("", Some(*f), &a.who(*f, &host));
            }
        }
        h.push_str("</nav><div class=g>");
        for p in a.posts.iter().rev().filter(|p| match kind.as_str() { "photo" => !p.media.video, "video" => p.media.video, _ => true } && by.is_none_or(|b| p.from == b)) {
            let m = &p.media;
            let _ = write!(h, "<a href=\"{base}/v/{0}\"><img loading=lazy alt=\"\" src=\"{base}/t/{0}\">", m.id);
            if m.video {
                h.push_str("<i class=v>▶</i>");
            }
            let n = p.reactions.len() + p.comments.len();
            if n > 0 {
                let _ = write!(h, "<i class=n>{} {n}</i>", p.reactions.values().next().map_or("💬", String::as_str));
            }
            h.push_str("</a>");
        }
        h.push_str("</div>");
        if a.posts.is_empty() {
            let _ = write!(h, "<main class=c><p>{}</p></main>", l.t("Nothing here yet.", "Belum ada apa-apa di sini."));
        }
        Ok((a.name.clone(), h))
    }
    fn post_page(&self, id: u32, post: u64, me: &Member, base: &str, l: Lang, now: i64) -> Option<(String, String)> {
        let s = self.look();
        let a = s.album(id)?;
        let host = s.host_name();
        let i = a.posts.iter().position(|p| p.media.id == post)?;
        let (p, m) = (&a.posts[i], &a.posts[i].media);
        let k = m.id;
        let mut h = format!("<nav><a class=f href=\"{base}\">‹ {}</a>", esc(&a.name));
        // Newest first, like the grid.
        if let Some(x) = a.posts.get(i + 1) {
            let _ = write!(h, "<a class=f href=\"{base}/v/{}\">←</a>", x.media.id);
        }
        if let Some(x) = i.checked_sub(1).map(|i| &a.posts[i]) {
            let _ = write!(h, "<a class=f href=\"{base}/v/{}\">→</a>", x.media.id);
        }
        h.push_str("</nav>");
        if m.video {
            let _ = write!(h, "<video class=big controls playsinline preload=metadata poster=\"{base}/p/{k}\" src=\"{base}/o/{k}\"></video>");
        } else {
            let _ = write!(h, "<img class=big alt=\"\" src=\"{base}/p/{k}\">");
        }
        let _ = write!(h, "<main><p class=s>{} · {}</p><p><a class=b href=\"{base}/o/{k}?save\">{} ({})</a></p>", esc(&a.who(p.from, &host)), ago(p.at, now, l), l.t("Save Original", "Simpan Asli"), crate::util::bytes(m.size));
        let _ = write!(h, "<form class=e method=post action=\"{base}/react/{k}\">");
        for e in EMOJI {
            let on = p.reactions.get(&me.id).is_some_and(|x| x == e);
            let _ = write!(h, "<button name=e value=\"{e}\"{}>{e}</button>", if on { " class=on" } else { "" });
        }
        let _ = write!(h, "<input name=own maxlength=8 aria-label=emoji placeholder=\"{}\"><button name=e value=\"\">OK</button></form>", l.t("any emoji", "emoji lain"));
        for (w, e) in &p.reactions {
            let _ = write!(h, "<span class=r>{} {}</span>", esc(e), esc(&a.who(*w, &host)));
        }
        h.push_str("<section id=c>");
        for c in &p.comments {
            let _ = write!(h, "<div class=m><b>{}</b> <span class=s>{}</span><br>{}", esc(&a.who(c.from, &host)), ago(c.at, now, l), esc(&c.text));
            if c.from == me.id || me.level >= Level::Manage {
                let _ = write!(h, "<form method=post action=\"{base}/uncomment/{k}/{}\"><button class=x>{}</button></form>", c.id, l.t("Delete", "Hapus"));
            }
            h.push_str("</div>");
        }
        let _ = write!(h, "</section><form class=up method=post action=\"{base}/comment/{k}\"><input name=t maxlength=500 required placeholder=\"{}\"><button>{}</button></form>", l.t("Add a comment", "Tulis komentar"), l.t("Send", "Kirim"));
        if p.from == me.id || me.level >= Level::Manage {
            let _ = write!(h, "<form method=post action=\"{base}/remove/{k}\"><button class=x>{}</button></form>", l.t("Remove from Album", "Keluarkan dari Album"));
        }
        h.push_str("</main>");
        Some((a.name.clone(), h))
    }
}

/// Removed when it goes out of scope, however that happens.
struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The kinds of files that belong into an album, told by their first bytes.
pub fn sniff(b: &[u8]) -> Option<(&'static str, &'static str)> {
    Some(match b {
        [0xFF, 0xD8, 0xFF, ..] => ("image/jpeg", "jpg"),
        [0x89, b'P', b'N', b'G', 13, 10, 26, 10, ..] => ("image/png", "png"),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => ("image/gif", "gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => ("image/webp", "webp"),
        [0x1A, 0x45, 0xDF, 0xA3, ..] => ("video/webm", "webm"),
        [_, _, _, _, b'f', b't', b'y', b'p', brand @ ..] => match brand.get(..4)? {
            b"heic" | b"heix" | b"mif1" | b"msf1" | b"heim" | b"heis" | b"hevc" => ("image/heic", "heic"),
            b"avif" | b"avis" => ("image/avif", "avif"),
            b"qt  " => ("video/quicktime", "mov"),
            _ => ("video/mp4", "mp4"),
        },
        _ => return None,
    })
}
fn safe_mime(m: &str) -> bool {
    m != "image/svg+xml" && (m.starts_with("image/") || m.starts_with("video/")) && m.len() < 60 && m.bytes().all(|c| c.is_ascii_alphanumeric() || b"/+-.".contains(&c))
}

/// Which bytes to write over so that the file no longer says where it was taken.
fn hide_places(f: &mut File, len: u64, video: bool) -> Result<Vec<(u64, Vec<u8>)>> {
    const MOST: u64 = 96 << 20;
    if !video {
        let mut b = vec![];
        f.seek(SeekFrom::Start(0))?;
        f.take(MOST).read_to_end(&mut b)?;
        return Ok(photo_places(&b));
    }
    // Only the index of a film holds text about it.
    let (mut at, mut h) = (0u64, [0u8; 16]);
    while at + 16 <= len {
        f.seek(SeekFrom::Start(at))?;
        f.read_exact(&mut h)?;
        let mut size = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64;
        if size == 1 {
            size = u64::from_be_bytes(h[8..].try_into()?);
        } else if size == 0 {
            size = len - at;
        }
        if size < 8 {
            break;
        }
        if &h[4..8] == b"moov" {
            let mut b = vec![];
            f.seek(SeekFrom::Start(at))?;
            f.take(size.min(MOST)).read_to_end(&mut b)?;
            return Ok(film_places(&b).into_iter().map(|(p, v)| (p + at, v)).collect());
        }
        let Some(n) = at.checked_add(size) else { break };
        at = n;
    }
    Ok(vec![])
}
fn photo_places(b: &[u8]) -> Vec<(u64, Vec<u8>)> {
    let mut v = vec![];
    for i in 0..b.len().saturating_sub(8) {
        let big = match &b[i..i + 4] {
            b"II*\0" => false,
            b"MM\0*" => true,
            b"GPSL" => {
                // XMP: the numbers behind the name.
                let mut e = i;
                while e < b.len().min(i + 90) && b[e] != b'\n' {
                    e += 1;
                }
                v.push((i as u64, b[i..e].iter().map(|c| if c.is_ascii_digit() { b'0' } else { *c }).collect()));
                continue;
            }
            _ => continue,
        };
        let t = &b[i..];
        let u16a = |o: usize| t.get(o..o + 2).map(|x| if big { u16::from_be_bytes([x[0], x[1]]) } else { u16::from_le_bytes([x[0], x[1]]) });
        let u32a = |o: usize| t.get(o..o + 4).map(|x| if big { u32::from_be_bytes([x[0], x[1], x[2], x[3]]) } else { u32::from_le_bytes([x[0], x[1], x[2], x[3]]) } as usize);
        let mut fix = || -> Option<()> {
            let dir = u32a(4)?;
            let n = u16a(dir)? as usize;
            for k in 0..n.min(200) {
                let e = dir + 2 + k * 12;
                if u16a(e)? == 0x8825 {
                    let g = u32a(e + 8)?;
                    let m = u16a(g)? as usize;
                    // The values first, then the list itself.
                    for j in 0..m.min(64) {
                        let x = g + 2 + j * 12;
                        let size = [0, 1, 1, 2, 4, 8, 1, 1, 2, 4, 8, 4, 8].get(u16a(x + 2)? as usize).copied().unwrap_or(1) * u32a(x + 4)?.min(4096);
                        if size > 4 {
                            let o = u32a(x + 8)?;
                            if o + size <= t.len() {
                                v.push(((i + o) as u64, vec![0; size]));
                            }
                        }
                    }
                    v.push(((i + g) as u64, vec![0; 2 + m.min(64) * 12]));
                }
            }
            Some(())
        };
        fix();
    }
    v
}
/// Places in films are text such as `+37.4219-122.0840/`, or a `loci` box.
fn film_places(b: &[u8]) -> Vec<(u64, Vec<u8>)> {
    let mut v = vec![];
    let num = |mut i: usize| {
        let s = i;
        if !matches!(b.get(i), Some(b'+' | b'-')) {
            return None;
        }
        i += 1;
        while b.get(i).is_some_and(|c| c.is_ascii_digit() || *c == b'.') {
            i += 1;
        }
        (i - s >= 4 && b[s..i].contains(&b'.')).then_some(i)
    };
    let mut i = 0;
    while i + 4 < b.len() {
        if &b[i..i + 4] == b"loci" {
            v.push((i as u64, b"free".to_vec()));
        } else if let Some(e) = num(i).and_then(num) {
            v.push((i as u64, b[i..e].iter().map(|c| if c.is_ascii_digit() { b'0' } else { *c }).collect()));
            i = e;
            continue;
        }
        i += 1;
    }
    v
}

// ------------------------------------------------------------------------- HTTP
#[derive(Clone, Copy)]
struct Lang(bool);
impl Lang {
    fn t(self, en: &'static str, id: &'static str) -> &'static str {
        if self.0 { id } else { en }
    }
}
fn ago(at: i64, now: i64, l: Lang) -> String {
    let m = (now - at).max(0) / 60_000;
    match m {
        0 => l.t("just now", "baru saja").to_owned(),
        1..=59 => format!("{m} {}", l.t("min ago", "menit lalu")),
        60..=1439 => format!("{} {}", m / 60, l.t("h ago", "jam lalu")),
        _ => format!("{} {}", m / 1440, l.t("d ago", "hari lalu")),
    }
}
pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            _ => o.push(c),
        }
    }
    o
}
/// Takes as long for a near miss as for a wild guess.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && !a.is_empty() && a.bytes().zip(b.bytes()).fold(0, |x, (p, q)| x | (p ^ q)) == 0
}
fn head(out: &mut TcpStream, code: u16, mime: &str, len: u64, extra: &str) -> Result<()> {
    let text = match code { 200 => "OK", 206 => "Partial Content", 303 => "See Other", 400 => "Bad Request", 404 => "Not Found", _ => "Error" };
    write!(out, "HTTP/1.1 {code} {text}\r\nContent-Type: {mime}\r\nContent-Length: {len}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'; img-src 'self'; media-src 'self'; style-src 'unsafe-inline'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'\r\n{extra}\r\n")?;
    Ok(())
}
fn go(out: &mut TcpStream, to: &str, extra: &str) -> Result<()> {
    head(out, 303, "text/plain", 0, &format!("Location: {to}\r\n{extra}"))
}
const STYLE: &str = "*{box-sizing:border-box}:root{color-scheme:light dark;--b:#fff;--t:#000;--c:#f2f2f7;--d:#8a8a8e;--a:#0a84ff}@media(prefers-color-scheme:dark){:root{--b:#000;--t:#fff;--c:#1c1c1e;--d:#98989f}}body{margin:0;background:var(--b);color:var(--t);font:17px/1.4 -apple-system,system-ui,Roboto,sans-serif;padding-bottom:40px}h1{font-size:30px;margin:0}header,main,nav,.up,.ok{padding:14px 18px;max-width:900px;margin:auto}header p,.s{color:var(--d);font-size:14px;margin:4px 0}.c{text-align:center;padding-top:18vh}.g{display:grid;grid-template-columns:repeat(auto-fill,minmax(110px,1fr));gap:2px;max-width:1100px;margin:auto}.g a{position:relative;aspect-ratio:1;background:var(--c)}.g img{width:100%;height:100%;object-fit:cover;display:block}.g i{position:absolute;font:600 12px system-ui;color:#fff;text-shadow:0 1px 3px #000;bottom:6px}.v{right:7px}.n{left:7px}input{font:inherit;color:inherit;background:var(--c);border:0;border-radius:22px;padding:11px 16px;min-width:0;max-width:100%}button,.b,.f{font:600 16px system-ui;border:0;border-radius:22px;padding:11px 18px;background:var(--a);color:#fff;text-decoration:none;display:inline-block}.f,.e button,.r{background:var(--c);color:var(--t);font-size:14px;padding:8px 14px}.f{margin:0 6px 6px 0}.on{outline:2px solid var(--a)}.up{display:flex;gap:8px;padding-left:0;padding-right:0}.up input{flex:1}header~.up{padding-left:18px;padding-right:18px}.c form{display:flex;gap:8px;justify-content:center;margin:24px}.big{display:block;max-width:100%;max-height:76vh;margin:auto;background:var(--c)}.e{display:flex;flex-wrap:wrap;gap:6px;margin:12px 0}.e button{font-size:20px;padding:6px 11px}.e input{width:130px;font-size:15px}.r{border-radius:22px;display:inline-block;margin:0 6px 6px 0}.m{background:var(--c);border-radius:18px;padding:10px 14px;margin:8px 0;overflow-wrap:anywhere}.x{background:none;color:#ff453a;padding:6px 0;font-size:14px}.ok{color:#30b158}";
fn page(out: &mut TcpStream, code: u16, l: Lang, title: &str, body: &str) -> Result<()> {
    let h = format!("<!doctype html><html lang={}><meta charset=utf-8><meta name=viewport content=\"width=device-width,initial-scale=1\"><meta name=robots content=noindex><title>{}</title><style>{STYLE}</style><body>{body}</body></html>", if l.0 { "id" } else { "en" }, esc(title));
    head(out, code, "text/html; charset=utf-8", h.len() as u64, "Cache-Control: no-store\r\n")?;
    out.write_all(h.as_bytes())?;
    Ok(())
}

struct Request {
    method: String,
    path: String,
    query: String,
    cookie: Option<String>,
    length: u64,
    boundary: Option<String>,
    range: Option<(Option<u64>, Option<u64>)>,
    indonesian: bool,
}
impl Request {
    fn read(r: &mut impl BufRead) -> Result<Request> {
        let start = Instant::now();
        // The whole head must be short and arrive soon.
        let mut left = 16 << 10;
        let mut line = |left: &mut usize| -> Result<String> {
            let mut b = vec![];
            loop {
                ensure!(start.elapsed() < Duration::from_secs(20), "too slow");
                let have = r.fill_buf()?;
                ensure!(!have.is_empty(), "closed");
                let end = have.iter().position(|c| *c == b'\n');
                let n = end.map_or(have.len(), |e| e + 1);
                ensure!(n <= *left, "head too long");
                *left -= n;
                b.extend_from_slice(&have[..n]);
                r.consume(n);
                if end.is_some() {
                    break;
                }
            }
            Ok(String::from_utf8(b)?.trim_end().to_owned())
        };
        let first = line(&mut left)?;
        let mut w = first.split(' ');
        let (method, target) = (w.next().unwrap_or("").to_owned(), w.next().context("no path")?.to_owned());
        ensure!(w.next().is_some_and(|v| v.starts_with("HTTP/1.")), "not HTTP");
        let (path, query) = target.split_once('?').map_or((target.as_str(), ""), |x| x);
        let mut q = Request { method, path: path.to_owned(), query: query.to_owned(), cookie: None, length: 0, boundary: None, range: None, indonesian: false };
        loop {
            let l = line(&mut left)?;
            if l.is_empty() {
                break;
            }
            let Some((k, v)) = l.split_once(':') else { bail!("header") };
            let v = v.trim();
            match k.to_ascii_lowercase().as_str() {
                "cookie" => q.cookie = v.split(';').filter_map(|c| c.trim().strip_prefix("m=")).next().map(str::to_owned),
                "content-length" => q.length = v.parse()?,
                "transfer-encoding" => bail!("chunked"),
                "content-type" => q.boundary = v.strip_prefix("multipart/form-data").and_then(|v| v.split("boundary=").nth(1)).map(|b| b.trim_matches('"').to_owned()).filter(|b| !b.is_empty() && b.len() <= 100),
                "range" => q.range = v.strip_prefix("bytes=").filter(|v| !v.contains(',')).and_then(|v| v.split_once('-')).map(|(a, b)| (a.trim().parse().ok(), b.trim().parse().ok())),
                "accept-language" => q.indonesian = v.starts_with("id") || v.starts_with("in"),
                _ => {}
            }
        }
        Ok(q)
    }
    fn arg(&self, k: &str) -> Option<String> {
        self.query.split('&').filter_map(|p| p.split_once('=')).find(|p| p.0 == k).map(|p| unescape(p.1))
    }
    fn form(&self, r: &mut impl Read) -> Result<HashMap<String, String>> {
        ensure!(self.length <= 8 << 10, "form too long");
        let mut b = vec![0; self.length as usize];
        r.read_exact(&mut b)?;
        Ok(String::from_utf8(b)?.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (unescape(k), unescape(v))).collect())
    }
}
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let (mut o, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        let hex = |c: Option<&u8>| c.and_then(|c| (*c as char).to_digit(16));
        match (b[i], hex(b.get(i + 1)), hex(b.get(i + 2))) {
            (b'+', ..) => o.push(b' '),
            (b'%', Some(h), Some(l)) => {
                o.push((h * 16 + l) as u8);
                i += 2;
            }
            (c, ..) => o.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&o).into_owned()
}

/// The parts of a multipart form, one after the other, without holding a file in memory.
struct Parts<R> {
    r: R,
    mark: Vec<u8>,
    buf: Vec<u8>,
    end: bool,
}
impl<R: Read> Parts<R> {
    fn new(r: R, boundary: &str) -> Result<Self> {
        let mut p = Parts { r, mark: format!("\r\n--{boundary}").into_bytes(), buf: b"\r\n".to_vec(), end: false };
        p.copy(&mut std::io::sink())?;
        Ok(p)
    }
    fn fill(&mut self) -> Result<()> {
        let n = self.buf.len();
        self.buf.resize(n + (64 << 10), 0);
        let k = self.r.read(&mut self.buf[n..]);
        self.buf.truncate(n + *k.as_ref().unwrap_or(&0));
        ensure!(k? > 0, "the upload was cut off");
        Ok(())
    }
    /// The name of the next file.
    fn next(&mut self) -> Result<Option<String>> {
        if self.end {
            return Ok(None);
        }
        let end = loop {
            if let Some(i) = find(&self.buf, b"\r\n\r\n") {
                break i;
            }
            ensure!(self.buf.len() < 16 << 10, "part head too long");
            self.fill()?;
        };
        let h: String = String::from_utf8_lossy(&self.buf[..end]).into();
        self.buf.drain(..end + 4);
        let name = h.split("filename=\"").nth(1).and_then(|s| s.split('"').next()).unwrap_or("").to_owned();
        Ok(Some(name))
    }
    /// Everything up to the next part.
    fn copy(&mut self, out: &mut impl Write) -> Result<u64> {
        let mut n = 0u64;
        loop {
            if let Some(i) = find(&self.buf, &self.mark) {
                out.write_all(&self.buf[..i])?;
                self.buf.drain(..i + self.mark.len());
                while self.buf.len() < 2 {
                    self.fill()?;
                }
                self.end = self.buf.starts_with(b"--");
                return Ok(n + i as u64);
            }
            // The last bytes may be the start of a mark.
            let keep = self.mark.len() - 1;
            if self.buf.len() > keep {
                let k = self.buf.len() - keep;
                out.write_all(&self.buf[..k])?;
                self.buf.drain(..k);
                n += k as u64;
            }
            self.fill()?;
        }
    }
}
fn find(b: &[u8], what: &[u8]) -> Option<usize> {
    let first = what[0];
    let mut i = 0;
    while i + what.len() <= b.len() {
        i += b[i..=b.len() - what.len()].iter().position(|c| *c == first)?;
        if b[i..].starts_with(what) {
            return Some(i);
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gives out a few bytes at a time, like a slow network.
    struct Slow<'a>(&'a [u8], usize);
    impl Read for Slow<'_> {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            let n = self.1.min(self.0.len()).min(b.len());
            b[..n].copy_from_slice(&self.0[..n]);
            self.0 = &self.0[n..];
            Ok(n)
        }
    }
    #[test]
    fn multipart_survives_any_cut() {
        // A file full of things that look like a boundary.
        let file = b"\r\n--X\r\n--XY-\r\n-\r\n\r\n--XYY".repeat(9);
        let mut all = b"--XYZ\r\nContent-Disposition: form-data; name=\"f\"; filename=\"a b.jpg\"\r\n\r\n".to_vec();
        all.extend(&file);
        all.extend(b"\r\n--XYZ\r\nContent-Disposition: form-data; name=\"f\"; filename=\"\"\r\n\r\n\r\n--XYZ--\r\n");
        for step in [1, 2, 3, 7, 64, 5000] {
            let mut p = Parts::new(Slow(&all, step), "XYZ").unwrap();
            let mut o = vec![];
            assert_eq!(p.next().unwrap().unwrap(), "a b.jpg");
            assert_eq!(p.copy(&mut o).unwrap(), file.len() as u64);
            assert_eq!(o, file, "step {step}");
            assert_eq!(p.next().unwrap().unwrap(), "");
            assert_eq!(p.copy(&mut std::io::sink()).unwrap(), 0);
            assert!(p.next().unwrap().is_none());
        }
        assert!(Parts::new(Slow(b"--XYZ\r\nfoo", 3), "XYZ").and_then(|mut p| p.next()).is_err());
    }
    #[test]
    fn requests_are_read_with_care() {
        let q = |s: &str| Request::read(&mut BufReader::new(s.as_bytes()));
        let r = q("GET /ab/v/3?type=a%20b&by=4 HTTP/1.1\r\nCookie: x=1; m=key\r\nRange: bytes=5-\r\nAccept-Language: id-ID\r\n\r\n").unwrap();
        assert_eq!((r.path.as_str(), r.arg("type").unwrap().as_str(), r.cookie.as_deref(), r.range, r.indonesian), ("/ab/v/3", "a b", Some("key"), Some((Some(5), None)), true));
        assert!(q("GET /").is_err());
        assert!(q("\r\n\r\n").is_err());
        assert!(q("GET / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n").is_err());
        assert!(q("GET / HTTP/1.1\r\nContent-Length: -1\r\n\r\n").is_err());
        assert!(q(&format!("GET /{} HTTP/1.1\r\n\r\n", "a".repeat(40_000))).is_err());
        assert_eq!(unescape("%e2%9d%a4+%zz%"), "❤ %zz%");
    }
    #[test]
    fn text_from_guests_is_harmless() {
        assert_eq!(esc("<img src=x onerror='a'>&\""), "&lt;img src=x onerror=&#39;a&#39;&gt;&amp;&quot;");
        assert_eq!(clean("  a\nb\u{202E}c\0 ", 40), "a bc");
        assert!(EMOJI.iter().all(|e| is_emoji(e)));
        assert!(is_emoji("👨‍👩‍👧‍👦") && is_emoji("🇮🇩"));
        for bad in ["", "a", "<b>", "❤️x", "\u{200D}", "1"] {
            assert!(!is_emoji(bad), "{bad:?}");
        }
        assert!(sniff(b"<html><script>").is_none());
        assert!(sniff(b"\0\0\0\x18ftypheic____").is_some_and(|x| x.1 == "heic"));
        assert!(!safe_mime("image/svg+xml") && !safe_mime("text/html") && !safe_mime("image/a\r\nX: y"));
    }
    #[test]
    fn places_are_taken_out_and_nothing_else() {
        // IFD0 with one entry that points to a GPS list with one long value.
        let mut t = b"junkMM\0*\0\0\0\x08".to_vec();
        t.extend([0, 1, 0x88, 0x25, 0, 4, 0, 0, 0, 1, 0, 0, 0, 26, 0, 0, 0, 0]);
        t.extend([0, 1, 0, 2, 0, 5, 0, 0, 0, 3, 0, 0, 0, 44, 0, 0, 0, 0]);
        t.extend([7u8; 24]);
        t.extend(b"keep GPSLatitude=\"6,12.5S\" keep");
        let mut o = t.clone();
        for (p, v) in photo_places(&t) {
            o[p as usize..p as usize + v.len()].copy_from_slice(&v);
        }
        assert_eq!(o[4 + 44..4 + 68], [0; 24]);
        assert_eq!(o[4 + 26..4 + 40], [0; 14]);
        assert!(o.ends_with(b"keep GPSLatitude=\"0,00.0S\" keep"));
        assert_eq!(o[..30], t[..30]);
        let m = b"mvhd-1.5 \xa9xyz\0\x12+37.4219-122.0840/ meta";
        let f = film_places(m);
        assert_eq!(f, vec![(15, b"+00.0000-000.0000".to_vec())]);
        // Damaged files must not cause a panic.
        for n in 0..t.len() {
            photo_places(&t[..n]);
        }
    }
}
