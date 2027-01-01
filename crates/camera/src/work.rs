//! Finishing and saving pictures while the camera goes on.
use crate::finish::Look;
use crate::rig::{Shot, Store};
use crate::series;
use crate::sphere::Sphere;
use crate::still::{self, Cut, Pano};
use anyhow::{Context, Result};
use lumina::edit::Recipe;
use lumina::gfx::{Device, Image};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

pub enum Job {
    Shot { shot: Shot, with: With, recipe: Recipe, cut: Cut, night: bool, look: Look, keep: bool },
    Pano(Arc<Mutex<Pano>>, Recipe),
    Sphere(Arc<Mutex<Sphere>>),
}
/// The part of a photo in "Add Me".
pub enum With {
    Alone,
    First,
    Second(Arc<Image>),
}
pub enum Done {
    /// A small copy, and where it is.
    Saved(Image, String),
    /// The first photo of "Add Me", which is saved as well.
    First(Arc<Image>),
    /// Whether the second fitted.
    Both(bool),
    Failed(String),
}
pub struct Worker {
    to: Sender<Job>,
    from: Receiver<Done>,
}
/// The threads that do the sums, behind those that draw and those the camera needs.
fn crew<R: Send>(f: impl FnOnce() -> R + Send) -> R {
    static CREW: std::sync::OnceLock<Option<rayon::ThreadPool>> = std::sync::OnceLock::new();
    match CREW.get_or_init(|| rayon::ThreadPoolBuilder::new().start_handler(|_| lumina::work::nice(5)).build().ok()) {
        Some(c) => c.install(f),
        None => f(),
    }
}
impl Worker {
    pub fn new(dev: Device, store: Arc<dyn Store>) -> Self {
        let (to, jobs) = channel::<Job>();
        let (tx, from) = channel();
        std::thread::spawn(move || {
            for j in jobs {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&dev, &*store, j, &tx))).unwrap_or_else(|_| Err(anyhow::anyhow!("the picture could not be finished")));
                let d = r.map(|(i, u)| Done::Saved(i, u)).unwrap_or_else(|e| {
                    log::error!("saving: {e:#}");
                    Done::Failed(format!("{}: {e}", lumina::util::tr("Not saved", "Tidak tersimpan")))
                });
                if tx.send(d).is_err() {
                    break;
                }
                store.wake();
            }
        });
        Worker { to, from }
    }
    pub fn give(&self, j: Job) {
        let _ = self.to.send(j);
    }
    pub fn done(&self) -> Vec<Done> {
        self.from.try_iter().collect()
    }
}
fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}
/// "IMG_20261230_171502_123": the way phones name pictures. Takes local time.
pub fn name(ms: i64) -> String {
    let d = lumina::util::date(ms, 0);
    let s = ms.div_euclid(1000).rem_euclid(86_400);
    format!("IMG_{:04}{:02}{:02}_{:02}{:02}{:02}_{:03}", d.y, d.m, d.d, s / 3600, s / 60 % 60, s % 60, ms.rem_euclid(1000))
}
/// Pictures as they should look on the screen, upright.
fn upright(d: &[u8]) -> Result<Image> {
    Ok(lumina::hdr::turned(lumina::meta::unjpeg(d)?, lumina::meta::orientation(d)))
}
fn run(dev: &Device, store: &dyn Store, j: Job, tx: &Sender<Done>) -> Result<(Image, String)> {
    let (small, uri) = make(dev, store, j, tx)?;
    remember(store, &small, &uri);
    Ok((small, uri))
}
/// The button in the corner shows it again when the app is opened next time.
pub fn remember(store: &dyn Store, small: &Image, uri: &str) {
    if let Ok(j) = lumina::meta::jpeg(small, 88, None) {
        store.keep("last.jpg", &j);
        store.keep("last", uri.as_bytes());
    }
}
pub fn last(store: &dyn Store) -> Option<(Image, String)> {
    let i = lumina::meta::unjpeg(&store.load("last.jpg")?).ok()?;
    Some((i, String::from_utf8(store.load("last")?).ok()?))
}
fn make(dev: &Device, store: &dyn Store, j: Job, tx: &Sender<Done>) -> Result<(Image, String)> {
    match j {
        Job::Shot { mut shot, with, recipe, cut, night, look, keep } => {
            let name = name(shot.taken + store.offset() * 1000);
            let small = |i: &Image| i.fit_within(256);
            let alone = matches!(with, With::Alone);
            let both = |img: Image| -> Image {
                match with {
                    With::Alone => img,
                    With::First => {
                        let _ = tx.send(Done::First(Arc::new(Image { w: img.w, h: img.h, px: img.px.clone() })));
                        img
                    }
                    With::Second(first) => {
                        let all = crew(|| crate::both::join(&first, &img));
                        let _ = tx.send(Done::Both(all.is_some()));
                        all.unwrap_or(img)
                    }
                }
            };
            if let Some(series::Done { img, zoom, raw, notes, map }) = shot.raws.take().and_then(|r| crew(|| series::finish(r, &look, keep))) {
                if let Some(r) = raw {
                    store.save(&r, &format!("{name}.dng"), "image/x-adobe-dng", shot.taken)?;
                }
                // These went into the raw picture already.
                let mut recipe = recipe;
                recipe.adj = Recipe::default().adj;
                let cut = Cut { zoom: cut.zoom * zoom, ..cut };
                let img = still::develop(dev, still::cut(img, cut), &recipe)?;
                let map = map.filter(|_| alone).map(|m| lumina::hdr::Map { img: still::cut(m.img, cut), ..m });
                let img = both(img);
                let exif = shot.jpegs.first().and_then(|j| lumina::meta::exif_for_copy(j)).unwrap_or(notes);
                let film = shot.film.as_ref().map(|(f, us)| (f.as_slice(), *us));
                let data = lumina::hdr::file(&img, Some(&exif), map.as_ref(), film, look.tune.quality)?;
                let uri = store.save(&data, &format!("{name}{}.jpg", if film.is_some() { ".MP" } else { "" }), "image/jpeg", shot.taken)?;
                return Ok((small(&img), uri));
            }
            let first = shot.jpegs.first().context("no picture arrived")?;
            if let Some(r) = &shot.raw {
                store.save(r, &format!("{name}.dng"), "image/x-adobe-dng", shot.taken)?;
            }
            // Nothing to do to it: the camera's own file is the best one.
            let mut one = upright(first)?;
            if one.w as f32 * one.h as f32 > 3e7 {
                let came = crate::whole::photo(&one);
                log::info!("every photosite: {}x{}, fine detail {:.2}, {came:?}", one.w, one.h, still::fine(&one));
                anyhow::ensure!(came.good(), "{}", lumina::util::tr("the camera sent an empty 50 MP picture", "kamera mengirim foto 50 MP yang kosong"));
            }
            let (w, h) = (one.w as f32, one.h as f32);
            let same = (w.min(h) / w.max(h) - cut.aspect.min(1.0 / cut.aspect)).abs() < 0.01;
            let calmed = !night && still::soothe(&mut one);
            if alone && !night && !calmed && same && recipe.plain_colors() && recipe.blur == 0.0 {
                let data = match &shot.film {
                    Some((f, us)) => lumina::hdr::attach(first, f, *us)?,
                    None => first.clone(),
                };
                let uri = store.save(&data, &format!("{name}{}.jpg", if shot.film.is_some() { ".MP" } else { "" }), "image/jpeg", shot.taken)?;
                return Ok((small(&one), uri));
            }
            let exif = lumina::meta::exif_for_copy(first);
            let mut img = if night {
                use rayon::prelude::*;
                let all: Vec<Image> = shot.jpegs.par_iter().filter_map(|j| upright(j).ok()).collect();
                let mut m = still::merge(all).context("no picture could be read")?;
                still::lift(&mut m, 3.2);
                m
            } else {
                one
            };
            img = still::cut(img, cut);
            img = both(still::develop(dev, img, &recipe)?);
            let film = shot.film.as_ref().map(|(f, us)| (f.as_slice(), *us));
            let data = lumina::hdr::file(&img, exif.as_deref(), None, film, look.tune.quality)?;
            let uri = store.save(&data, &format!("{name}{}.jpg", if film.is_some() { ".MP" } else { "" }), "image/jpeg", shot.taken)?;
            Ok((small(&img), uri))
        }
        Job::Sphere(s) => {
            // The last picture may still be on its way.
            let end = std::time::Instant::now();
            while Arc::strong_count(&s) > 1 && end.elapsed().as_secs() < 5 {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let s = std::mem::take(&mut *s.lock().unwrap());
            let (data, small) = crew(|| s.finish())?;
            let t = now();
            let uri = store.save(&data, &format!("{}.PHOTOSPHERE.jpg", name(t + store.offset() * 1000)), "image/jpeg", t)?;
            Ok((small, uri))
        }
        Job::Pano(p, r) => {
            let p = std::mem::take(&mut *p.lock().unwrap());
            let img = p.finish().context(lumina::util::tr("the sweep was too uneven", "gerakannya terlalu tidak rata"))?;
            let img = still::develop(dev, img, &r)?;
            let t = now();
            let uri = store.save(&lumina::meta::jpeg(&img, 95, None)?, &format!("{}.PANO.jpg", name(t + store.offset() * 1000)), "image/jpeg", t)?;
            Ok((img.fit_within(256), uri))
        }
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn names_sort_by_time() {
        assert_eq!(super::name(1_798_650_902_123), "IMG_20261230_171502_123");
    }
}
