//! Library, Collections and the floating bar that ties them together.
use super::*;
use crate::util::{DAY, date};

pub struct Month {
    pub y: i32,
    pub m: u8,
    pub n: usize,
    pub first: i64,
    pub place: String,
    /// Day number, cover, count: the best days first.
    pub days: Vec<(i64, u64, usize)>,
}
pub const SECTIONS: [(&str, &str, &str); 9] = [
    ("memories", "Memories", "Kenangan"),
    ("pinned", "Pinned", "Disematkan"),
    ("albums", "Albums", "Album"),
    ("shared", "Shared Albums", "Album Bersama"),
    ("people", "People & Pets", "Orang & Hewan"),
    ("trips", "Trips", "Perjalanan"),
    ("days", "Recent Days", "Hari Terbaru"),
    ("types", "Media Types", "Jenis Media"),
    ("utils", "Utilities", "Utilitas"),
];
const PAD: f32 = 20.0;
pub const BAR_H: f32 = 62.0;

impl App {
    pub fn refresh_cache(&mut self) {
        if self.cache.ver == self.ver {
            return;
        }
        let l = &self.lib;
        let f = Filter::default();
        let mut c = Cache { ver: self.ver, ..Default::default() };
        c.memories = l.memories();
        c.trips = l.trips();
        c.people = l.people();
        c.days = l.recent_days(12);
        c.folders = l.folders();
        c.dups = l.duplicates();
        for (k, s) in [
            ("fav", Source::Favorites), ("videos", Source::Videos), ("selfies", Source::Selfies), ("portrait", Source::Portraits), ("pano", Source::Panoramas),
            ("long", Source::LongVideos), ("shots", Source::Screenshots), ("anim", Source::Animated), ("live", Source::Live), ("ident", Source::Identity), ("raw", Source::Raw), ("imports", Source::Imports),
            ("me", Source::CapturedByMe), ("docs", Source::Documents), ("edited", Source::Edited), ("hidden", Source::Hidden), ("trash", Source::Trash), ("recent", Source::Recent),
        ] {
            c.counts.insert(k, l.list(&s, &f).len());
        }
        // Months and years, oldest first like the grid.
        let mut days: Vec<(i64, Vec<u64>)> = vec![];
        for m in l.all.iter().filter(|m| l.visible(m)) {
            if m.video { c.total.1 += 1 } else { c.total.0 += 1 }
            let d = (m.taken + l.offset).div_euclid(DAY);
            match days.last_mut() {
                Some(x) if x.0 == d => x.1.push(m.id),
                _ => days.push((d, vec![m.id])),
            }
        }
        for (d, ids) in &days {
            let dt = date(d * DAY, 0);
            let cover = l.best(ids).unwrap_or(ids[0]);
            if c.months.last().is_none_or(|m| (m.y, m.m) != (dt.y, dt.m)) {
                c.months.push(Month { y: dt.y, m: dt.m, n: 0, first: d * DAY - l.offset, place: String::new(), days: vec![] });
            }
            let m = c.months.last_mut().unwrap();
            m.n += ids.len();
            m.days.push((*d, cover, ids.len()));
            if m.place.is_empty() {
                m.place = ids.iter().filter_map(|i| l.index.seen.get(i)).map(|f| f.place.clone()).find(|p| !p.is_empty()).unwrap_or_default();
            }
        }
        for m in &mut c.months {
            m.days.sort_by(|a, b| {
                let s = |x: &(i64, u64, usize)| l.get(x.1).map_or(0.0, |m| l.score(m)) + (x.2 as f32).ln() * 0.5;
                s(b).total_cmp(&s(a))
            });
            m.days.truncate(4);
            match c.years.last_mut() {
                Some(y) if y.0 == m.y => y.2 += m.n,
                _ => c.years.push((m.y, m.days[0].1, m.n)),
            }
        }
        for y in &mut c.years {
            let covers: Vec<u64> = c.months.iter().filter(|m| m.y == y.0).flat_map(|m| m.days.iter().map(|d| d.1)).collect();
            y.1 = l.best(&covers).unwrap_or(y.1);
        }
        self.cache = c;
    }

    pub fn sections(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = self.lib.user.order.iter().filter_map(|o| SECTIONS.iter().find(|s| s.0 == o).map(|s| s.0)).collect();
        for s in SECTIONS {
            if !v.contains(&s.0) {
                v.push(s.0);
            }
        }
        v
    }

    // ------------------------------------------------------------------ all screens
    pub fn draw_home(&mut self) {
        self.cells.clear();
        let w = self.ui.cv.w;
        let screen = self.ui.cv.screen();
        self.ui.cv.fill(screen, self.ui.th.bg);
        self.ui.run(&mut self.kb);
        self.kb.to = if self.typing { self.ui.inset.keyboard } else { 0.0 };
        if self.access == Access::None {
            return self.draw_welcome();
        }
        let tab = self.tab;
        let mut stack = std::mem::take(&mut self.stacks[tab]);
        for n in &mut stack {
            self.ui.run(&mut n.x);
        }
        stack.retain(|n| !(n.x.to == 0.0 && n.x.x < 0.004));
        let n = stack.len();
        // Position of each layer: how far in it is, and how far the one above covers it.
        let above = |i: usize, s: &[Nav]| s.get(i).map_or(0.0, |n| n.x.x.clamp(0.0, 1.0));
        for i in 0..=n {
            let own = if i == 0 { 1.0 } else { stack[i - 1].x.x.clamp(0.0, 1.0) };
            let up = above(i, &stack);
            if up >= 1.0 || own <= 0.0 {
                continue;
            }
            self.ui.hits.clear();
            let x = w * (1.0 - own) - 0.3 * w * up;
            let cv = &mut self.ui.cv;
            cv.save();
            cv.translate(x, 0.0);
            if i > 0 {
                if own < 1.0 {
                    cv.shadow(screen, 0.0, 22.0, Color::BLACK.a(0.22 * own));
                }
                cv.fill(screen, self.ui.th.bg);
            }
            self.layer_content(i, &mut stack);
            if up > 0.0 {
                self.ui.cv.fill(screen, Color::BLACK.a(0.14 * up));
            }
            self.ui.cv.restore();
        }
        // Controls step aside while a photo flies in or out.
        let veil = self.viewer.as_ref().map_or(0.0, |v| (v.open.x * 2.2).clamp(0.0, 1.0));
        self.ui.cv.backdrop();
        let top = self.ui.inset.top;
        // Search has its title in the page: the blur comes in as that scrolls away.
        let rest = if self.tab == 2 { self.results.as_ref().and_then(|g| self.ui.scrolls.get(&g.sid)).map_or(0.0, |s| (s.pos / 60.0).clamp(0.0, 1.0)) } else { 1.0 };
        self.ui.top_edge(top + 6.0 + 98.0 * rest);
        self.ui.bottom_edge(150.0);
        for i in 0..=n {
            let own = if i == 0 { 1.0 } else { stack[i - 1].x.x.clamp(0.0, 1.0) };
            let up = above(i, &stack);
            let a = own * (1.0 - up);
            if a <= 0.01 {
                continue;
            }
            let keep = self.ui.hits.len();
            self.ui.cv.save();
            self.ui.cv.fade(ease(a * 1.6 - 0.6) * (1.0 - veil));
            self.ui.cv.translate((1.0 - own) * 60.0 - up * 30.0, 0.0);
            self.layer_chrome(i, &mut stack);
            self.ui.cv.restore();
            if up > 0.5 {
                self.ui.hits.truncate(keep);
            }
        }
        // Pages opened while drawing? None are, so the stack goes back as it was.
        self.stacks[tab] = stack;
        self.ui.cv.save();
        self.ui.cv.fade(1.0 - veil);
        self.draw_bar();
        self.ui.cv.restore();
    }
    fn layer_content(&mut self, i: usize, stack: &mut [Nav]) {
        if i == 0 {
            return match self.tab {
                0 => self.library_content(),
                1 => self.collections_content(),
                _ => self.search_content(),
            };
        }
        let id = stack[i - 1].id * 16;
        match &mut stack[i - 1].page {
            Page::Grid(g) => {
                let top = self.ui.inset.top + 108.0;
                self.draw_grid(g, top, 150.0);
            }
            Page::Other(g) => {
                let g = g.clone();
                self.page_content(&g, id);
            }
        }
    }
    fn layer_chrome(&mut self, i: usize, stack: &mut [Nav]) {
        if i == 0 {
            return match self.tab {
                0 => self.library_chrome(),
                1 => self.collections_chrome(),
                _ => {}
            };
        }
        match &mut stack[i - 1].page {
            Page::Grid(g) => self.grid_chrome(g),
            Page::Other(g) => {
                let g = g.clone();
                self.page_chrome(&g);
            }
        }
    }

    fn draw_welcome(&mut self) {
        let s = self.ui.cv.screen();
        let (l, d, b) = (self.ui.th.label, self.ui.th.dim, self.ui.th.blue);
        let y = s.h * 0.36;
        self.ui.cv.icon("photo_fill_on_rectangle_fill", s.cx(), y - 70.0, 84.0, b);
        self.ui.cv.label("Lumina Photos", s.cx(), y + 14.0, 30.0, 700, l, Align::Center);
        let t = tr("Allow access to see your photos and videos. Everything stays on this phone; the app has no internet permission.", "Izinkan akses untuk melihat foto dan video Anda. Semuanya tetap di ponsel ini; aplikasi tidak punya izin internet.");
        self.ui.cv.paragraph(t, rect(40.0, y + 44.0, s.w - 80.0, 120.0), 16.0, 400, d, Align::Center, 6);
        let r = rect(40.0, s.h - self.ui.inset.bottom - 90.0, s.w - 80.0, 54.0);
        let h = self.ui.held(&Act::Access);
        self.ui.cv.rrect(r.inset(h * 2.0), 27.0, b);
        self.ui.cv.label(tr("Allow Access", "Izinkan Akses"), r.cx(), r.cy(), 17.0, 600, Color::WHITE, Align::Center);
        self.ui.tap(r, Act::Access);
    }

    // --------------------------------------------------------------------- library
    fn library_content(&mut self) {
        let z = self.ui.run(&mut self.zone_x);
        let s = self.ui.cv.screen();
        for k in 0..3 {
            let d = z - k as f32;
            if d.abs() >= 0.98 {
                continue;
            }
            self.ui.hits.clear();
            self.ui.cv.save();
            // Going finer zooms in, going coarser zooms out.
            self.ui.cv.zoom(s.cx(), s.cy(), 1.0 + d * 0.22);
            self.ui.cv.fade(1.0 - ease(d.abs() * 1.25));
            match k {
                0 => self.years_content(),
                1 => self.months_content(),
                _ => {
                    let mut g = self.library.take().unwrap();
                    let top = self.ui.inset.top + 104.0;
                    self.draw_grid(&mut g, top, 160.0);
                    self.library = Some(g);
                }
            }
            self.ui.cv.restore();
        }
        // The compact bar appears once the grid is scrolled away from the newest photos.
        if self.sel.is_none() {
            if let Some(sc) = self.ui.scrolls.get(&1) {
                let from_end = sc.max - sc.pos;
                let moved = sc.pos - self.last_pos;
                self.last_pos = sc.pos;
                if self.zone != 2 || (from_end > 160.0 && moved < -0.5) {
                    self.bar.to = 1.0;
                } else if from_end < 40.0 {
                    self.bar.to = 0.0;
                }
            }
        }
    }
    fn library_chrome(&mut self) {
        let top = self.ui.inset.top;
        let l = self.ui.th.label;
        let w = self.ui.cv.w;
        let sx = self.ui.run(&mut self.sel_x);
        self.sel_x.to = self.sel.is_some() as u8 as f32;
        let compact = self.bar.t();
        // Title: "Library" at rest, the visible dates while browsing.
        let span = self.library.as_ref().and_then(|g| self.visible_span(g));
        let when = match (self.zone, span) {
            (2, Some((a, b))) => util::span_short(a, b, self.lib.offset),
            (2, None) => String::new(),
            (1, _) => tr("Months", "Bulan").into(),
            _ => tr("Years", "Tahun").into(),
        };
        let name = tr("Library", "Perpustakaan");
        let picked = self.sel.as_ref().map_or(0, |s| s.len());
        let title = if sx > 0.5 { self.picked_text(picked) } else if compact > 0.5 { when.clone() } else { name.to_owned() };
        let room = w - PAD * 2.0 - lerp(150.0, 160.0, sx);
        let size = if compact > 0.5 || sx > 0.5 { 22.0 } else { 32.0 };
        self.ui.cv.label_fit(&title, PAD, top + 26.0, size, 700, l, room);
        let sub = if self.filter.active() { tr("Filtered", "Difilter").to_owned() } else if compact > 0.5 || sx > 0.5 { count_text(self.cache.total.0, self.cache.total.1) } else { when };
        self.ui.cv.label_max(&sub, PAD, top + 52.0, 13.5, 600, l.a(0.78), Align::Left, room);
        if self.zone == 2 {
            self.select_buttons(top + 30.0, Act::Menu(M::Filter), "line_horizontal_3_decrease", self.filter.active() || self.filter.by_added);
        }
        self.draw_scrubber();
    }
    pub fn picked_text(&self, n: usize) -> String {
        if n == 0 { tr("Select Items", "Pilih Item").into() } else { format!("{} {}", util::count(n), tr("Selected", "Dipilih")) }
    }
    /// Right side of a grid header: [menu][Select], or [All][x] while selecting.
    pub fn select_buttons(&mut self, cy: f32, menu: Act, icon: &'static str, lit: bool) {
        let w = self.ui.cv.w;
        let l = self.ui.th.label;
        if self.sel.is_some() {
            let r = rect(w - 16.0 - 44.0 - 8.0 - 78.0, cy - 22.0, 78.0, 44.0);
            self.ui.glass_button(r, Act::SelectAll);
            self.ui.cv.label(tr("All", "Semua"), r.cx(), r.cy(), 16.0, 600, l, Align::Center);
            self.ui.round_icon(w - 38.0, cy, 44.0, "xmark", 19.0, l, Act::Select(false));
        } else {
            let tw = self.ui.cv.measure(tr("Select", "Pilih"), 16.0, 600) + 32.0;
            let r = rect(w - 16.0 - tw, cy - 22.0, tw, 44.0);
            self.ui.glass_button(r, Act::Select(true));
            self.ui.cv.label(tr("Select", "Pilih"), r.cx(), r.cy(), 16.0, 600, l, Align::Center);
            let c = if lit { self.ui.th.blue } else { l };
            self.ui.round_icon(r.x - 8.0 - 22.0, cy, 44.0, icon, 21.0, c, menu);
        }
    }
    fn draw_scrubber(&mut self) {
        let Some(s) = self.ui.scrolls.get(&1).copied() else { return };
        let h = self.ui.cv.h;
        if self.zone != 2 || self.sel.is_some() || s.max < h * 4.0 {
            return;
        }
        let dragging = self.touch.mode == Mode::Drag(D_SCRUB);
        self.scrub.to = (dragging || s.vel.abs() > 900.0 || (self.scrub.to > 0.0 && s.vel.abs() > 60.0)) as u8 as f32;
        let t = self.ui.run(&mut self.scrub).clamp(0.0, 1.0);
        if t < 0.02 {
            return;
        }
        let (top, len) = (self.ui.inset.top + 70.0, h - self.ui.inset.top - 210.0);
        let y = top + (s.pos / s.max).clamp(0.0, 1.0) * (len - 44.0);
        let w = self.ui.cv.w;
        let r = rect(w - 40.0 + (1.0 - t) * 60.0, y, 34.0, 44.0);
        let g = self.ui.pane(r, 17.0);
        self.ui.cv.glass(g);
        let l = self.ui.th.label;
        self.ui.cv.icon("chevron_up", r.cx(), r.cy() - 9.0, 11.0, l);
        self.ui.cv.icon("chevron_down", r.cx(), r.cy() + 9.0, 11.0, l);
        self.ui.hit(r.inset(-14.0), What::Drag(D_SCRUB, Axis::Any));
        self.ui.hit(r.inset(-14.0), What::Tap(Act::Nothing));
    }

    fn years_content(&mut self) {
        let w = self.ui.cv.w;
        let (top, ch) = (self.ui.inset.top + 96.0, 226.0);
        let years = std::mem::take(&mut self.cache.years);
        let content = top + years.len() as f32 * (ch + 14.0) + 150.0;
        let pos = self.zone_scroll(2, content);
        for (i, (y, cover, n)) in years.iter().enumerate() {
            let r = rect(16.0, top + i as f32 * (ch + 14.0) - pos, w - 32.0, ch);
            self.cover(*cover, r, 26.0, &y.to_string(), &format!("{} {}", util::count(*n), tr("items", "item")), 34.0, Act::ZoneTo(1, *y as i64 * 12));
        }
        self.cache.years = years;
    }
    fn month_height(m: &Month) -> f32 {
        62.0 + 236.0 + if m.days.len() > 1 { 6.0 + 116.0 } else { 0.0 } + 20.0
    }
    fn months_content(&mut self) {
        let w = self.ui.cv.w;
        let months = std::mem::take(&mut self.cache.months);
        let mut y = self.ui.inset.top + 84.0;
        let content = y + months.iter().map(Self::month_height).sum::<f32>() + 150.0;
        let pos = self.zone_scroll(3, content);
        let (l, d) = (self.ui.th.label, self.ui.th.dim);
        for m in &months {
            let hgt = Self::month_height(m);
            let y0 = y - pos;
            y += hgt;
            if y0 > self.ui.cv.h * 1.5 || y0 + hgt < -self.ui.cv.h * 0.5 {
                continue;
            }
            self.ui.cv.label(&format!("{} {}", util::month(m.m), m.y), PAD, y0 + 26.0, 24.0, 700, l, Align::Left);
            self.ui.cv.label_max(&m.place, PAD, y0 + 48.0, 13.5, 600, d, Align::Left, w - 60.0);
            let day = |d: &(i64, u64, usize)| {
                let ms = d.0 * DAY - self.lib.offset;
                (util::date(ms, self.lib.offset).d.to_string(), Act::ZoneTo(2, ms))
            };
            let items: Vec<(u64, (String, Act))> = m.days.iter().map(|d| (d.1, day(d))).collect();
            let (cover, (t, a)) = &items[0];
            self.cover(*cover, rect(16.0, y0 + 62.0, w - 32.0, 236.0), 24.0, t, "", 24.0, a.clone());
            let small = &items[1..];
            let cw = (w - 32.0 - 6.0 * (small.len().max(1) - 1) as f32) / small.len().max(1) as f32;
            for (k, (cover, (t, a))) in small.iter().enumerate() {
                self.cover(*cover, rect(16.0 + k as f32 * (cw + 6.0), y0 + 62.0 + 242.0, cw, 116.0), 18.0, t, "", 18.0, a.clone());
            }
        }
        self.cache.months = months;
    }
    /// Opens at the newest end the first time.
    fn zone_scroll(&mut self, id: u32, content: f32) -> f32 {
        let new = !self.ui.scrolls.contains_key(&id);
        let area = self.ui.cv.screen();
        let p = self.ui.scroll(id, area, content, false);
        if new {
            let s = self.ui.scrolls.get_mut(&id).unwrap();
            s.jump(f32::MAX);
            return s.pos;
        }
        p
    }
    pub fn zone_to(&mut self, z: usize, key: i64) {
        self.act(Act::Zone(z));
        if z == 1 {
            let mut y = 0.0;
            for m in &self.cache.months {
                if m.y as i64 * 12 + m.m as i64 > key {
                    break;
                }
                y += Self::month_height(m);
            }
            let total: f32 = self.cache.months.iter().map(Self::month_height).sum();
            let s = self.ui.scrolls.entry(3).or_default();
            s.max = (total + self.ui.inset.top + 84.0 + 150.0 - self.ui.cv.h).max(0.0);
            s.jump(y);
        } else {
            self.library_to(key);
        }
        self.bar.to = 1.0;
    }

    /// A picture card with a title, slightly deeper than the page: the image drifts as it scrolls.
    #[allow(clippy::too_many_arguments)]
    pub fn cover(&mut self, id: u64, r: Rect, radius: f32, title: &str, sub: &str, size: f32, act: Act) {
        let s = self.ui.cv.screen();
        if r.y > s.h * 1.4 || r.bottom() < -s.h * 0.4 || r.x > s.w * 1.6 || r.right() < -s.w * 0.6 {
            return;
        }
        let held = self.ui.held(&act);
        let r = r.inset(held * r.w.min(r.h) * 0.018);
        if let Some(m) = self.lib.get(id) {
            let mut uv = uv_crop(m.aspect(), &r);
            let (uw, uh) = (uv[2] - uv[0], uv[3] - uv[1]);
            let k = 0.06;
            let (px, py) = (((r.cx() - s.cx()) / s.w).clamp(-1.0, 1.0), ((r.cy() - s.cy()) / s.h).clamp(-1.0, 1.0));
            uv = [uv[0] + uw * k * (1.0 + px), uv[1] + uh * k * (1.0 + py * 0.6), uv[2] - uw * k * (1.0 - px), uv[3] - uh * k * (1.0 - py * 0.6)];
            self.ui.thumb_uv(m, r, radius, uv, Color::WHITE);
        } else {
            self.ui.cv.rrect(r, radius, self.ui.th.hole);
        }
        if !title.is_empty() {
            let gh = (size * 3.4).min(r.h);
            let g = rect(r.x, r.bottom() - gh, r.w, gh);
            self.ui.cv.save();
            self.ui.cv.clip(r, radius);
            self.ui.cv.gradient(g, 0.0, Color::BLACK.a(0.0), Color::BLACK.a(0.52), false);
            self.ui.cv.restore();
            let pad = (radius * 0.62).max(10.0);
            let base = r.bottom() - pad - if sub.is_empty() { size * 0.45 } else { size * 0.45 + 17.0 };
            self.ui.cv.label_max(title, r.x + pad, base, size, 700, Color::WHITE, Align::Left, r.w - pad * 2.0);
            if !sub.is_empty() {
                self.ui.cv.label_max(sub, r.x + pad, r.bottom() - pad - 5.0, 13.0, 600, Color::WHITE.a(0.85), Align::Left, r.w - pad * 2.0);
            }
        }
        self.ui.tap(r, act);
    }

    // ----------------------------------------------------------------- collections
    fn collections_chrome(&mut self) {
        let top = self.ui.inset.top;
        let (w, l) = (self.ui.cv.w, self.ui.th.label);
        self.ui.cv.label(tr("Collections", "Koleksi"), PAD, top + 30.0, 32.0, 700, l, Align::Left);
        self.ui.round_icon(w - 38.0, top + 30.0, 44.0, "gear", 22.0, l, Act::Go(Box::new(Go::Settings)));
        self.ui.round_icon(w - 38.0 - 52.0, top + 30.0, 44.0, "slider_horizontal_3", 21.0, l, Act::Go(Box::new(Go::Customize)));
    }
    fn section_title(&mut self, id: &'static str, title: &str, y: f32, go: Option<Go>) -> bool {
        let folded = self.lib.user.collapsed.contains(id);
        let (w, l, f) = (self.ui.cv.w, self.ui.th.label, self.ui.th.faint);
        let tw = self.ui.cv.label(title, PAD, y + 14.0, 21.0, 700, l, Align::Left);
        if let Some(g) = go {
            self.ui.cv.icon("chevron_right", PAD + tw + 12.0, y + 14.5, 13.0, f);
            self.ui.tap(rect(PAD, y - 6.0, tw + 30.0, 40.0), Act::Go(Box::new(g)));
        }
        self.ui.cv.icon(if folded { "chevron_down" } else { "chevron_up" }, w - PAD - 8.0, y + 14.0, 13.0, f);
        self.ui.tap(rect(w - 60.0, y - 6.0, 60.0, 40.0), Act::Fold(id));
        !folded
    }
    fn collections_content(&mut self) {
        let s = self.ui.cv.screen();
        let h = self.heights.get(&10).copied().unwrap_or(4000.0);
        let pos = self.ui.scroll(10, s, h, false);
        let y0 = self.ui.inset.top + 82.0 - pos;
        let mut y = y0;
        for id in self.sections() {
            if self.lib.user.off.contains(id) {
                continue;
            }
            let info = SECTIONS.iter().find(|x| x.0 == id).unwrap();
            let title = tr(info.1, info.2);
            y += match id {
                "memories" => self.sec_memories(id, title, y),
                "pinned" => self.sec_pinned(id, title, y),
                "albums" => self.sec_albums(id, title, y),
                "shared" => self.sec_shared(id, title, y),
                "people" => self.sec_people(id, title, y),
                "trips" => self.sec_trips(id, title, y),
                "days" => self.sec_days(id, title, y),
                "types" => self.sec_types(id, title, y),
                _ => self.sec_utils(id, title, y),
            };
        }
        self.heights.insert(10, y - y0 + self.ui.inset.top + 82.0 + 140.0);
    }
    /// A sideways shelf of `n` cards; calls `f` with each visible card's frame.
    pub fn shelf(&mut self, id: u32, y: f32, n: usize, w: f32, h: f32, gap: f32, mut f: impl FnMut(&mut App, usize, Rect)) {
        let sw = self.ui.cv.w;
        if y > self.ui.cv.h * 1.5 || y + h < -self.ui.cv.h * 0.5 {
            return;
        }
        let pos = self.ui.scroll(id, rect(0.0, y, sw, h), PAD * 2.0 + n as f32 * (w + gap) - gap, true);
        for i in 0..n {
            let r = rect(PAD + i as f32 * (w + gap) - pos, y, w, h);
            if r.right() > -w && r.x < sw + w {
                f(self, i, r);
            }
        }
    }
    fn sec_memories(&mut self, id: &'static str, title: &str, y: f32) -> f32 {
        let v = std::mem::take(&mut self.cache.memories);
        let mut used = 0.0;
        if !v.is_empty() {
            used = 58.0;
            if self.section_title(id, title, y, Some(Go::Memories)) {
                self.shelf(11, y + 42.0, v.len().min(12), 272.0, 336.0, 12.0, |a, i, r| {
                    let m = &v[i];
                    a.cover(m.cover, r, 28.0, &m.title, &m.sub, 25.0, Act::Show(ShowAct::Start(Box::new(m.clone()))));
                    a.ui.cv.icon("play_fill", r.right() - 26.0, r.y + 26.0, 17.0, Color::WHITE.a(0.92));
                });
                used += 336.0 + 16.0;
            }
        }
        self.cache.memories = v;
        used
    }
    fn sec_pinned(&mut self, id: &'static str, title: &str, y: f32) -> f32 {
        if !self.section_title(id, title, y, None) {
            return 58.0;
        }
        let pins = [Source::Favorites, Source::Recent, Source::CapturedByMe, Source::Videos, Source::Screenshots, Source::Edited];
        let icons = ["heart_fill", "arrow_down_circle", "camera", "videocam_fill", "viewfinder", "slider_horizontal_3"];
        self.shelf(12, y + 42.0, pins.len(), 148.0, 148.0, 10.0, |a, i, r| {
            let ids = a.lib.list(&pins[i], &Filter::default());
            let act = Act::Go(Box::new(Go::Grid(pins[i].clone())));
            match ids.last() {
                Some(c) => a.cover(*c, r, 22.0, &a.lib.title(&pins[i]), "", 16.0, act),
                None => {
                    let (card, l) = (a.ui.th.card, a.ui.th.label);
                    a.ui.cv.rrect(r, 22.0, card);
                    a.ui.cv.label_max(&a.lib.title(&pins[i]), r.x + 13.0, r.bottom() - 21.0, 16.0, 700, l, Align::Left, r.w - 26.0);
                    a.ui.tap(r, act);
                }
            }
            let c = if ids.is_empty() { a.ui.th.dim } else { Color::WHITE };
            a.ui.cv.icon(icons[i], r.x + 22.0, r.y + 22.0, 17.0, c);
        });
        58.0 + 148.0 + 16.0
    }
    fn sec_albums(&mut self, id: &'static str, title: &str, y: f32) -> f32 {
        if !self.section_title(id, title, y, Some(Go::Albums)) {
            return 58.0;
        }
        let v = self.album_cards();
        self.shelf(13, y + 42.0, v.len(), 164.0, 206.0, 12.0, |a, i, r| a.album_card(&v[i], r));
        58.0 + 206.0 + 14.0
    }
    fn sec_shared(&mut self, id: &'static str, title: &str, y: f32) -> f32 {
        if !self.section_title(id, title, y, Some(Go::Shared)) {
            return 58.0;
        }
        let v = self.shared_cards();
        if v.is_empty() {
            return 58.0 + self.row_card(y + 42.0, "person_2", tr("New Shared Album…", "Album Bersama Baru…"), "", Act::Ask(Ask::NewShared)) + 14.0;
        }
        self.shelf(18, y + 42.0, v.len(), 164.0, 206.0, 12.0, |a, i, r| a.album_card(&v[i], r));
        58.0 + 206.0 + 14.0
    }
    pub fn shared_cards(&self) -> Vec<(Source, Option<u64>, usize)> {
        self.lib.shared.iter().map(|a| {
            let s = Source::Shared(a.0, Default::default());
            let ids = self.lib.list(&s, &Filter::default());
            (s, ids.last().copied(), ids.len())
        }).collect()
    }
    /// User albums first, then device folders: (source, cover, count).
    pub fn album_cards(&self) -> Vec<(Source, Option<u64>, usize)> {
        let mut v: Vec<(Source, Option<u64>, usize)> = self.lib.user.albums.iter().map(|a| {
            let s = Source::Album(a.id);
            let ids = self.lib.list(&s, &Filter::default());
            (s, ids.first().copied(), ids.len())
        }).collect();
        v.extend(self.cache.folders.iter().map(|(n, c, k)| (Source::Folder(n.clone()), Some(*c), *k)));
        v
    }
    pub fn album_card(&mut self, c: &(Source, Option<u64>, usize), r: Rect) {
        let img = rect(r.x, r.y, r.w, r.w);
        let act = Act::Go(Box::new(Go::Grid(c.0.clone())));
        let (l, d) = (self.ui.th.label, self.ui.th.dim);
        match c.1 {
            Some(id) => self.cover(id, img, 22.0, "", "", 0.0, act.clone()),
            None => {
                let card = self.ui.th.card;
                self.ui.cv.rrect(img, 22.0, card);
                self.ui.cv.icon("rectangle_stack", img.cx(), img.cy(), 38.0, d.a(0.3));
            }
        }
        self.ui.cv.label_max(&self.lib.title(&c.0), r.x + 2.0, img.bottom() + 15.0, 15.0, 600, l, Align::Left, r.w - 4.0);
        self.ui.cv.label(&util::count(c.2), r.x + 2.0, img.bottom() + 33.0, 13.0, 400, d, Align::Left);
        self.ui.hit(r, if let Source::Album(a) = c.0 { What::Hold(act, Act::Menu(M::Album(a))) } else { What::Tap(act) });
    }
    fn sec_people(&mut self, id: &'static str, title: &str, y: f32) -> f32 {
        let v = std::mem::take(&mut self.cache.people);
        let mut used = 58.0;
        if self.section_title(id, title, y, Some(Go::People)) {
            if v.is_empty() {
                let d = self.ui.th.dim;
                let t = if self.lib.user.no_index { tr("Photo Recognition is off. Turn it on in Settings to find people.", "Pengenalan Foto mati. Nyalakan di Setelan untuk menemukan orang.").into() } else if self.indexer.left() > 0 { self.index_text() } else { tr("People appear here once they are in a few photos.", "Orang akan muncul di sini setelah ada di beberapa foto.").into() };
                let w = self.ui.cv.w;
                used += 14.0 + self.ui.cv.paragraph(&t, rect(PAD, y + 44.0, w - 40.0, 60.0), 14.5, 400, d, Align::Left, 3);
            } else {
                self.shelf(14, y + 42.0, v.len().min(20), 104.0, 132.0, 12.0, |a, i, r| a.person_card(&v[i], r));
                used += 132.0 + 14.0;
            }
        }
        self.cache.people = v;
        used
    }
    pub fn index_text(&self) -> String {
        let (l, t) = (self.indexer.left(), self.lib.all.len().max(1));
        format!("{} {}%", tr("Looking through your photos on this phone…", "Mengenali foto Anda di ponsel ini…"), 100 * t.saturating_sub(l) / t)
    }
    pub fn person_card(&mut self, p: &(u32, u64, [f32; 4], usize), r: Rect) {
        let c = rect(r.x, r.y, r.w, r.w);
        self.face(p.1, p.2, c, c.w / 2.0);
        let name = self.lib.user.people.get(&p.0).cloned();
        let l = if name.is_some() { self.ui.th.label } else { self.ui.th.dim };
        self.ui.cv.label_max(name.as_deref().unwrap_or(tr("Add Name", "Beri Nama")), c.cx(), c.bottom() + 16.0, 14.0, 600, l, Align::Center, r.w);
        self.ui.hit(r, What::Hold(Act::Go(Box::new(Go::Grid(Source::Person(p.0)))), Act::Menu(M::Person(p.0))));
    }
    /// The area around a face, square.
    pub fn face(&mut self, id: u64, f: [f32; 4], r: Rect, radius: f32) {
        let Some(m) = self.lib.get(id) else { return };
        let a = m.aspect();
        // Work in units of image height so the crop stays square.
        let size = (f[3].max(f[2] * a) * 1.9).min(a.min(1.0));
        let (cx, cy) = ((f[0] + f[2] / 2.0) * a, f[1] + f[3] * 0.46);
        let x = (cx - size / 2.0).clamp(0.0, a - size);
        let y = (cy - size / 2.0).clamp(0.0, 1.0 - size);
        self.ui.thumb_uv(m, r, radius, [x / a, y, (x + size) / a, y + size], Color::WHITE);
    }
    fn sec_trips(&mut self, id: &'static str, title: &str, y: f32) -> f32 {
        let v = std::mem::take(&mut self.cache.trips);
        let mut used = 0.0;
        if !v.is_empty() {
            used = 58.0;
            if self.section_title(id, title, y, Some(Go::Trips)) {
                self.shelf(15, y + 42.0, v.len(), 272.0, 180.0, 12.0, |a, i, r| {
                    a.cover(v[i].cover, r, 24.0, &v[i].title, &v[i].sub, 20.0, Act::Go(Box::new(Go::Grid(Source::Moment(v[i].clone())))));
                });
                used += 180.0 + 16.0;
            }
        }
        self.cache.trips = v;
        used
    }
    fn sec_days(&mut self, id: &'static str, title: &str, y: f32) -> f32 {
        let v = std::mem::take(&mut self.cache.days);
        let mut used = 0.0;
        if !v.is_empty() {
            used = 58.0;
            if self.section_title(id, title, y, None) {
                self.shelf(16, y + 42.0, v.len(), 148.0, 190.0, 10.0, |a, i, r| {
                    let s = Source::Day(v[i].0);
                    a.cover(v[i].1, r, 22.0, &a.lib.title(&s), &util::count(v[i].2), 17.0, Act::Go(Box::new(Go::Grid(s))));
                });
                used += 190.0 + 16.0;
            }
        }
        self.cache.days = v;
        used
    }
    fn sec_types(&mut self, id: &'static str, title: &str, y: f32) -> f32 {
        if !self.section_title(id, title, y, None) {
            return 58.0;
        }
        let rows: Vec<(&'static str, Source, &str)> = [
            ("videocam", Source::Videos, "videos"), ("person_crop_rectangle", Source::Selfies, "selfies"), ("smallcircle_circle", Source::Live, "live"), ("cube", Source::Portraits, "portrait"), ("rectangle_stack", Source::Panoramas, "pano"),
            ("timelapse", Source::LongVideos, "long"), ("viewfinder", Source::Screenshots, "shots"), ("square_stack_3d_up", Source::Animated, "anim"), ("camera_filters", Source::Raw, "raw"),
        ].into_iter().filter(|r| self.cache.counts.get(r.2).is_some_and(|n| *n > 0)).collect();
        58.0 + self.list(y + 40.0, &rows) + 16.0
    }
    fn sec_utils(&mut self, id: &'static str, title: &str, y: f32) -> f32 {
        if !self.section_title(id, title, y, None) {
            return 58.0;
        }
        let rows = [
            ("arrow_down_circle", Source::Recent, "recent"), ("slider_horizontal_3", Source::Edited, "edited"), ("doc_text", Source::Documents, "docs"), ("creditcard", Source::Identity, "ident"), ("square_arrow_down", Source::Imports, "imports"),
            ("eye_slash", Source::Hidden, "hidden"), ("trash", Source::Trash, "trash"),
        ];
        // Shown once there is one.
        let rows: Vec<_> = rows.into_iter().filter(|r| r.2 != "ident" || self.cache.counts.get("ident").is_some_and(|n| *n > 0)).collect();
        let mut h = self.list(y + 40.0, &rows) + 10.0;
        let n: usize = self.cache.dups.len();
        h += self.row_card(y + 40.0 + h, "square_on_square", tr("Duplicates", "Duplikat"), &util::count(n), Act::Go(Box::new(Go::Duplicates)));
        58.0 + h + 16.0
    }
    fn list(&mut self, y: f32, rows: &[(&'static str, Source, &str)]) -> f32 {
        let w = self.ui.cv.w;
        let h = rows.len() as f32 * 50.0;
        let card = self.ui.th.card;
        self.ui.cv.rrect(rect(16.0, y, w - 32.0, h), 24.0, card);
        for (i, (icon, s, k)) in rows.iter().enumerate() {
            let n = self.cache.counts.get(k).copied().unwrap_or(0);
            // A locked page does not give away its size.
            let lock = s.private() && !self.unlocked;
            let v = if lock { String::new() } else { util::count(n) };
            self.row(rect(16.0, y + i as f32 * 50.0, w - 32.0, 50.0), icon, &self.lib.title(s), &v, i + 1 < rows.len(), Act::Go(Box::new(Go::Grid(s.clone()))));
            if lock {
                let f = self.ui.th.faint;
                self.ui.cv.icon("lock_fill", w - 62.0, y + i as f32 * 50.0 + 25.0, 15.0, f);
            }
        }
        h
    }
    pub fn row_card(&mut self, y: f32, icon: &'static str, title: &str, value: &str, act: Act) -> f32 {
        let w = self.ui.cv.w;
        self.row_card_at(16.0, y, w - 32.0, icon, title, value, act)
    }
    pub fn row_card_at(&mut self, x: f32, y: f32, w: f32, icon: &'static str, title: &str, value: &str, act: Act) -> f32 {
        let card = self.ui.th.card;
        let r = rect(x, y, w, 50.0);
        self.ui.cv.rrect(r, 22.0, card);
        self.row(r, icon, title, value, false, act);
        50.0
    }
    pub fn row(&mut self, r: Rect, icon: &'static str, title: &str, value: &str, sep: bool, act: Act) {
        let (l, d, f, b) = (self.ui.th.label, self.ui.th.dim, self.ui.th.faint, self.ui.th.blue);
        let h = self.ui.held(&act);
        if h > 0.0 {
            self.ui.cv.rrect(r.inset(4.0), 20.0, l.a(0.07 * h.min(1.0)));
        }
        self.ui.cv.icon(icon, r.x + 27.0, r.cy(), 21.0, b);
        let vw = self.ui.cv.label(value, r.right() - 34.0, r.cy(), 16.0, 400, d, Align::Right);
        self.ui.cv.label_max(title, r.x + 52.0, r.cy(), 16.5, 400, l, Align::Left, r.w - 100.0 - vw);
        self.ui.cv.icon("chevron_right", r.right() - 19.0, r.cy(), 13.0, f);
        if sep {
            let c = self.ui.th.sep;
            self.ui.cv.fill(rect(r.x + 52.0, r.bottom() - 0.5, r.w - 68.0, 0.5), c);
        }
        self.ui.tap(r, act);
    }

    // ------------------------------------------------------------------ bottom bar
    pub fn draw_bar(&mut self) {
        let (w, h) = (self.ui.cv.w, self.ui.cv.h);
        let base = h - self.ui.inset.bottom.max(12.0) - 4.0;
        let sx = self.sel_x.t();
        if self.sel.is_some() || sx > 0.02 {
            self.selection_bar(base, sx);
        }
        if sx > 0.98 {
            return;
        }
        let compact = if self.tab == 0 && self.stacks[0].is_empty() { self.bar.to } else { 0.0 };
        if self.bar.to != compact {
            self.bar.to = compact;
        }
        let t = self.ui.run(&mut self.bar).clamp(-0.05, 1.1);
        let f = self.ui.run(&mut self.find).clamp(-0.02, 1.04);
        let (l, dim, blue) = (self.ui.th.label, self.ui.th.dim, self.ui.th.blue);
        let keep = self.ui.hits.len();
        self.ui.cv.save();
        self.ui.cv.translate(0.0, sx * 110.0);
        self.ui.cv.fade(1.0 - sx);

        let small = t.max(f);
        let bh = lerp(BAR_H, 50.0, small);
        let cy = base - BAR_H / 2.0 - self.kb.x.max(0.0) + if self.kb.x > 1.0 { 18.0 } else { 0.0 };
        let m = 20.0;
        let names = [tr("Library", "Perpustakaan"), tr("Collections", "Koleksi")];
        let slot = 102.0;
        let full = slot * 2.0 + 8.0;
        let left = rect(m, cy - bh / 2.0, lerp(full, 50.0, small), bh);
        // Middle: Years / Months / All, or the search field; both grow out of their neighbour.
        let mid_w = (w - m * 2.0 - 100.0 - 24.0).min(236.0);
        let mid = rect(w / 2.0 - mid_w / 2.0, cy - 25.0, mid_w, 50.0);
        let mut g = self.ui.pane(left, bh / 2.0);
        if t > 0.01 {
            let from = rect(left.x, left.y, left.w * 0.8, left.h);
            let r = from.lerp(&mid, t);
            g.other = Some((r, r.h / 2.0));
            g.melt = 26.0 * (1.0 - t).max(0.0) + 0.5;
        }
        self.ui.cv.glass(g);
        let search = rect(lerp(w - m - bh, m + 58.0, f), cy - bh / 2.0, lerp(bh, w - m * 2.0 - 58.0, f), bh);
        self.ui.cv.save();
        self.ui.glass_button(search, if self.tab == 2 { Act::Tab(2) } else { Act::Tab(2) });
        self.ui.cv.restore();

        // Tabs.
        let ta = (1.0 - small * 2.2).clamp(0.0, 1.0);
        if ta > 0.0 {
            let x = self.ui.run(&mut self.tab_x);
            let lens = self.ui.run(&mut self.tab_lens).clamp(0.0, 1.2);
            let pill = rect(left.x + 4.0 + x * slot, left.y + 4.0, slot, bh - 8.0);
            self.ui.cv.save();
            self.ui.cv.fade(ta);
            let p = if self.ui.th.dark { Color::WHITE.a(0.13) } else { Color::BLACK.a(0.075) };
            self.ui.cv.rrect(pill, pill.h / 2.0, p.a(1.0 - lens.min(1.0)));
            for (i, (n, icon)) in names.iter().zip([("photo_on_rectangle", "photo_fill_on_rectangle_fill"), ("rectangle_stack", "rectangle_stack_fill")]).enumerate() {
                let cx = left.x + 4.0 + slot * (i as f32 + 0.5);
                let on = 1.0 - (x - i as f32).abs().min(1.0);
                let c = l.mix(blue, on);
                self.ui.cv.icon(if on > 0.5 { icon.1 } else { icon.0 }, cx, cy - 8.0, 25.0, c);
                self.ui.cv.label(n, cx, cy + 15.5, 10.5, 600, c, Align::Center);
                if small < 0.3 {
                    self.ui.tap(rect(cx - slot / 2.0, left.y, slot, bh), Act::Tab(i));
                }
            }
            if small < 0.3 {
                self.ui.hit(left, What::Drag(D_TABS, Axis::H));
            }
            // While sliding, the marker lifts off as a clear drop of glass that magnifies the bar.
            if lens > 0.03 {
                self.ui.cv.backdrop();
                let r = pill.inset(-9.0 * lens);
                let mut g = Glass::new(r, r.h / 2.0, Color::WHITE.a(0.03));
                (g.blur, g.refract, g.bezel, g.alpha) = (0.0, 24.0, 17.0, lens.min(1.0));
                g.shadow = 0.10;
                self.ui.cv.glass(g);
            }
            self.ui.cv.restore();
        }
        // Compact: back to the newest photos.
        let ca = ((small - 0.55) * 2.4).clamp(0.0, 1.0);
        if ca > 0.0 {
            self.ui.cv.save();
            self.ui.cv.fade(ca);
            let back = if f > 0.5 { self.last_tab } else { 0 };
            let icon = if back == 1 { "rectangle_stack_fill" } else { "photo_fill_on_rectangle_fill" };
            let c = if f > 0.5 { l } else { blue };
            self.ui.cv.icon(icon, left.cx(), cy, 23.0, c);
            self.ui.tap(left, Act::Tab(back));
            self.ui.cv.restore();
        }
        let za = ((t - 0.6) * 2.6).clamp(0.0, 1.0) * (1.0 - f).max(0.0);
        if za > 0.0 {
            self.ui.cv.save();
            self.ui.cv.fade(za);
            let sw = (mid.w - 8.0) / 3.0;
            let z = self.zone_x.x;
            let p = if self.ui.th.dark { Color::WHITE.a(0.15) } else { Color::BLACK.a(0.085) };
            self.ui.cv.rrect(rect(mid.x + 4.0 + z * sw, mid.y + 4.0, sw, 42.0), 21.0, p);
            for (i, n) in [tr("Years", "Tahun"), tr("Months", "Bulan"), tr("All", "Semua")].iter().enumerate() {
                let cx = mid.x + 4.0 + sw * (i as f32 + 0.5);
                self.ui.cv.label(n, cx, cy, 15.0, if i == self.zone { 700 } else { 500 }, l, Align::Center);
                self.ui.tap(rect(cx - sw / 2.0, mid.y, sw, 50.0), Act::Zone(i));
            }
            self.ui.cv.restore();
        }
        // Search button, or the field it opens into.
        let ix = lerp(search.cx(), search.x + 26.0, f.clamp(0.0, 1.0));
        self.ui.cv.icon("search", ix, cy, lerp(24.0, 19.0, f.clamp(0.0, 1.0)), if f > 0.5 { dim } else { l });
        if f > 0.4 {
            self.ui.cv.save();
            self.ui.cv.fade((f - 0.4) / 0.6);
            let x = search.x + 46.0;
            let q = self.query.clone();
            if q.is_empty() {
                self.ui.cv.label(tr("Photos, people, places…", "Foto, orang, tempat…"), x, cy, 16.5, 400, dim, Align::Left);
            }
            // Long text scrolls out on the left, keeping the caret visible.
            let room = search.w - 46.0 - 44.0;
            let tw = self.ui.cv.measure(&q, 16.5, 400);
            let off = (tw - room).max(0.0);
            self.ui.cv.save();
            self.ui.cv.clip(rect(x - 1.0, search.y, room + 4.0, bh), 0.0);
            self.ui.cv.label(&q, x - off, cy, 16.5, 400, l, Align::Left);
            self.ui.cv.restore();
            if self.typing && (self.ui.time * 1.8) as i64 % 2 == 0 {
                self.ui.cv.rrect(rect(x - off + tw + 1.0, cy - 11.0, 2.0, 22.0), 1.0, blue);
            }
            if !q.is_empty() {
                let cx = search.right() - 24.0;
                self.ui.cv.icon("xmark_circle_fill", cx, cy, 19.0, dim);
                self.ui.tap(rect(cx - 22.0, cy - 24.0, 44.0, 48.0), Act::Query(String::new()));
            }
            self.ui.cv.restore();
        }
        self.ui.cv.restore();
        if sx > 0.3 {
            self.ui.hits.truncate(keep);
        }
    }
    pub fn drag_tabs(&mut self, d: Dr) {
        match d.ph {
            Ph::Begin | Ph::Move => {
                let x = ((d.x - 24.0 - 51.0) / 102.0).clamp(-0.06, 1.06);
                self.tab_lens.to = 1.0;
                self.tab_x.to = x;
            }
            Ph::End => {
                self.tab_lens.to = 0.0;
                let t = (self.tab_x.to + d.vx * 0.0008).round().clamp(0.0, 1.0) as usize;
                self.tab_x.to = t as f32;
                if t != self.tab {
                    self.act(Act::Tab(t));
                }
            }
        }
    }

    fn selection_bar(&mut self, base: f32, t: f32) {
        let w = self.ui.cv.w;
        let (l, red) = (self.ui.th.label, self.ui.th.red);
        let cy = base - 26.0 + (1.0 - t) * 110.0;
        let any = self.sel.as_ref().is_some_and(|s| !s.is_empty());
        let c = if any { l } else { self.ui.th.faint };
        self.ui.cv.save();
        self.ui.cv.fade(t);
        let trash = matches!(self.stacks[self.tab].last(), Some(Nav { page: Page::Grid(g), .. }) if g.src == Source::Trash);
        if trash {
            let half = (w - 40.0 - 10.0) / 2.0;
            for (i, (n, o, col)) in [(tr("Recover", "Pulihkan"), Op::Restore, l), (tr("Delete", "Hapus"), Op::Delete, red)].into_iter().enumerate() {
                let r = rect(20.0 + i as f32 * (half + 10.0), cy - 26.0, half, 52.0);
                self.ui.glass_button(r, if any { Act::Op(o) } else { Act::Nothing });
                self.ui.cv.label(n, r.cx(), r.cy(), 17.0, 600, if any { col } else { c }, Align::Center);
            }
        } else {
            let act = |o: Op| if any { Act::Op(o) } else { Act::Nothing };
            self.ui.round_icon(46.0, cy, 52.0, "square_arrow_up", 23.0, c, act(Op::Share));
            self.ui.round_icon(w - 46.0, cy, 52.0, "trash", 23.0, c, act(Op::Trash));
            let pill = rect(w / 2.0 - 96.0, cy - 26.0, 192.0, 52.0);
            let g = self.ui.pane(pill, 26.0);
            self.ui.cv.glass(g);
            let items: [(&'static str, Act); 3] = [("heart", act(Op::Fav(true))), ("rectangle_stack_badge_plus", if any { Act::Menu(M::AddTo) } else { Act::Nothing }), ("ellipsis", if any { Act::Menu(M::Selected) } else { Act::Nothing })];
            for (i, (icon, a)) in items.into_iter().enumerate() {
                let r = rect(pill.x + 64.0 * i as f32, pill.y, 64.0, 52.0);
                self.ui.cv.icon(icon, r.cx(), r.cy(), 23.0 + self.ui.held(&a) * 3.0, c);
                self.ui.tap(r, a);
            }
        }
        self.ui.cv.restore();
    }
}
