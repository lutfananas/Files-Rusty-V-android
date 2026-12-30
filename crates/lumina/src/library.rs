//! The photo library: what the system reports, joined with what the user keeps in Lumina.
use crate::edit::Recipe;
use crate::platform::Media;
use crate::util::{self, DAY, date, tr};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::Path,
};

#[derive(Clone, Serialize, Deserialize, Default, Debug)]
pub struct Album {
    pub id: u32,
    pub name: String,
    pub items: Vec<u64>,
}

/// Everything the user decides. Small, written on every change.
#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct User {
    pub fav: BTreeSet<u64>,
    pub unfav: BTreeSet<u64>, // system favourites the user turned off here
    pub hidden: BTreeSet<u64>,
    pub rating: BTreeMap<u64, u8>,
    pub caption: BTreeMap<u64, String>,
    pub keywords: BTreeMap<u64, Vec<String>>,
    pub albums: Vec<Album>,
    pub edits: BTreeMap<u64, Edit>, // edited file -> its original and recipe
    pub people: BTreeMap<u32, String>,
    pub recent: Vec<String>,
    pub columns: usize,
    pub aspect: bool, // whole photos in the grid instead of squares
    pub collapsed: BTreeSet<String>,
    pub copied: Option<Recipe>,
    pub theme: u8, // 0 system, 1 light, 2 dark
    pub order: Vec<String>, // sections of Collections
    pub off: BTreeSet<String>,
    pub pinned: Vec<String>,
    pub no_index: bool,
    pub show: crate::ui::Choice,
    pub stars: bool, // ratings are shown
    pub loops: BTreeSet<u64>, // Live Photos that play over and over
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Edit {
    pub original: u64,
    pub recipe: Recipe,
}

/// What Lumina found out by looking at the pictures. Can always be rebuilt.
#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Index {
    pub seen: BTreeMap<u64, Facts>,
    /// Dates found inside files the system has no date for; 0 where there is none.
    pub dates: BTreeMap<u64, i64>,
}
#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Facts {
    pub labels: Vec<u16>,
    pub faces: Vec<Face>,
    pub hash: u64,
    pub sharp: f32,
    pub geo: Option<(f32, f32)>,
    pub place: String,
    pub doc: bool,
    /// What is written in it.
    pub text: String,
    /// A passport, an identity card, a driving licence.
    pub ident: bool,
    /// A Live Photo.
    pub live: bool,
    /// Which edition of the recognition made this.
    pub v: u8,
}
impl Facts {
    pub const NOW: u8 = 1;
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Face {
    pub r: [f32; 4],
    pub person: u32,
    pub v: Vec<i8>, // unit embedding x127
}

pub fn load<T: DeserializeOwned + Default>(dir: &Path, name: &str) -> T {
    let p = dir.join(name);
    match std::fs::read(&p) {
        Ok(b) => serde_json::from_slice(&b).unwrap_or_else(|e| {
            // Keep the damaged file: it may hold albums and captions.
            log::error!("{name}: {e}");
            let _ = std::fs::rename(&p, dir.join(format!("{name}.damaged")));
            T::default()
        }),
        Err(_) => T::default(),
    }
}
/// Atomic: a crash leaves the old or the new file, never half of one.
pub fn store<T: Serialize>(dir: &Path, name: &str, v: &T) -> std::io::Result<()> {
    let tmp = dir.join(format!("{name}.tmp"));
    std::fs::write(&tmp, serde_json::to_vec(v)?)?;
    std::fs::rename(tmp, dir.join(name))
}

/// A set of photos the interface can show.
#[derive(Clone, PartialEq, Debug)]
pub enum Source {
    All,
    Favorites,
    Album(u32),
    Folder(String),
    Videos,
    Screenshots,
    Selfies,
    Panoramas,
    Portraits,
    LongVideos,
    Animated,
    Live,
    Identity,
    Raw,
    Recent,
    CapturedByMe,
    Documents,
    Edited,
    Hidden,
    Trash,
    Rated(u8),
    Person(u32),
    Day(i64),
    Month(i32, u8),
    Moment(Moment),
    Imports,
    Search(String),
    Shared(u32, Part),
}
/// Which photos of a shared album: of one kind, of one person.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Part {
    pub video: Option<bool>,
    pub from: Option<u32>,
}
impl Source {
    /// Behind the device lock.
    pub fn private(&self) -> bool {
        matches!(self, Source::Hidden | Source::Trash)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Moment {
    pub title: String,
    pub sub: String,
    pub ids: Vec<u64>,
    pub cover: u64,
}

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Filter {
    pub fav: bool,
    pub edited: bool,
    pub photos: bool,
    pub videos: bool,
    pub shots: bool,
    pub stars: u8,
    pub by_added: bool,
}
impl Filter {
    pub fn active(&self) -> bool {
        Filter { by_added: false, ..*self } != Filter::default()
    }
}

#[derive(Default)]
pub struct Library {
    pub all: Vec<Media>, // oldest first
    pub trash: Vec<Media>,
    pub by_id: HashMap<u64, usize>,
    pub user: User,
    pub index: Index,
    pub offset: i64,
    pub now: i64,
    superseded: HashSet<u64>, // originals that have an edited version
    /// Shared albums: id, name, photos and who added them.
    pub shared: Vec<(u32, String, Vec<(u64, u32)>)>,
}

impl Library {
    pub fn set_media(&mut self, mut all: Vec<Media>, trash: Vec<Media>) {
        all.sort_by_key(|m| (m.taken, m.id));
        self.by_id = all.iter().enumerate().map(|(i, m)| (m.id, i)).collect();
        self.all = all;
        self.trash = trash;
        self.trash.sort_by_key(|m| (m.taken, m.id));
        // An original stays out of sight while its edited version lies beside it, in the library or in the trash.
        let bin: HashSet<u64> = self.trash.iter().map(|m| m.id).collect();
        let hides = |k: &u64, o: &u64| self.by_id.contains_key(k) || (bin.contains(k) && bin.contains(o));
        self.superseded = self.user.edits.iter().filter(|(k, e)| hides(k, &e.original)).map(|(_, e)| e.original).collect();
    }
    /// The items together with the originals behind edited ones: they are deleted and restored as one.
    pub fn with_originals(&self, items: &[Media]) -> Vec<Media> {
        let mut v = items.to_vec();
        for m in items {
            if let Some(o) = self.user.edits.get(&m.id).and_then(|e| self.get(e.original)) {
                let together = self.by_id.contains_key(&m.id) == self.by_id.contains_key(&o.id);
                if together && !v.iter().any(|x| x.id == o.id) {
                    v.push(o.clone());
                }
            }
        }
        v
    }
    /// Gives one version of a photo everything the user attached to the other: an edit takes it over
    /// from its original, and the original gets it back when the edit is reverted.
    pub fn hand_over(&mut self, from: u64, to: u64) {
        fn set(s: &mut BTreeSet<u64>, from: u64, to: u64) {
            if s.contains(&from) { s.insert(to) } else { s.remove(&to) };
        }
        fn map<T: Clone>(m: &mut BTreeMap<u64, T>, from: u64, to: u64) {
            match m.get(&from).cloned() {
                Some(v) => m.insert(to, v),
                None => m.remove(&to),
            };
        }
        let u = &mut self.user;
        set(&mut u.hidden, from, to);
        set(&mut u.fav, from, to);
        set(&mut u.unfav, from, to);
        set(&mut u.loops, from, to);
        map(&mut u.caption, from, to);
        map(&mut u.rating, from, to);
        map(&mut u.keywords, from, to);
        for a in &mut u.albums {
            match a.items.iter().position(|x| *x == from) {
                Some(i) if !a.items.contains(&to) => a.items.insert(i, to),
                Some(_) => {}
                None => a.items.retain(|x| *x != to),
            }
        }
    }
    pub fn get(&self, id: u64) -> Option<&Media> {
        self.by_id.get(&id).map(|&i| &self.all[i]).or_else(|| self.trash.iter().find(|m| m.id == id))
    }
    pub fn is_fav(&self, m: &Media) -> bool {
        self.user.fav.contains(&m.id) || (m.fav && !self.user.unfav.contains(&m.id))
    }
    pub fn set_fav(&mut self, id: u64, on: bool) {
        if on {
            self.user.fav.insert(id);
            self.user.unfav.remove(&id);
        } else {
            self.user.fav.remove(&id);
            self.user.unfav.insert(id);
        }
    }
    pub fn visible(&self, m: &Media) -> bool {
        !self.user.hidden.contains(&m.id) && !self.superseded.contains(&m.id)
    }
    fn shot(m: &Media) -> bool {
        let p = m.path.to_lowercase();
        p.contains("screenshot") || m.folder.to_lowercase().contains("screenshot") || m.name.to_lowercase().starts_with("screenshot")
    }
    fn camera(m: &Media) -> bool {
        let p = m.path.to_lowercase();
        (p.starts_with("dcim/") && !Self::shot(m)) || m.folder == "Camera"
    }
    fn matches(&self, s: &Source, m: &Media) -> bool {
        let facts = || self.index.seen.get(&m.id);
        match s {
            Source::All => true,
            Source::Favorites => self.is_fav(m),
            Source::Folder(f) => m.folder == *f,
            Source::Videos => m.video,
            Source::Screenshots => Self::shot(m),
            Source::Selfies => {
                let n = m.name.to_lowercase();
                n.contains("selfie") || n.contains("_front") || m.path.to_lowercase().contains("selfie")
            }
            Source::Panoramas => !m.video && m.w > 0 && (m.aspect() >= 2.3 || m.aspect() <= 0.36) && !Self::shot(m),
            Source::Portraits => m.name.to_lowercase().contains("portrait") || (Self::camera(m) && facts().is_some_and(|f| f.faces.len() == 1 && f.faces[0].r[3] > 0.3)),
            Source::LongVideos => m.video && m.dur >= 60_000,
            Source::Animated => m.mime == "image/gif" || m.mime == "image/webp",
            Source::Raw => crate::raw::known(&m.mime, &m.name),
            Source::CapturedByMe => Self::camera(m),
            Source::Live => facts().is_some_and(|f| f.live),
            Source::Identity => facts().is_some_and(|f| f.ident),
            Source::Documents => facts().is_some_and(|f| f.doc),
            Source::Edited => self.user.edits.contains_key(&m.id),
            Source::Rated(n) => self.user.rating.get(&m.id).is_some_and(|r| r >= n),
            Source::Person(p) => facts().is_some_and(|f| f.faces.iter().any(|x| x.person == *p)),
            Source::Day(d) => (m.taken + self.offset).div_euclid(DAY) == *d,
            Source::Month(y, mo) => { let d = date(m.taken, self.offset); d.y == *y && d.m == *mo }
            Source::Imports => !Self::camera(m) && !Self::shot(m),
            _ => false,
        }
    }

    /// Ids for a source, oldest first (as the grid shows them).
    pub fn list(&self, s: &Source, f: &Filter) -> Vec<u64> {
        let pass = |m: &&Media| {
            (!f.fav || self.is_fav(m))
                && (!f.edited || self.user.edits.contains_key(&m.id))
                && (!(f.photos || f.videos || f.shots) || (f.photos && !m.video && !Self::shot(m)) || (f.videos && m.video) || (f.shots && Self::shot(m)))
                && (f.stars == 0 || self.user.rating.get(&m.id).is_some_and(|r| *r >= f.stars))
        };
        let mut v: Vec<&Media> = match s {
            Source::Trash => return self.trash.iter().filter(|m| !self.superseded.contains(&m.id)).map(|m| m.id).collect(),
            Source::Hidden => self.all.iter().filter(|m| self.user.hidden.contains(&m.id)).collect(),
            Source::Album(id) => {
                let a = self.user.albums.iter().find(|a| a.id == *id);
                a.into_iter().flat_map(|a| &a.items).filter_map(|i| self.get(*i)).filter(|m| self.visible(m)).filter(pass).collect()
            }
            Source::Shared(id, p) => {
                let a = self.shared.iter().find(|a| a.0 == *id);
                return a.into_iter().flat_map(|a| &a.2).filter(|x| p.from.is_none_or(|f| x.1 == f)).filter_map(|x| self.get(x.0)).filter(|m| p.video.is_none_or(|v| m.video == v)).map(|m| m.id).collect();
            }
            Source::Moment(m) => m.ids.iter().filter_map(|i| self.get(*i)).filter(|m| self.visible(m)).filter(pass).collect(),
            Source::Recent => {
                let mut v: Vec<&Media> = self.all.iter().filter(|m| self.visible(m)).filter(pass).collect();
                v.sort_by_key(|m| m.added);
                v
            }
            Source::Search(q) => return self.search(q),
            _ => self.all.iter().filter(|m| self.visible(m) && self.matches(s, m)).filter(pass).collect(),
        };
        if f.by_added {
            v.sort_by_key(|m| m.added);
        }
        v.into_iter().map(|m| m.id).collect()
    }

    pub fn title(&self, s: &Source) -> String {
        match s {
            Source::All => tr("Library", "Perpustakaan").into(),
            Source::Favorites => tr("Favorites", "Favorit").into(),
            Source::Album(id) => self.user.albums.iter().find(|a| a.id == *id).map_or(String::new(), |a| a.name.clone()),
            Source::Folder(f) => f.clone(),
            Source::Videos => tr("Videos", "Video").into(),
            Source::Screenshots => tr("Screenshots", "Jepretan Layar").into(),
            Source::Selfies => tr("Selfies", "Selfie").into(),
            Source::Panoramas => tr("Panoramas", "Panorama").into(),
            Source::Portraits => tr("Portrait", "Potret").into(),
            Source::LongVideos => tr("Long Videos", "Video Panjang").into(),
            Source::Animated => tr("Animated", "Animasi").into(),
            Source::Raw => "RAW".into(),
            Source::Recent => tr("Recently Saved", "Baru Disimpan").into(),
            Source::CapturedByMe => tr("Captured by Me", "Diambil oleh Saya").into(),
            Source::Live => tr("Live Photos", "Live Photo").into(),
            Source::Identity => tr("Identity Documents", "Dokumen Identitas").into(),
            Source::Documents => tr("Documents", "Dokumen").into(),
            Source::Edited => tr("Recently Edited", "Baru Diedit").into(),
            Source::Hidden => tr("Hidden", "Tersembunyi").into(),
            Source::Trash => tr("Recently Deleted", "Baru Dihapus").into(),
            Source::Rated(n) => format!("{} {}", n, tr("Stars & Up", "Bintang ke Atas")),
            Source::Person(p) => self.user.people.get(p).cloned().unwrap_or_else(|| tr("Unnamed", "Tanpa Nama").into()),
            Source::Day(d) => util::friendly(d * DAY - self.offset, self.now, self.offset),
            Source::Month(y, m) => format!("{} {}", util::month(*m), y),
            Source::Moment(m) => m.title.clone(),
            Source::Shared(id, _) => self.shared.iter().find(|a| a.0 == *id).map_or(String::new(), |a| a.1.clone()),
            Source::Imports => tr("Imports", "Impor").into(),
            Source::Search(q) => q.clone(),
        }
    }

    /// Device folders with their newest item and size, largest first.
    pub fn folders(&self) -> Vec<(String, u64, usize)> {
        let mut m: HashMap<&str, (u64, usize)> = HashMap::new();
        for x in self.all.iter().filter(|m| self.visible(m)) {
            let e = m.entry(&x.folder).or_default();
            *e = (x.id, e.1 + 1);
        }
        let mut v: Vec<_> = m.into_iter().filter(|(k, _)| !k.is_empty()).map(|(k, (c, n))| (k.to_owned(), c, n)).collect();
        v.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
        v
    }

    /// Days with photos, newest first: (day number, cover, count).
    pub fn recent_days(&self, max: usize) -> Vec<(i64, u64, usize)> {
        let mut out: Vec<(i64, u64, usize)> = vec![];
        for m in self.all.iter().rev().filter(|m| self.visible(m) && !Self::shot(m)) {
            let d = (m.taken + self.offset).div_euclid(DAY);
            let full = out.len() == max;
            match out.last_mut() {
                Some(l) if l.0 == d => l.2 += 1,
                _ if full => break,
                _ => out.push((d, m.id, 1)),
            }
        }
        out
    }

    /// The most promising picture of a set: favourites, then rated, sharp, landscape.
    pub fn best<'a>(&self, ids: impl IntoIterator<Item = &'a u64>) -> Option<u64> {
        ids.into_iter().filter_map(|i| self.get(*i)).max_by(|a, b| self.score(a).total_cmp(&self.score(b))).map(|m| m.id)
    }
    pub fn score(&self, m: &Media) -> f32 {
        let f = self.index.seen.get(&m.id);
        self.is_fav(m) as u8 as f32 * 3.0
            + self.user.rating.get(&m.id).copied().unwrap_or(0) as f32 * 0.6
            + f.map_or(0.0, |f| f.sharp.min(1.0) + (!f.faces.is_empty()) as u8 as f32 * 0.6 - f.doc as u8 as f32 * 2.0)
            + (m.aspect() > 1.1 && m.aspect() < 2.0) as u8 as f32 * 0.3
            - Self::shot(m) as u8 as f32 * 3.0
            - m.video as u8 as f32 * 0.2
    }
    /// Keeps the best shot of each burst and spreads the picks over time.
    pub fn highlights(&self, ids: &[u64], max: usize) -> Vec<u64> {
        let mut keep: Vec<&Media> = vec![];
        for m in ids.iter().filter_map(|i| self.get(*i)).filter(|m| !Self::shot(m)) {
            match keep.last_mut() {
                Some(l) if m.taken - l.taken < 20_000 => {
                    if self.score(m) > self.score(l) {
                        *l = m;
                    }
                }
                _ => keep.push(m),
            }
        }
        if keep.len() > max {
            let n = keep.len();
            keep = (0..max)
                .map(|k| {
                    let part = &keep[k * n / max..((k + 1) * n / max).max(k * n / max + 1)];
                    *part.iter().max_by(|a, b| self.score(a).total_cmp(&self.score(b))).unwrap()
                })
                .collect();
        }
        keep.into_iter().map(|m| m.id).collect()
    }

    /// Memories: this day in past years, weekends away, busy days, months and pets of the past.
    pub fn memories(&self) -> Vec<Moment> {
        let mut out = vec![];
        let today = date(self.now, self.offset);
        let cam: Vec<&Media> = self.all.iter().filter(|m| self.visible(m) && !Self::shot(m)).collect();
        let mut years: BTreeMap<i32, Vec<u64>> = BTreeMap::new();
        let mut on_day: BTreeMap<i32, Vec<u64>> = BTreeMap::new();
        let mut by_day: BTreeMap<i64, Vec<u64>> = BTreeMap::new();
        for m in &cam {
            let d = date(m.taken, self.offset);
            years.entry(d.y).or_default().push(m.id);
            by_day.entry((m.taken + self.offset).div_euclid(DAY)).or_default().push(m.id);
            if d.y < today.y {
                let here = util::days(today.y as i64, today.m as i64, today.d as i64);
                let then = util::days(today.y as i64, d.m as i64, d.d as i64);
                if (here - then).abs() <= 3 {
                    on_day.entry(d.y).or_default().push(m.id);
                }
            }
        }
        let make = |title: String, sub: String, ids: &[u64], min: usize| {
            let ids = self.highlights(ids, 24);
            let cover = self.best(&ids).filter(|_| ids.len() >= min)?;
            Some(Moment { title, sub, ids, cover })
        };
        for (y, ids) in on_day.iter().rev() {
            let n = today.y - y;
            let t = if util::indonesian() { format!("{n} Tahun Lalu") } else if n == 1 { "One Year Ago".into() } else { format!("{n} Years Ago") };
            out.extend(make(t, tr("On This Day", "Pada Hari Ini").into(), ids, 3));
        }
        out.extend(self.trips());
        let mut busy: Vec<_> = by_day.iter().filter(|(_, v)| v.len() >= 8).collect();
        busy.sort_by_key(|(d, v)| (std::cmp::Reverse(v.len()), std::cmp::Reverse(**d)));
        for (d, ids) in busy.into_iter().take(4) {
            let ms = d * DAY - self.offset;
            let place = ids.iter().filter_map(|i| self.index.seen.get(i)).map(|f| f.place.clone()).find(|p| !p.is_empty());
            out.extend(make(place.unwrap_or_else(|| util::day_name(ms, self.offset).into()), util::long_date(date(ms, self.offset)), ids, 6));
        }
        for (label, en, id) in [("animals", "Furry Friends", "Sahabat Berbulu"), ("nature", "Into the Wild", "Menyapa Alam"), ("food", "Good Taste", "Cita Rasa"), ("sunset", "Golden Hours", "Senja Keemasan")] {
            let ids = self.with_label(label);
            out.extend(make(tr(en, id).into(), tr("Over the Years", "Sepanjang Waktu").into(), &ids, 5));
        }
        for (y, ids) in years.iter().rev() {
            let t = if *y == today.y { tr("This Year", "Tahun Ini").into() } else { format!("{} {}", tr("Best of", "Terbaik"), y) };
            out.extend(make(t, y.to_string(), ids, 6));
        }
        out
    }

    pub fn with_label(&self, group: &str) -> Vec<u64> {
        self.all.iter().filter(|m| self.visible(m)).filter(|m| self.index.seen.get(&m.id).is_some_and(|f| f.labels.iter().any(|l| crate::ml::label_has(*l, group)))).map(|m| m.id).collect()
    }

    /// Trips: runs of days whose photos lie far from the usual place.
    pub fn trips(&self) -> Vec<Moment> {
        let pts: Vec<(&Media, (f32, f32), &str)> = self.all.iter().filter(|m| self.visible(m))
            .filter_map(|m| { let f = self.index.seen.get(&m.id)?; Some((m, f.geo?, f.place.as_str())) }).collect();
        if pts.len() < 6 {
            return vec![];
        }
        // Home is the place with photos on the most different days.
        let mut days_at: HashMap<&str, HashSet<i64>> = HashMap::new();
        for (m, _, p) in &pts {
            days_at.entry(p).or_default().insert(m.taken / DAY);
        }
        let home_name = days_at.iter().max_by_key(|(_, d)| d.len()).map(|(p, _)| *p).unwrap_or("");
        let Some(home) = pts.iter().find(|p| p.2 == home_name).map(|p| p.1) else { return vec![] };
        let mut runs: Vec<Vec<&(&Media, (f32, f32), &str)>> = vec![];
        for p in pts.iter().filter(|p| km(p.1, home) > 60.0) {
            match runs.last_mut() {
                Some(r) if p.0.taken - r.last().unwrap().0.taken < 3 * DAY => r.push(p),
                _ => runs.push(vec![p]),
            }
        }
        runs.into_iter().rev().filter(|r| r.len() >= 5).filter_map(|r| {
            let mut names: HashMap<&str, usize> = HashMap::new();
            for p in &r {
                *names.entry(p.2).or_default() += 1;
            }
            let title = names.into_iter().filter(|(n, _)| !n.is_empty()).max_by_key(|(_, n)| *n)?.0.to_owned();
            let (a, b) = (r[0].0.taken, r.last()?.0.taken);
            let ids: Vec<u64> = self.all.iter().filter(|m| m.taken >= a && m.taken <= b && self.visible(m)).map(|m| m.id).collect();
            Some(Moment { title, sub: util::span(a, b, self.offset), cover: self.best(&ids)?, ids })
        }).collect()
    }

    /// Groups of pictures that look the same, by perceptual hash.
    pub fn duplicates(&self) -> Vec<Vec<u64>> {
        let v: Vec<(&Media, u64)> = self.all.iter().filter(|m| self.visible(m) && !m.video)
            .filter_map(|m| self.index.seen.get(&m.id).filter(|f| f.hash != 0).map(|f| (m, f.hash))).collect();
        // Exact band matches first, so this stays near linear.
        let mut bands: HashMap<(u8, u16), Vec<usize>> = HashMap::new();
        for (i, (_, h)) in v.iter().enumerate() {
            for b in 0..4 {
                bands.entry((b, (h >> (b * 16)) as u16)).or_default().push(i);
            }
        }
        let mut parent: Vec<usize> = (0..v.len()).collect();
        fn root(p: &mut [usize], mut i: usize) -> usize {
            while p[i] != i {
                p[i] = p[p[i]];
                i = p[i];
            }
            i
        }
        for g in bands.values().filter(|g| g.len() < 400) {
            for a in 0..g.len() {
                for b in a + 1..g.len() {
                    let (x, y) = (&v[g[a]], &v[g[b]]);
                    if (x.1 ^ y.1).count_ones() <= 3 && (x.0.aspect() / y.0.aspect() - 1.0).abs() < 0.03 {
                        let (p, q) = (root(&mut parent, g[a]), root(&mut parent, g[b]));
                        parent[p] = q;
                    }
                }
            }
        }
        let mut groups: BTreeMap<usize, Vec<u64>> = BTreeMap::new();
        for i in 0..v.len() {
            groups.entry(root(&mut parent, i)).or_default().push(v[i].0.id);
        }
        groups.into_values().filter(|g| g.len() > 1).collect()
    }

    /// People with at least a few photos: (person, best face photo, count), most frequent first.
    pub fn people(&self) -> Vec<(u32, u64, [f32; 4], usize)> {
        let mut m: HashMap<u32, (f32, u64, [f32; 4], usize)> = HashMap::new();
        for x in self.all.iter().filter(|m| self.visible(m)) {
            for f in self.index.seen.get(&x.id).into_iter().flat_map(|f| &f.faces).filter(|f| f.person > 0) {
                let size = f.r[2] * x.w as f32;
                let e = m.entry(f.person).or_insert((0.0, x.id, f.r, 0));
                e.3 += 1;
                if size > e.0 {
                    (e.0, e.1, e.2) = (size, x.id, f.r);
                }
            }
        }
        let named = |p: &u32| self.user.people.contains_key(p);
        let mut v: Vec<_> = m.into_iter().filter(|(p, e)| e.3 >= 2 || named(p)).map(|(p, e)| (p, e.1, e.2, e.3)).collect();
        v.sort_by_key(|e| (!named(&e.0), std::cmp::Reverse(e.3), e.0));
        v
    }

    /// Every word must match something: date, place, person, album, caption, keyword, content, name.
    pub fn search(&self, q: &str) -> Vec<u64> {
        let q = q.to_lowercase().replace("hari ini", "today").replace("bulan ini", "thismonth").replace("this month", "thismonth");
        let words: Vec<String> = q.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty() && !matches!(*w, "di" | "in" | "at" | "on" | "the" | "pada" | "of" | "foto" | "photos" | "dan" | "and")).map(str::to_owned).collect();
        if words.is_empty() {
            return vec![];
        }
        let mut in_album: HashMap<u64, String> = HashMap::new();
        for a in &self.user.albums {
            for i in &a.items {
                in_album.entry(*i).or_default().push_str(&format!(" {}", a.name.to_lowercase()));
            }
        }
        self.all.iter().filter(|m| self.visible(m)).filter(|m| {
            let hay = self.haystack(m, in_album.get(&m.id));
            words.iter().all(|w| hay.split(|c: char| !c.is_alphanumeric()).any(|h| if w.len() < 3 { h == w } else { h.starts_with(w.as_str()) }))
        }).map(|m| m.id).collect()
    }
    fn haystack(&self, m: &Media, albums: Option<&String>) -> String {
        let d = date(m.taken, self.offset);
        let i = d.m as usize - 1;
        let mut h = format!("{} {} {} {} {} {} ", d.y, d.d, M_ALL[i].0, M_ALL[i].1, m.name.to_lowercase(), m.folder.to_lowercase());
        let mut push = |s: &str| {
            h.push_str(&s.to_lowercase());
            h.push(' ');
        };
        let day = |t: i64| (t + self.offset).div_euclid(DAY);
        match day(self.now) - day(m.taken) {
            0 => push("today"),
            1 => push("yesterday kemarin"),
            _ => {}
        }
        let now = date(self.now, self.offset);
        if (now.y, now.m) == (d.y, d.m) { push("thismonth") }
        if m.video { push("video videos") } else { push("photo") }
        if Self::shot(m) { push("screenshot jepretan layar tangkapan") }
        if self.is_fav(m) { push("favorite favorit") }
        if let Some(c) = self.user.caption.get(&m.id) { push(c) }
        self.user.keywords.get(&m.id).into_iter().flatten().for_each(|k| push(k));
        if let Some(a) = albums { push(a) }
        if let Some(f) = self.index.seen.get(&m.id) {
            push(&f.place);
            push(&f.text);
            if f.ident { push("identity identitas id card ktp sim passport paspor") }
            if f.live { push("live photo") }
            f.labels.iter().for_each(|l| push(crate::ml::label_words(*l)));
            f.faces.iter().filter_map(|x| self.user.people.get(&x.person)).for_each(|n| push(n));
        }
        h
    }
}
const M_ALL: [(&str, &str); 12] = [("january", "januari"), ("february", "februari"), ("march", "maret"), ("april", "april"), ("may", "mei"), ("june", "juni"), ("july", "juli"), ("august", "agustus"), ("september", "september"), ("october", "oktober"), ("november", "november"), ("december", "desember")];

pub fn km(a: (f32, f32), b: (f32, f32)) -> f32 {
    let r = |v: f32| v.to_radians();
    let (dl, dn) = (r(b.0 - a.0) / 2.0, r(b.1 - a.1) / 2.0);
    let h = dl.sin().powi(2) + r(a.0).cos() * r(b.0).cos() * dn.sin().powi(2);
    12_742.0 * h.sqrt().min(1.0).asin()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn lib(n: u64) -> Library {
        let mut l = Library { now: 20_000 * DAY, ..Default::default() };
        l.set_media((0..n).map(|i| Media { id: i + 1, taken: (20_000 - n as i64 + i as i64) * DAY, w: 400, h: 300, folder: if i % 2 == 0 { "Camera" } else { "WhatsApp" }.into(), path: "DCIM/Camera/".into(), name: format!("IMG_{i}.jpg"), ..Default::default() }).collect(), vec![]);
        l
    }
    #[test]
    fn hidden_and_edited_originals_disappear() {
        let mut l = lib(6);
        l.user.hidden.insert(2);
        l.user.edits.insert(5, Edit { original: 3, recipe: Recipe::default() });
        let (all, tr) = (l.all.clone(), vec![]);
        l.set_media(all, tr);
        assert_eq!(l.list(&Source::All, &Filter::default()), vec![1, 4, 5, 6]);
        assert_eq!(l.list(&Source::Hidden, &Filter::default()), vec![2]);
        // The edited file is gone: the original comes back.
        let rest = l.all.iter().filter(|m| m.id != 5).cloned().collect();
        l.set_media(rest, vec![]);
        assert!(l.list(&Source::All, &Filter::default()).contains(&3));
    }
    #[test]
    fn an_edit_stays_hidden_and_gives_everything_back() {
        let mut l = lib(6);
        l.user.hidden.insert(3);
        l.user.rating.insert(3, 4);
        l.hand_over(3, 5);
        l.user.edits.insert(5, Edit { original: 3, recipe: Recipe::default() });
        let all = l.all.clone();
        l.set_media(all, vec![]);
        assert!(!l.list(&Source::All, &Filter::default()).contains(&5));
        l.user.hidden.remove(&5);
        l.user.fav.insert(5);
        l.user.rating.remove(&5);
        l.hand_over(5, 3);
        assert!(!l.user.hidden.contains(&3) && l.user.fav.contains(&3) && !l.user.rating.contains_key(&3));
    }
    #[test]
    fn an_edit_and_its_original_share_the_trash() {
        let mut l = lib(6);
        l.user.edits.insert(5, Edit { original: 3, recipe: Recipe::default() });
        let edited = l.get(5).unwrap().clone();
        assert_eq!(l.with_originals(&[edited.clone()]).iter().map(|m| m.id).collect::<Vec<_>>(), vec![5, 3]);
        let (bin, all): (Vec<_>, Vec<_>) = l.all.clone().into_iter().partition(|m| m.id == 5 || m.id == 3);
        l.set_media(all.clone(), bin);
        assert_eq!(l.list(&Source::Trash, &Filter::default()), vec![5]);
        // Another app put only the edited file in the trash: the original must not vanish.
        let mut all = all;
        all.push(l.get(3).unwrap().clone());
        l.set_media(all, vec![edited]);
        assert!(l.list(&Source::All, &Filter::default()).contains(&3));
        assert_eq!(l.list(&Source::Trash, &Filter::default()), vec![5]);
        assert_eq!(l.with_originals(&[l.get(5).unwrap().clone()]).len(), 1);
    }
    #[test]
    fn search_needs_every_word() {
        let mut l = lib(40);
        l.user.caption.insert(7, "Ulang tahun Rani".into());
        assert_eq!(l.search("rani"), vec![7]);
        assert_eq!(l.search("rani zebra"), Vec::<u64>::new());
        assert!(l.search("whatsapp").len() == 20);
        assert!(l.search("  ").is_empty());
        l.index.seen.insert(9, Facts { text: "Telp 0812-3456-7890\nwww.tokomaju.co.id".into(), ..Default::default() });
        assert_eq!(l.search("0812-3456"), vec![9]);
        assert_eq!(l.search("www.tokomaju.co.id"), vec![9]);
        assert!(l.search("-- ?").is_empty());
        assert_eq!(l.search("Hari ini").len() + l.search("yesterday").len(), 1); // the newest is one day old
    }
    #[test]
    fn duplicates_group_near_hashes() {
        let mut l = lib(4);
        for (id, hash) in [(1, 0xFFFF_0000_1234_5678u64), (2, 0xFFFF_0000_1234_5679), (3, 0x0F0F_1111_2222_3333), (4, 0)] {
            l.index.seen.insert(id, Facts { hash, ..Default::default() });
        }
        assert_eq!(l.duplicates(), vec![vec![1, 2]]);
    }
    #[test]
    fn trip_is_found_away_from_home() {
        let mut l = lib(30);
        for i in 1..=30u64 {
            let (geo, place) = if (20..27).contains(&i) { ((-8.65, 115.2), "Denpasar") } else { ((-6.2, 106.8), "Jakarta") };
            l.index.seen.insert(i, Facts { geo: Some(geo), place: place.into(), ..Default::default() });
        }
        let t = l.trips();
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].title, "Denpasar");
        assert_eq!(t[0].ids.len(), 7);
    }
    #[test]
    fn damaged_file_is_kept_aside() {
        let d = std::env::temp_dir().join(format!("lumina-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("user.json"), b"{broken").unwrap();
        let u: User = load(&d, "user.json");
        assert!(u.albums.is_empty() && d.join("user.json.damaged").exists());
        store(&d, "user.json", &u).unwrap();
        let _: User = load(&d, "user.json");
        std::fs::remove_dir_all(d).unwrap();
    }
}
