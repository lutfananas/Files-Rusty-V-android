//! The photo grid: pinch between densities, select by sweeping, scrub by date.
use super::*;
use crate::library::Source;
use crate::util::DAY;
use std::rc::Rc;

pub const COLS: [usize; 5] = [1, 3, 5, 9, 15];
const TOP_LEVEL: f32 = (COLS.len() - 1) as f32;

pub struct GridView {
    pub src: Source,
    pub ids: Rc<Vec<u64>>,
    pub sid: u32,
    ver: u64,
    filt: Filter,
    lvl: Spring,
    pinch0: Option<f32>, // cell size when the pinch began
    anchor: (usize, f32),
    focus: (f32, f32),
    placed: bool,
    top: f32,
    bottom: f32,
    w: f32,
}

fn gap(cols: usize) -> f32 {
    if cols > 5 { 1.0 } else { 2.0 }
}
fn cell(w: f32, cols: usize) -> f32 {
    (w - gap(cols) * (cols - 1) as f32) / cols as f32
}
fn pitch(w: f32, cols: usize) -> f32 {
    cell(w, cols) + gap(cols)
}
/// Cell size at a fractional level.
fn size_at(w: f32, l: f32) -> f32 {
    let l = l.clamp(0.0, TOP_LEVEL);
    let i = (l as usize).min(COLS.len() - 2);
    let f = l - i as f32;
    (pitch(w, COLS[i]).ln() * (1.0 - f) + pitch(w, COLS[i + 1]).ln() * f).exp()
}
fn level_for(w: f32, size: f32) -> f32 {
    let mut l = 0.0;
    for i in 0..COLS.len() - 1 {
        let (a, b) = (pitch(w, COLS[i]).ln(), pitch(w, COLS[i + 1]).ln());
        l = i as f32 + (a - size.ln()) / (a - b);
        if l < i as f32 + 1.0 {
            break;
        }
    }
    let c = l.clamp(0.0, TOP_LEVEL);
    c + rubber(l - c, 0.35)
}

impl GridView {
    pub fn new(src: Source, sid: u32, level: usize) -> Self {
        GridView {
            src,
            ids: Rc::default(),
            sid,
            ver: 0,
            filt: Filter::default(),
            lvl: Spring::new(level as f32, 0.36, 0.92),
            pinch0: None,
            anchor: (0, 0.5),
            focus: (0.0, 0.0),
            placed: false,
            top: 0.0,
            bottom: 0.0,
            w: 402.0,
        }
    }
    pub fn level(&self) -> usize {
        self.lvl.to.round() as usize
    }
    pub fn refresh(&mut self, lib: &Library, ver: u64, f: &Filter) {
        if self.ver != ver || self.filt != *f {
            if self.filt != *f {
                self.placed = false;
            }
            self.ids = Rc::new(lib.list(&self.src, f));
            self.ver = ver;
            self.filt = *f;
        }
    }
    fn settled(&self) -> bool {
        self.pinch0.is_none() && !self.lvl.moving()
    }
    pub fn pinch(&mut self, ui: &mut Ui, ph: Ph, k: f32, x: f32, y: f32) {
        if self.ids.is_empty() {
            return;
        }
        let pos = ui.scrolls.get(&self.sid).map_or(0.0, |s| s.pos);
        match ph {
            Ph::Begin => {
                if self.settled() {
                    let cols = COLS[self.level()];
                    let p = pitch(self.w, cols);
                    let row = ((y + pos - self.top) / p).max(0.0);
                    let col = ((x / p) as usize).min(cols - 1);
                    let i = (row as usize * cols + col).min(self.ids.len() - 1);
                    self.anchor = (i, (row - (i / cols) as f32).clamp(0.0, 1.0));
                }
                self.focus = (x, y);
                self.pinch0 = Some(size_at(self.w, self.lvl.x));
            }
            Ph::Move => {
                if let Some(s) = self.pinch0 {
                    let l = level_for(self.w, s * k);
                    self.lvl.v = 0.0;
                    self.lvl.x = l;
                    self.lvl.to = l;
                    self.focus = (x, y);
                }
            }
            Ph::End => {
                self.pinch0 = None;
                self.lvl.to = self.lvl.x.round().clamp(0.0, TOP_LEVEL);
                if self.lvl.x == self.lvl.to {
                    self.lvl.x += 0.001;
                }
            }
        }
    }
    /// Scroll position that puts the pinch anchor under the fingers at this density.
    fn anchored(&self, cols: usize) -> f32 {
        let p = pitch(self.w, cols);
        self.top + ((self.anchor.0 / cols) as f32 + self.anchor.1) * p - self.focus.1
    }
    pub fn rect_of(&self, i: usize, cols: usize, pos: f32) -> Rect {
        let (p, c) = (pitch(self.w, cols), cell(self.w, cols));
        rect((i % cols) as f32 * p, self.top + (i / cols) as f32 * p - pos, c, c)
    }
    fn content(&self, cols: usize) -> f32 {
        self.top + self.ids.len().div_ceil(cols) as f32 * pitch(self.w, cols) + self.bottom
    }
    /// Index of the cell under a point.
    pub fn at(&self, x: f32, y: f32, pos: f32) -> Option<usize> {
        let cols = COLS[self.level()];
        let p = pitch(self.w, cols);
        let row = (y + pos - self.top) / p;
        (row >= 0.0).then(|| (row as usize * cols + ((x / p).max(0.0) as usize).min(cols - 1)).min(self.ids.len().saturating_sub(1)))
    }
    fn show(&self, ui: &mut Ui, i: usize) {
        let cols = COLS[self.level()];
        let h = ui.cv.h;
        if let Some(s) = ui.scrolls.get_mut(&self.sid) {
            let r = self.rect_of(i, cols, s.pos);
            if r.y < self.top * 0.8 || r.bottom() > h - 90.0 {
                s.jump(s.pos + r.cy() - h * 0.5);
            }
        }
    }
}

impl App {
    /// Newest photos sit at the bottom in time-ordered lists, as in the library.
    pub fn draw_grid(&mut self, g: &mut GridView, top: f32, bottom: f32) {
        g.w = self.ui.cv.w;
        g.top = top;
        g.bottom = bottom;
        g.refresh(&self.lib, self.ver, if g.src == Source::All { &self.filter } else { &NO_FILTER });
        let cols = COLS[g.level()];
        let was = !g.settled();
        self.ui.run(&mut g.lvl);
        let screen = self.ui.cv.screen();
        let content = g.content(cols);
        let end = !matches!(g.src, Source::Album(_) | Source::Moment(_) | Source::Search(_) | Source::Day(_) | Source::Folder(_));
        let before = self.ui.scrolls.get(&g.sid).filter(|s| !s.drag && s.pos >= s.max - 30.0).map(|s| s.max);
        let mut pos = self.ui.scroll(g.sid, screen, content, false);
        // Whoever looks at the newest photo sees the next one come in.
        if let (Some(old), Some(s)) = (before.filter(|_| end && g.placed && !was), self.ui.scrolls.get_mut(&g.sid)) {
            if s.max > old + 1.0 {
                s.go(s.max);
            }
        }
        if was && g.settled() {
            let p = g.anchored(cols);
            if let Some(s) = self.ui.scrolls.get_mut(&g.sid) {
                s.place(p);
            }
            self.ui.busy = true;
            pos = p;
        }
        if !g.placed && !g.ids.is_empty() {
            g.placed = true;
            if let Some(s) = self.ui.scrolls.get_mut(&g.sid) {
                s.jump(if end { f32::MAX } else { 0.0 });
                pos = s.pos;
            }
        }
        if g.ids.is_empty() {
            self.empty_note(&g.src.clone());
            return;
        }
        if g.settled() {
            self.cells(g, cols, pos, true);
        } else {
            let l = g.lvl.x.clamp(-0.4, TOP_LEVEL + 0.4);
            let i = (l.max(0.0) as usize).min(COLS.len() - 2);
            let f = l - i as f32;
            let size = {
                let (a, b) = (pitch(g.w, COLS[i]).ln(), pitch(g.w, COLS[i + 1]).ln());
                (a * (1.0 - f) + b * f).exp()
            };
            for (k, alpha) in [(i + 1, 1.0), (i, 1.0 - ease(f))] {
                if alpha <= 0.01 || (k == i + 1 && f <= 0.0) {
                    continue;
                }
                let s = size / pitch(g.w, COLS[k]);
                self.ui.cv.save();
                self.ui.cv.zoom(g.focus.0, g.focus.1, s);
                self.ui.cv.fade(alpha);
                let p = g.anchored(COLS[k]);
                self.cells_zoomed(g, COLS[k], p, s);
                self.ui.cv.restore();
            }
            self.ui.busy = true;
        }
        // Total at the very end, under the newest photo.
        let y = content - bottom + 30.0 - pos;
        if g.settled() && y < screen.h {
            let videos = g.ids.iter().filter(|i| self.lib.get(**i).is_some_and(|m| m.video)).count();
            let c = self.ui.th.label;
            self.ui.cv.label(&count_text(g.ids.len() - videos, videos), screen.cx(), y, 15.0, 600, c, Align::Center);
        }
    }

    fn cells_zoomed(&mut self, g: &GridView, cols: usize, pos: f32, zoom: f32) {
        let h = self.ui.cv.h;
        let p = pitch(g.w, cols);
        // Visible span in the unzoomed frame.
        let lo = g.focus.1 - g.focus.1 / zoom;
        let hi = g.focus.1 + (h - g.focus.1) / zoom;
        let a = (((lo + pos - g.top) / p).floor().max(0.0) as usize) * cols;
        let b = ((((hi + pos - g.top) / p).ceil().max(0.0)) as usize * cols).min(g.ids.len());
        for i in a..b {
            let r = g.rect_of(i, cols, pos);
            if let Some(m) = self.lib.get(g.ids[i]) {
                let r2 = if self.lib.user.aspect && cols <= 5 { r.fit(m.aspect()) } else { r };
                self.ui.thumb(m, r2, 0.0, Color::WHITE);
            }
        }
    }

    fn cells(&mut self, g: &GridView, cols: usize, pos: f32, hits: bool) {
        let h = self.ui.cv.h;
        let p = pitch(g.w, cols);
        // Half a screen of rows beyond both edges is loaded ahead.
        let row0 = ((pos - g.top - h * 0.5) / p).floor().max(0.0) as usize;
        let row1 = ((pos + h * 1.5 - g.top) / p).ceil().max(0.0) as usize;
        let hide = self.viewer.as_ref().and_then(|v| v.hides());
        let (a, b) = (row0 * cols, (row1 * cols).min(g.ids.len()));
        let hole = self.ui.th.hole;
        // Centre-out order: the newest request is served first, so visible rows go last.
        let visible = |r: &Rect| r.bottom() > 0.0 && r.y < h;
        for pass in 0..2 {
            for i in a..b {
                let r = g.rect_of(i, cols, pos);
                if visible(&r) != (pass == 1) {
                    continue;
                }
                let id = g.ids[i];
                let Some(m) = self.lib.get(id) else { continue };
                let r2 = if self.lib.user.aspect && cols <= 5 { r.fit(m.aspect()) } else { r };
                if pass == 0 {
                    self.ui.thumb(m, r2, 0.0, Color::WHITE);
                    continue;
                }
                self.cells.push((id, r2));
                if hide == Some(id) {
                    self.ui.cv.rrect(r2, 0.0, hole.a(0.5));
                } else {
                    let act = if self.sel.is_some() { Act::Toggle(id) } else { Act::Open(id) };
                    let held = self.ui.held(&act) * 0.03;
                    let r3 = r2.inset(r2.w * held);
                    self.ui.thumb(m, r3, held * 200.0, Color::WHITE);
                    self.ui.badges(&self.lib, m, r3, self.sel.is_some());
                }
                if g.src == Source::Trash && cols <= 5 {
                    let left = 30 - ((self.lib.now - m.added).max(0) / DAY).min(30);
                    let g2 = rect(r2.x, r2.bottom() - 26.0, r2.w, 26.0);
                    self.ui.cv.gradient(g2, 0.0, Color::BLACK.a(0.0), Color::BLACK.a(0.4), false);
                    self.ui.cv.label(&format!("{left} {}", tr("days", "hari")), r2.cx(), r2.bottom() - 10.0, 11.0, 600, Color::WHITE, Align::Center);
                }
                if let Some(s) = &self.sel {
                    let on = s.contains(&id);
                    if on {
                        self.ui.cv.fill(r2, Color::WHITE.a(0.28));
                    }
                    if cols <= 5 {
                        let blue = self.ui.th.blue;
                        self.check(r2.right() - 15.0, r2.bottom() - 15.0, on, blue);
                    } else if on {
                        self.ui.cv.fill(r2, self.ui.th.blue.a(0.35));
                    }
                }
                if hits {
                    self.ui.hit(r, if self.sel.is_some() { What::Tap(Act::Toggle(id)) } else { What::Hold(Act::Open(id), Act::Peek(id)) });
                }
            }
        }
        if self.sel.is_some() {
            let s = self.ui.cv.screen();
            self.ui.hit(rect(0.0, 0.0, s.w, s.h), What::Drag(D_SELECT, Axis::H));
        }
    }
    pub fn check(&mut self, x: f32, y: f32, on: bool, c: Color) {
        let r = rect(x - 11.0, y - 11.0, 22.0, 22.0);
        if on {
            self.ui.cv.border(r, 11.0, c, 1.6, Color::WHITE);
            self.ui.cv.icon("checkmark_alt", x, y, 13.0, Color::WHITE);
        } else {
            self.ui.cv.border(r, 11.0, Color::BLACK.a(0.12), 1.6, Color::WHITE.a(0.9));
        }
    }

    pub fn empty_note(&mut self, src: &Source) {
        let s = self.ui.cv.screen();
        let (icon, title, sub) = match src {
            _ if !self.loaded => ("photo_on_rectangle", tr("Loading…", "Memuat…").to_owned(), ""),
            Source::Trash => ("trash", tr("Nothing here", "Kosong").to_owned(), tr("Deleted items stay for 30 days.", "Item yang dihapus disimpan selama 30 hari.")),
            Source::Hidden => ("eye_slash", tr("No hidden photos", "Tidak ada foto tersembunyi").to_owned(), ""),
            Source::Favorites => ("heart", tr("No favorites yet", "Belum ada favorit").to_owned(), tr("Tap the heart on a photo you love.", "Ketuk hati pada foto yang Anda suka.")),
            Source::Album(_) => ("rectangle_stack", tr("Empty album", "Album kosong").to_owned(), tr("Select photos, then add them to this album.", "Pilih foto, lalu tambahkan ke album ini.")),
            Source::Shared(..) => ("person_2", tr("Empty album", "Album kosong").to_owned(), tr("Select photos, then add them to this shared album.", "Pilih foto, lalu tambahkan ke album bersama ini.")),
            Source::Search(_) => ("search", tr("No results", "Tidak ada hasil").to_owned(), tr("Try a place, a month, a thing or a name.", "Coba tempat, bulan, benda, atau nama.")),
            _ => ("photo_on_rectangle", tr("No photos", "Tidak ada foto").to_owned(), ""),
        };
        let (l, d) = (self.ui.th.label, self.ui.th.dim);
        let y = s.h * 0.44;
        self.ui.cv.icon(icon, s.cx(), y - 46.0, 52.0, d.a(0.35));
        self.ui.cv.label(&title, s.cx(), y + 6.0, 21.0, 700, l, Align::Center);
        self.ui.cv.paragraph(sub, rect(50.0, y + 24.0, s.w - 100.0, 60.0), 15.0, 400, d, Align::Center, 3);
    }

    /// First and last visible photo of a grid.
    pub fn visible_span(&self, g: &GridView) -> Option<(i64, i64)> {
        let pos = self.ui.scrolls.get(&g.sid)?.pos;
        let h = self.ui.cv.h;
        let a = g.at(0.0, self.ui.inset.top + 60.0, pos).unwrap_or(0);
        let b = g.at(g.w - 1.0, h - 110.0, pos).unwrap_or(0);
        Some((self.lib.get(*g.ids.get(a)?)?.taken, self.lib.get(*g.ids.get(b)?)?.taken))
    }

    /// Swiping sideways starts selecting everything the finger passes.
    pub fn drag_select(&mut self, d: Dr) {
        let mut found = None;
        let g = match self.stacks[self.tab].last() {
            Some(Nav { page: Page::Grid(g), .. }) => Some(g),
            Some(_) => None,
            None if self.tab == 0 => self.library.as_ref(),
            None => self.results.as_ref(),
        };
        if let Some(g) = g {
            let pos = self.ui.scrolls.get(&g.sid).map_or(0.0, |s| s.pos);
            found = g.at(d.x, d.y, pos).map(|i| (i, g.ids.clone(), g.sid));
        }
        let Some((i, ids, sid)) = found else { return };
        let Some(sel) = &mut self.sel else { return };
        match d.ph {
            Ph::Begin => {
                let on = !sel.contains(&ids[i]);
                self.sweep = Some((i, i, on, sel.clone()));
                if on { sel.insert(ids[i]); } else { sel.remove(&ids[i]); }
                self.ui.haptic(Haptic::Tick);
            }
            Ph::Move => {
                if let Some((from, last, on, base)) = &mut self.sweep {
                    if *last != i {
                        *last = i;
                        *sel = base.clone();
                        for k in (*from).min(i)..=(*from).max(i) {
                            if *on { sel.insert(ids[k]); } else { sel.remove(&ids[k]); }
                        }
                        self.ui.haptic(Haptic::Tick);
                    }
                }
                // Near the edges the grid scrolls along.
                let h = self.ui.cv.h;
                let push = if d.y > h - 130.0 { d.y - h + 130.0 } else if d.y < 130.0 { d.y - 130.0 } else { 0.0 };
                if let Some(s) = self.ui.scrolls.get_mut(&sid) {
                    s.vel = push * 6.0;
                }
            }
            Ph::End => {
                self.sweep = None;
                if let Some(s) = self.ui.scrolls.get_mut(&sid) {
                    s.vel = 0.0;
                }
            }
        }
    }

    pub fn drag_scrub(&mut self, d: Dr) {
        let Some(g) = &self.library else { return };
        let (top, h) = (self.ui.inset.top + 70.0, self.ui.cv.h - self.ui.inset.top - 210.0);
        self.scrub.to = 1.0;
        if let Some(s) = self.ui.scrolls.get_mut(&g.sid) {
            if d.ph != Ph::End {
                s.jump((d.y - top - 22.0) / (h - 44.0) * s.max);
            }
        }
    }

    /// Makes sure the photo being closed is on screen, so it has a cell to fly back to.
    pub fn reveal(&mut self, id: Option<u64>) {
        let Some(id) = id else { return };
        if self.cells.iter().any(|c| c.0 == id && c.1.y > 40.0 && c.1.bottom() < self.ui.cv.h - 60.0) {
            return;
        }
        let g = match self.stacks[self.tab].last() {
            Some(Nav { page: Page::Grid(g), .. }) => Some(&**g),
            Some(_) => None,
            None if self.tab == 0 && self.zone == 2 => self.library.as_deref(),
            None if self.tab == 2 => self.results.as_deref(),
            None => None,
        };
        if let Some((g, i)) = g.and_then(|g| Some((g, g.ids.iter().position(|x| *x == id)?))) {
            g.show(&mut self.ui, i);
        }
    }
    /// Scrolls the library to a moment in time.
    pub fn library_to(&mut self, taken: i64) {
        let (top, h) = (self.ui.inset.top + 70.0, self.ui.cv.h);
        let Some(g) = &self.library else { return };
        let i = g.ids.iter().position(|i| self.lib.get(*i).is_some_and(|m| m.taken >= taken)).unwrap_or(0);
        let cols = COLS[g.level()];
        let y = (i / cols) as f32 * pitch(g.w, cols);
        let max = (g.content(cols) - h).max(0.0);
        let s = self.ui.scrolls.entry(g.sid).or_default();
        s.max = max;
        s.jump(g.top + y - top);
    }
}
const NO_FILTER: Filter = Filter { fav: false, edited: false, photos: false, videos: false, shots: false, stars: 0, by_added: false };

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn level_and_size_are_inverse() {
        for l in [0.0, 0.4, 1.0, 1.7, 2.5, 3.2, 3.9] {
            assert!((level_for(402.0, size_at(402.0, l)) - l).abs() < 0.01, "level {l}");
        }
        assert!(level_for(402.0, 9000.0) > -0.4 && level_for(402.0, 1.0) < 4.4);
    }
    #[test]
    fn cells_fill_the_width() {
        let mut g = GridView::new(Source::All, 1, 1);
        g.ids = Rc::new((0..100).collect());
        for c in COLS {
            let r = g.rect_of(c - 1, c, 0.0);
            assert!((r.right() - 402.0).abs() < 0.01);
        }
        g.w = 402.0;
        assert_eq!(g.at(401.0, 10.0, 0.0), Some(2));
        assert_eq!(g.at(1.0, 140.0, 0.0), Some(3));
        assert_eq!(g.at(1.0, 90_000.0, 0.0), Some(99));
    }
}
