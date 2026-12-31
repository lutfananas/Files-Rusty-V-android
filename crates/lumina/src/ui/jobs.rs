//! Background work: loading the library, recognising photos, saving edits.
use super::*;
use crate::edit;
use crate::hdr::Map;
use crate::photo::Photo;
use crate::library::{Edit, Facts, Library};
use crate::meta::{self, Meta};
use crate::ml;
use crate::platform::Media;
use std::path::Path;

pub enum Done {
    Media(Vec<Media>, Vec<Media>),
    Facts(u64, Option<Facts>),
    Dates(Vec<(u64, i64)>),
    Meta(u64, Meta),
    /// The last: a Live Photo that no longer moves.
    Saved(Result<(u64, Edit, bool), String>),
    /// The same for a video.
    Film(Result<(u64, Edit), String>),
    Say(String),
    Tune(u32, Option<crate::platform::Track>),
    Songs(Option<Vec<crate::platform::Song>>),
    /// A slideshow was written to a file.
    Filmed(Result<(), String>),
    /// Something new is in the library.
    Made(String),
    /// One of the small pictures under a video in the editor.
    Strip(u64, usize, Option<Arc<Tex>>),
    /// Copies made, as (source, copy), and what went wrong if it did.
    Copied(Vec<(u64, u64)>, Option<String>),
    Source(u64, Option<editor::Loaded>),
    Healed(u64, Photo, crate::edit::PixelOp),
    Lift(u64, Option<Arc<Tex>>),
    Read(u64, Vec<ml::text::Line>),
    /// The video of a Live Photo and its length.
    Motion(u64, Option<(std::path::PathBuf, u32)>),
    Scene(u64, Option<(Arc<PhotoTex>, f32)>),
    /// How close things are in a photo with these changes to its pixels.
    Near(u64, Vec<edit::PixelOp>, Option<ml::depth::Near>),
}

/// Walks through photos that have not been looked at yet, a couple at a time.
pub struct Indexer {
    queue: Vec<u64>,
    running: usize,
    people: ml::People,
    since_save: usize,
    last_bump: f64,
    fresh: bool,
}
impl Indexer {
    pub fn new(lib: &Library) -> Self {
        Indexer { queue: vec![], running: 0, people: ml::People::from_faces(lib.index.seen.values().flat_map(|f| &f.faces)), since_save: 0, last_bump: 0.0, fresh: false }
    }
    pub fn left(&self) -> usize {
        self.queue.len() + self.running
    }
    pub fn touched(&mut self) {
        self.since_save += 1;
    }
    pub fn save(&mut self, lib: &Library, dir: &Path) {
        if self.since_save > 0 {
            self.since_save = 0;
            if let Err(e) = library::store(dir, "index.json", &lib.index) {
                log::error!("saving index: {e}");
            }
        }
    }
}

const EXIF_BYTES: usize = 256 << 10;

impl App {
    pub fn reload(&mut self) {
        if self.access == Access::None {
            return;
        }
        if self.loading {
            self.reload_again = true;
            return;
        }
        self.loading = true;
        let (plat, tx, wake) = (self.ui.plat.clone(), self.done.sender(), self.ui.wake.clone());
        self.ui.pool.urgent(u64::MAX, move || {
            let _ = tx.send(Done::Media(plat.media(false), plat.media(true)));
            wake();
        });
    }
    /// Runs `f` on a worker and hands its result to `poll`.
    pub fn job(&self, urgent: bool, f: impl FnOnce() -> Done + Send + 'static) {
        let (tx, wake) = (self.done.sender(), self.ui.wake.clone());
        let run = move || {
            let _ = tx.send(f());
            wake();
        };
        if urgent { self.ui.pool.urgent(u64::MAX, run) } else { self.ui.pool.slow(run) }
    }

    pub fn poll(&mut self) {
        while let Some(d) = self.done.next() {
            match d {
                Done::Media(all, trash) => self.loaded(all, trash),
                Done::Facts(id, f) => {
                    self.indexer.running -= 1;
                    if let Some(mut f) = f {
                        f.faces.iter_mut().filter(|x| x.person == 0).for_each(|x| self.indexer.people.assign(x));
                        self.lib.index.seen.insert(id, f);
                        self.indexer.since_save += 1;
                        self.indexer.fresh = true;
                    }
                    if self.indexer.since_save > 60 {
                        self.indexer.save(&self.lib, &self.ui.plat.data_dir());
                    }
                }
                Done::Dates(v) => {
                    let found = v.iter().any(|d| d.1 != 0);
                    self.lib.index.dates.extend(v);
                    self.indexer.since_save += 1;
                    if found {
                        let (all, trash) = (self.lib.all.clone(), self.lib.trash.clone());
                        self.arrange(all, trash);
                    }
                }
                Done::Meta(id, m) => {
                    self.metas.insert(id, m);
                }
                Done::Saved(_) | Done::Film(_) => {
                    let (r, stopped) = match d {
                        Done::Film(r) => (r.map(|r| (r.0, r.1, false)), self.end_film()),
                        Done::Saved(r) => {
                            self.saving = self.saving.saturating_sub(1);
                            (r, false)
                        }
                        _ => unreachable!(),
                    };
                    match r {
                        Ok((id, e, lost)) => {
                            // Hiding, favourites, captions, ratings and albums follow the edited copy.
                            let from = e.original;
                            let old: Vec<Media> = self.lib.user.edits.iter().filter(|(k, x)| x.original == from && **k != id).filter_map(|(k, _)| self.lib.by_id.get(k).map(|&i| self.lib.all[i].clone())).collect();
                            let src = old.last().map_or(from, |m| m.id);
                            self.lib.hand_over(src, id);
                            self.swap_shared(src, id);
                            self.lib.user.edits.insert(id, e);
                            if let Some(v) = &mut self.viewer {
                                v.replace(src, id);
                            }
                            // The new version takes the place of the one before it.
                            if !old.is_empty() {
                                self.ui.plat.delete(&old);
                            }
                            self.changed();
                            self.save_user();
                            self.reload();
                            self.say(if lost { tr("Saved without motion", "Tersimpan tanpa gerak") } else { tr("Saved", "Tersimpan") });
                            self.ui.haptic(Haptic::Success);
                        }
                        Err(_) if stopped => {}
                        Err(e) => {
                            log::error!("save: {e}");
                            self.say(format!("{}: {e}", tr("Could not save", "Gagal menyimpan")));
                        }
                    }
                }
                Done::Say(s) => self.say(s),
                Done::Tune(n, t) => self.tuned(n, t),
                Done::Songs(s) => self.found_songs(s),
                Done::Filmed(r) => {
                    let stopped = self.end_film();
                    match r {
                        Ok(()) => {
                            self.reload();
                            self.say(tr("Slideshow saved as a video", "Salindia disimpan sebagai video"));
                            self.ui.haptic(Haptic::Success);
                        }
                        Err(_) if stopped => {}
                        Err(e) => {
                            log::error!("saving a video: {e}");
                            self.say(format!("{}: {e}", tr("Could not save", "Gagal menyimpan")));
                        }
                    }
                }
                Done::Made(s) => {
                    self.reload();
                    self.say(s);
                    self.ui.haptic(Haptic::Success);
                }
                Done::Strip(id, i, t) => {
                    if let Some(e) = &mut self.editor {
                        e.strip(id, i, t);
                    }
                }
                Done::Copied(v, e) => {
                    // The copy of a hidden photo is hidden too.
                    let hidden = &mut self.lib.user.hidden;
                    hidden.extend(v.iter().filter(|c| hidden.contains(&c.0)).map(|c| c.1).collect::<Vec<_>>());
                    self.save_user();
                    self.reload();
                    if let Some(e) = e {
                        self.say(format!("{}: {e}", tr("Could not duplicate", "Gagal menduplikat")));
                    }
                }
                Done::Source(id, l) => {
                    if let Some(mut e) = self.editor.take() {
                        e.loaded(self, id, l);
                        self.editor = Some(e);
                    }
                }
                Done::Healed(id, img, op) => {
                    if let Some(mut e) = self.editor.take() {
                        e.healed(self, id, img, op);
                        self.editor = Some(e);
                    }
                }
                Done::Scene(id, t) => {
                    if let Some(mut v) = self.viewer.take() {
                        v.deepened(self, id, t);
                        self.viewer = Some(v);
                    }
                }
                Done::Near(id, ops, n) => {
                    if let Some(mut e) = self.editor.take() {
                        e.measured(self, id, ops, n);
                        self.editor = Some(e);
                    }
                }
                Done::Read(id, v) => {
                    self.reads.insert(id, Some(std::rc::Rc::new(v)));
                }
                Done::Motion(id, f) => {
                    let plat = self.ui.plat.clone();
                    match (f, &mut self.viewer) {
                        (Some((f, ms)), Some(v)) => v.moved(&plat, id, &f, ms),
                        (None, _) => {
                            self.end_film();
                            self.say(tr("The video of this Live Photo cannot be read", "Video Live Photo ini tidak bisa dibaca"));
                        }
                        _ => {}
                    }
                }
                Done::Lift(id, t) => {
                    if let Some(mut v) = self.viewer.take() {
                        v.lifted(self, id, t);
                        self.viewer = Some(v);
                    }
                }
            }
        }
        let now = self.ui.time;
        if self.indexer.fresh && now - self.indexer.last_bump > 4.0 {
            self.indexer.fresh = false;
            self.indexer.last_bump = now;
            self.ver += 1;
        }
        self.sync_shared();
        self.index_more();
        if self.dirty_user.is_some_and(|t| now - t > 0.8) {
            self.save_user();
        }
        self.poll_text();
    }

    fn loaded(&mut self, all: Vec<Media>, trash: Vec<Media>) {
        self.loading = false;
        self.lib.now = self.ui.plat.now();
        let same = self.loaded && self.lib.all.len() == all.len() && self.lib.trash.len() == trash.len();
        let before: HashMap<u64, (i64, u64)> = if same { self.lib.all.iter().map(|m| (m.id, (m.added, m.size))).collect() } else { HashMap::new() };
        let unchanged = same && all.iter().all(|m| before.get(&m.id) == Some(&(m.added, m.size)));
        if !unchanged {
            self.arrange(all, trash);
            self.find_dates();
            let seen = &self.lib.index.seen;
            // Newest first: those are the ones people look for.
            self.indexer.queue = self.lib.all.iter().filter(|m| !m.video && seen.get(&m.id).is_none_or(|f| f.v < Facts::NOW)).map(|m| m.id).collect();
            if let Some(v) = &mut self.viewer {
                v.prune(&self.lib);
            }
            if let Some(s) = &mut self.sel {
                s.retain(|i| self.lib.by_id.contains_key(i));
            }
        }
        self.loaded = true;
        self.refresh_shared();
        if std::mem::take(&mut self.reload_again) {
            self.reload();
        }
    }

    fn arrange(&mut self, mut all: Vec<Media>, mut trash: Vec<Media>) {
        for m in all.iter_mut().chain(&mut trash).filter(|m| m.undated) {
            if let Some(t) = self.lib.index.dates.get(&m.id).filter(|t| **t != 0) {
                m.taken = t - self.lib.offset;
            }
        }
        self.lib.set_media(all, trash);
        self.ver += 1;
    }
    /// Copied and restored photos often have a date only inside the file.
    fn find_dates(&mut self) {
        let dates = &self.lib.index.dates;
        let v: Vec<Media> = self.lib.all.iter().filter(|m| m.undated && !m.video && !dates.contains_key(&m.id)).cloned().collect();
        if !v.is_empty() {
            let plat = self.ui.plat.clone();
            self.job(false, move || Done::Dates(v.iter().map(|m| (m.id, plat.head(m, EXIF_BYTES).and_then(|h| meta::read(&h).taken).unwrap_or(0))).collect()));
        }
    }

    fn index_more(&mut self) {
        let editing = self.editor.is_some() || self.show.is_some();
        while !self.lib.user.no_index && !editing && self.indexer.running < 2 {
            let Some(id) = self.indexer.queue.pop() else { return };
            let Some(m) = self.lib.get(id).cloned() else { continue };
            self.indexer.running += 1;
            let old = self.lib.index.seen.get(&id).cloned();
            let plat = self.ui.plat.clone();
            let look = move || {
                let Some(img) = plat.decode(&m, 1600) else { return Done::Facts(id, Some(Facts { v: Facts::NOW, ..Default::default() })) };
                let mut f = match old {
                    Some(mut f) => {
                        ml::reread(&mut f, &img);
                        f
                    }
                    None => ml::analyse(&img),
                };
                let read = plat.head(&m, EXIF_BYTES).map(|h| meta::read(&h)).unwrap_or_default();
                f.live = read.motion.is_some();
                if let Some(g) = read.geo {
                    f.geo = Some(g);
                    f.place = ml::place(g.0, g.1).unwrap_or_default();
                }
                Done::Facts(id, Some(f))
            };
            self.job(false, move || crate::work::quietly(look));
        }
    }

    pub fn meta(&mut self, id: u64) -> Option<Meta> {
        if let Some(m) = self.metas.get(&id) {
            return Some(m.clone());
        }
        let m = self.lib.get(id)?.clone();
        self.metas.insert(id, Meta::default());
        let plat = self.ui.plat.clone();
        self.job(true, move || Done::Meta(id, plat.head(&m, EXIF_BYTES).map(|h| meta::read(&h)).unwrap_or_default()));
        None
    }

    /// Develops a recipe at full resolution into a new file next to the original.
    pub fn export(&mut self, m: Media, recipe: Recipe) {
        // Editing an edited photo starts from its original again.
        let original = self.lib.user.edits.get(&m.id).map_or(m.id, |e| e.original);
        let Some(src) = self.lib.get(original).cloned() else {
            return self.say(tr("The original is missing", "Foto aslinya tidak ada"));
        };
        if src.video {
            return self.export_video(src, recipe);
        }
        self.saving += 1;
        self.say(tr("Saving…", "Menyimpan…"));
        let (plat, dev) = (self.ui.plat.clone(), self.ui.gpu.dev.clone());
        self.job(true, move || {
            let run = || -> anyhow::Result<(u64, Edit, bool)> {
                use anyhow::Context;
                let img = crate::photo::open(&plat, &src, dev.max_dim).context(tr("cannot read the photo", "foto tidak bisa dibaca"))?;
                let size = (img.w, img.h);
                let (out, map) = render(&dev, img, &recipe)?;
                let head = plat.head(&src, EXIF_BYTES).unwrap_or_default();
                let exif = meta::exif_for_copy(&head);
                // A Live Photo keeps moving, if its video can show the same changes.
                let film = match meta::motion(&head) {
                    Some(_) if recipe.ops.is_empty() => moving(&plat, &dev, &src, size, &recipe).inspect_err(|e| log::error!("live photo: {e:#}")).ok(),
                    _ => None,
                };
                let lost = meta::motion(&head).is_some() && film.is_none();
                let data = crate::hdr::file(&out, exif.as_deref(), map.as_ref(), film.as_deref().map(|f| (f, meta::moment(&head))), 95)?;
                let stem = src.name.rsplit_once('.').map_or(src.name.as_str(), |s| s.0).trim_end_matches("_edit");
                let id = plat.save_jpeg(&data, &format!("{stem}_edit.jpg"), src.taken)?;
                Ok((id, Edit { original: src.id, recipe }, lost))
            };
            Done::Saved(run().map_err(|e| format!("{e:#}")))
        });
    }
    /// Shows the progress of a video being written. One at a time: they keep the phone busy.
    pub fn begin_film(&mut self) -> Option<Arc<crate::movie::Progress>> {
        if self.film.as_ref().is_some_and(|f| f.1.to > 0.0) {
            self.say(tr("Another video is still being saved", "Video lain masih disimpan"));
            return None;
        }
        let p = Arc::new(crate::movie::Progress::default());
        let mut x = Spring::new(0.0, 0.4, 0.8);
        x.to = 1.0;
        self.film = Some((p.clone(), x));
        self.film_wide = (self.ui.time, Spring::new(1.0, 0.42, 0.82));
        self.ui.plat.keep_awake(true);
        Some(p)
    }
    /// True when the owner had it stopped.
    pub fn end_film(&mut self) -> bool {
        let Some((p, x)) = self.film.as_mut().filter(|f| f.1.to > 0.0) else { return false };
        x.to = 0.0;
        self.ui.plat.keep_awake(false);
        p.stop.load(std::sync::atomic::Ordering::Relaxed)
    }
    fn export_video(&mut self, src: Media, recipe: Recipe) {
        let Some(p) = self.begin_film() else { return };
        let (plat, dev) = (self.ui.plat.clone(), self.ui.gpu.dev.clone());
        self.job(true, move || {
            let stem = src.name.rsplit_once('.').map_or(src.name.as_str(), |s| s.0).trim_end_matches("_edit");
            let r = crate::movie::edit_video(&plat, &dev, &src, &recipe, &format!("{stem}_edit.mp4"), &p);
            Done::Film(r.map(|id| (id, Edit { original: src.id, recipe })).map_err(|e| format!("{e:#}")))
        });
    }
    /// The picture at `ms` of a video becomes a photo, developed like the video if asked.
    pub fn save_frame(&mut self, m: Media, ms: u32, recipe: Option<Recipe>) {
        self.say(tr("Saving…", "Menyimpan…"));
        let (plat, dev) = (self.ui.plat.clone(), self.ui.gpu.dev.clone());
        self.job(true, move || {
            let run = || -> anyhow::Result<()> {
                use anyhow::Context;
                let mut img = plat.still(&m, ms, dev.max_dim, true).context(tr("cannot read the video", "video tidak bisa dibaca"))?;
                if let Some(r) = recipe {
                    img = render(&dev, img.into(), &Recipe { blur: 0.0, ops: vec![], ..r })?.0;
                }
                let stem = m.name.rsplit_once('.').map_or(m.name.as_str(), |s| s.0);
                plat.save_jpeg(&meta::jpeg(&img, 95, None)?, &format!("{stem}_frame.jpg"), m.taken + ms as i64)?;
                Ok(())
            };
            match run() {
                Ok(()) => Done::Made(tr("Frame saved as a photo", "Frame disimpan sebagai foto").into()),
                Err(e) => Done::Say(format!("{e:#}")),
            }
        });
    }
    pub fn duplicate(&mut self, items: Vec<Media>) {
        let plat = self.ui.plat.clone();
        self.job(true, move || {
            let mut made = vec![];
            for m in items.iter().filter(|m| !m.video) {
                let r = match plat.head(m, usize::MAX) {
                    Some(d) if m.mime == "image/jpeg" => plat.save_jpeg(&d, &m.name, m.taken),
                    _ => plat.decode(m, 8192).ok_or_else(|| anyhow::anyhow!("unreadable")).and_then(|i| plat.save_jpeg(&meta::jpeg(&i, 95, None)?, &m.name, m.taken)),
                };
                match r {
                    Ok(id) => made.push((m.id, id)),
                    Err(e) => return Done::Copied(made, Some(e.to_string())),
                }
            }
            Done::Copied(made, None)
        });
    }
}

/// The whole recipe applied to a full-size picture.
pub fn render(dev: &Device, photo: Photo, recipe: &Recipe) -> anyhow::Result<(Image, Option<Map>)> {
    let photo = photo.run_ops(&recipe.ops).fit_within(dev.max_dim);
    let lut = dev.lut(&recipe.look().bake(recipe.tone, recipe.color));
    let (sw, sh) = (photo.w as f32, photo.h as f32);
    let (w, h) = recipe.output(photo.w, photo.h);
    let mut t = dev.photo_full(&photo, &lut);
    let mut p = recipe.params(sw, sh);
    if recipe.blur > 0.0 {
        let n = ml::depth::near(&photo.plain())?;
        t = dev.with_near(&t, n.w, n.h, &n.v);
        if p.lens[1] < 0.0 {
            p.lens[1] = n.pivot;
        }
    } else {
        drop(photo);
    }
    let mut out = dev.develop(&t, &p, w, h)?;
    let mut map = None;
    if t.has_light() {
        let k = if w.max(h) > 4096 { 4 } else { 2 };
        let img = dev.develop(&t, &PhotoParams { map: 1.0, grain: 0.0, ..p }, w.div_ceil(k), h.div_ceil(k))?;
        // Not worth a map when nothing is left above white.
        if img.px.chunks_exact(4).any(|p| p[0] > 8) {
            map = Some(Map { img, stops: t.stops() });
        }
    }
    if !recipe.marks.is_empty() {
        let before = map.as_ref().map(|m| out.resized(m.img.w, m.img.h));
        let inv = edit::invert(&recipe.crop.matrix(sw, sh));
        let (tw, _) = recipe.crop.turned(sw, sh);
        let crop_w = recipe.crop.w * tw / sw;
        edit::draw_marks(&mut out, &recipe.marks, crop_w, |x, y| edit::apply(&inv, x, y));
        if let (Some(m), Some(b)) = (&mut map, before) {
            // Ink does not glow.
            let after = out.resized(m.img.w, m.img.h);
            for ((p, a), b) in m.img.px.chunks_exact_mut(4).zip(after.px.chunks_exact(4)).zip(b.px.chunks_exact(4)) {
                if a != b {
                    p[..3].fill(0);
                }
            }
        }
    }
    Ok((out, map))
}
/// The video of a Live Photo with the changes made to its picture.
fn moving(plat: &Arc<dyn Platform>, dev: &Device, src: &Media, size: (u32, u32), recipe: &Recipe) -> anyhow::Result<Vec<u8>> {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // Not the names of the videos being played, which come and go.
    let (from, to) = (plat.data_dir().join(format!("motion_{n}.mp4")), plat.data_dir().join(format!("motion_{n}_edit.mp4")));
    let run = || {
        let dur = crate::movie::copy_out(plat, src, &from)?;
        crate::movie::edit_motion(plat, dev, &from, dur, &to, size, recipe, src.taken)?;
        Ok(std::fs::read(&to)?)
    };
    let r = run();
    for f in [&from, &to] {
        let _ = std::fs::remove_file(f);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::{Adj, Stroke};
    use crate::gfx::{self, Renderer, half, unhalf};
    use crate::hdr::Gain;

    /// Left half dim grey, right half white that is four times as bright in truth.
    fn sunny(deep: bool) -> Photo {
        let (w, h) = (256u32, 128u32);
        let px = (0..w * h).flat_map(|i| { let v = if i % w < w / 2 { 100 } else { 250 }; [v, v, v, if deep { 0 } else { 255 }] }).collect();
        let gain = Gain { w: 64, h: 32, px: (0..64 * 32).map(|i| [if i % 64 < 32 { 0 } else { half(2.0) }; 4]).collect(), off: [1.0 / 64.0; 2], cap: [0.0, 2.0] };
        Photo { img: Image { w, h, px }, deep, gain: Some(gain) }
    }
    fn at(i: &Image, x: f32, y: f32) -> i32 {
        i.px[(((y * i.h as f32) as u32 * i.w + (x * i.w as f32) as u32) * 4) as usize] as i32
    }
    fn lin(v: f32) -> f32 {
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    }
    #[test]
    fn edits_keep_the_light_above_white() {
        let Ok(gpu) = Renderer::new(&gfx::instance(), None) else { return eprintln!("no GPU here") };
        let dev = &gpu.dev;
        for deep in [false, true] {
            let (out, map) = render(dev, sunny(deep), &Recipe::default()).unwrap();
            let map = map.expect("the light is gone");
            assert!((at(&out, 0.25, 0.5) - 100).abs() < 3 && (at(&out, 0.75, 0.5) - 250).abs() < 3);
            assert_eq!((map.img.w, map.img.h, map.stops), (128, 64, 2.0));
            assert!(at(&map.img, 0.25, 0.5) < 4 && at(&map.img, 0.75, 0.5) > 245, "{} {}", at(&map.img, 0.25, 0.5), at(&map.img, 0.75, 0.5));
        }
        // Darker: what the picture could not hold comes back, and the truth stays the truth.
        let mut r = Recipe::default();
        r.adj[Adj::Exposure as usize] = -1.0;
        let (out, map) = render(dev, sunny(false), &r).unwrap();
        let map = map.unwrap();
        let mut dull = sunny(false);
        dull.gain = None;
        let (plain, none) = render(dev, dull, &r).unwrap();
        assert!(none.is_none());
        assert!(at(&out, 0.75, 0.5) > at(&plain, 0.75, 0.5) + 25, "nothing came back");
        assert!((at(&out, 0.25, 0.5) - at(&plain, 0.25, 0.5)).abs() < 3);
        let seen = (lin(at(&out, 0.75, 0.5) as f32 / 255.0) + 1.0 / 64.0) * (at(&map.img, 0.75, 0.5) as f32 / 255.0 * 2.0).exp2();
        let truth = lin(250.0 / 255.0) * 4.0 * (-1.6f32).exp2();
        assert!((seen / truth - 1.0).abs() < 0.08, "{seen} instead of {truth}");
        // The map follows the frame, and ink does not glow.
        let mut r = Recipe::default();
        (r.crop.cx, r.crop.w, r.crop.h) = (0.75, 0.5, 0.5);
        r.marks = vec![Stroke { tool: 0, color: [1.0, 0.0, 0.0, 1.0], width: 0.05, pts: vec![[0.75, 0.0], [0.75, 1.0]] }];
        let (_, map) = render(dev, sunny(false), &r).unwrap();
        let map = map.unwrap();
        assert!(at(&map.img, 0.1, 0.5) > 245 && at(&map.img, 0.9, 0.5) > 245);
        assert_eq!(at(&map.img, 0.5, 0.5), 0);
    }
    #[test]
    fn wide_screens_get_more_than_white() {
        let Ok(mut gpu) = Renderer::new(&gfx::instance(), None) else { return eprintln!("no GPU here") };
        let t0 = std::time::Instant::now();
        while !gpu.widen() {
            assert!(t0.elapsed().as_secs() < 60);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let dev = gpu.dev.clone();
        let p = sunny(false);
        let lit = dev.lit(dev.upload(&p.img), p.gain.as_ref().unwrap());
        let out = dev.texture(256, 128, gfx::WIDE, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let view = out.create_view(&Default::default());
        let mut cv = Canvas::new(&[]);
        let mut draw = |room: f32| {
            cv.begin(256, 128, 1.0);
            cv.photo(&lit, rect(0.0, 0.0, 256.0, 128.0), 0.0, &PhotoParams { room, ..Default::default() });
            // White of the interface stays white.
            cv.fill(rect(192.0, 0.0, 64.0, 128.0), Color::WHITE);
            gpu.render(&mut cv, 256, 128, Color::BLACK, [0.0, 0.0, 1.0], Some((&view, gfx::WIDE)));
            let b = dev.read_raw(&out, 8).unwrap();
            let v = |x: usize| unhalf(u16::from_le_bytes([b[(64 * 256 + x) * 8], b[(64 * 256 + x) * 8 + 1]]));
            (v(60), v(160), v(220))
        };
        let (dim, sun, ui) = draw(4.0);
        assert!((dim - 100.0 / 255.0).abs() < 0.01 && (ui - 1.0).abs() < 0.01, "{dim} {ui}");
        assert!((lin(sun) / (lin(250.0 / 255.0) * 4.0) - 1.0).abs() < 0.05, "{} times white", lin(sun));
        // Half the room, half the way; no room, the ordinary picture.
        let half_way = lin(draw(2.0).1);
        assert!(half_way > 1.7 && half_way < 2.2, "{half_way}");
        assert!((draw(1.0).1 - 250.0 / 255.0).abs() < 0.01);
    }
}
