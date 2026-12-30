//! Pages behind Collections, and Search.
use super::*;

const PAD: f32 = 20.0;

impl App {
    fn head(&mut self, title: &str, sub: &str, right: f32) {
        let top = self.ui.inset.top;
        let (w, l) = (self.ui.cv.w, self.ui.th.label);
        self.ui.round_icon(38.0, top + 30.0, 44.0, "chevron_left", 20.0, l, Act::Back);
        let y = if sub.is_empty() { top + 30.0 } else { top + 22.0 };
        self.ui.cv.label_fit(title, 72.0, y, 21.0, 700, l, w - 72.0 - right);
        if !sub.is_empty() {
            self.ui.cv.label_max(sub, 72.0, top + 43.0, 13.0, 600, l.a(0.78), Align::Left, w - 72.0 - right);
        }
    }
    pub fn grid_chrome(&mut self, g: &mut GridView) {
        let title = self.lib.title(&g.src);
        let videos = g.ids.iter().filter(|i| self.lib.get(**i).is_some_and(|m| m.video)).count();
        let count = count_text(g.ids.len() - videos, videos);
        let picked = self.sel.as_ref().map(|s| s.len());
        let sub = match &g.src {
            Source::Moment(m) if !m.sub.is_empty() => m.sub.clone(),
            Source::Trash => tr("Kept for 30 days", "Disimpan 30 hari").into(),
            _ => count,
        };
        let title = picked.map_or(title, |n| self.picked_text(n));
        self.head(&title, &sub, 160.0);
        self.sel_x.to = self.sel.is_some() as u8 as f32;
        self.ui.run(&mut self.sel_x);
        if !g.ids.is_empty() || self.sel.is_some() {
            let cy = self.ui.inset.top + 30.0;
            self.select_buttons(cy, Act::Menu(M::Page(g.src.clone())), "ellipsis", false);
        }
    }
    pub fn page_chrome(&mut self, g: &Go) {
        let (w, l) = (self.ui.cv.w, self.ui.th.label);
        let cy = self.ui.inset.top + 30.0;
        match g {
            Go::Albums => {
                self.head(tr("Albums", "Album"), "", 70.0);
                self.ui.round_icon(w - 38.0, cy, 44.0, "plus", 21.0, l, Act::Ask(Ask::NewAlbum));
            }
            Go::People => {
                let sub = if self.indexer.left() > 0 && !self.lib.user.no_index { self.index_text() } else { tr("Tap to open, hold to name", "Ketuk untuk membuka, tahan untuk memberi nama").into() };
                self.head(tr("People & Pets", "Orang & Hewan"), &sub, 20.0);
            }
            Go::Memories => self.head(tr("Memories", "Kenangan"), "", 20.0),
            Go::Trips => self.head(tr("Trips", "Perjalanan"), "", 20.0),
            Go::Duplicates => {
                let n = self.cache.dups.len();
                self.head(tr("Duplicates", "Duplikat"), &format!("{} {}", util::count(n), tr("groups", "kelompok")), 140.0);
                if n > 1 {
                    let t = tr("Merge All", "Gabung Semua");
                    let tw = self.ui.cv.measure(t, 15.0, 600) + 30.0;
                    let r = rect(w - 16.0 - tw, cy - 22.0, tw, 44.0);
                    self.ui.glass_button(r, Act::MergeAll);
                    self.ui.cv.label(t, r.cx(), r.cy(), 15.0, 600, l, Align::Center);
                }
            }
            Go::Settings => self.head(tr("Settings", "Pengaturan"), "", 20.0),
            Go::Shared => {
                self.head(tr("Shared Albums", "Album Bersama"), "", 70.0);
                self.ui.round_icon(w - 38.0, cy, 44.0, "plus", 21.0, l, Act::Ask(Ask::NewShared));
            }
            Go::Invite(a) => {
                let t = self.lib.title(&Source::Shared(*a, Default::default()));
                self.head(&t, tr("Invitation", "Undangan"), 20.0);
            }
            Go::Customize => self.head(tr("Customize", "Sesuaikan"), tr("Order and show sections", "Atur urutan dan bagian"), 20.0),
            Go::Grid(_) => {}
        }
    }
    pub fn page_content(&mut self, g: &Go, id: u32) {
        let s = self.ui.cv.screen();
        let h = self.heights.get(&id).copied().unwrap_or(3000.0);
        let pos = self.ui.scroll(id, s, h, false);
        let y0 = self.ui.inset.top + 78.0 - pos;
        let end = match g {
            Go::Albums => self.albums_page(y0),
            Go::People => self.people_page(y0),
            Go::Memories | Go::Trips => {
                let trips = *g == Go::Trips;
                let v = if trips { self.cache.trips.clone() } else { self.cache.memories.clone() };
                let ch = if trips { 210.0 } else { 280.0 };
                for (i, m) in v.iter().enumerate() {
                    let r = rect(16.0, y0 + i as f32 * (ch + 12.0), s.w - 32.0, ch);
                    let act = if trips { Act::Go(Box::new(Go::Grid(Source::Moment(m.clone())))) } else { Act::Show(ShowAct::Start(Box::new(m.clone()))) };
                    self.cover(m.cover, r, 28.0, &m.title, &m.sub, 27.0, act);
                }
                y0 + v.len() as f32 * (ch + 12.0)
            }
            Go::Duplicates => self.duplicates_page(y0),
            Go::Settings => self.settings_page(y0),
            Go::Customize => self.customize_page(y0),
            Go::Shared => self.shared_page(y0),
            Go::Invite(a) => self.invite_page(*a, y0),
            Go::Grid(_) => y0,
        };
        self.heights.insert(id, end - y0 + self.ui.inset.top + 78.0 + 130.0);
    }
    fn albums_page(&mut self, y0: f32) -> f32 {
        let v = self.album_cards();
        let w = (self.ui.cv.w - PAD * 2.0 - 14.0) / 2.0;
        let ch = w + 54.0;
        for (i, c) in v.iter().enumerate() {
            let r = rect(PAD + (i % 2) as f32 * (w + 14.0), y0 + (i / 2) as f32 * ch, w, w + 42.0);
            if r.bottom() > -200.0 && r.y < self.ui.cv.h + 300.0 {
                self.album_card(c, r);
            }
        }
        y0 + v.len().div_ceil(2) as f32 * ch
    }
    fn shared_page(&mut self, y0: f32) -> f32 {
        let v = self.shared_cards();
        let (w, d) = (self.ui.cv.w, self.ui.th.dim);
        if v.is_empty() {
            let t = tr("Share an album with people on your Wi-Fi. They open it in any browser, react, comment, and add photos in full resolution if you let them.", "Bagikan album ke orang di Wi-Fi Anda. Mereka membukanya di peramban apa pun, memberi reaksi, berkomentar, dan menambah foto resolusi penuh bila Anda izinkan.");
            self.ui.cv.icon("person_2", w / 2.0, y0 + 90.0, 54.0, d.a(0.4));
            return y0 + 150.0 + self.ui.cv.paragraph(t, rect(44.0, y0 + 140.0, w - 88.0, 160.0), 15.5, 400, d, Align::Center, 7);
        }
        let cw = (w - PAD * 2.0 - 14.0) / 2.0;
        let ch = cw + 54.0;
        for (i, c) in v.iter().enumerate() {
            self.album_card(c, rect(PAD + (i % 2) as f32 * (cw + 14.0), y0 + (i / 2) as f32 * ch, cw, cw + 42.0));
        }
        y0 + v.len().div_ceil(2) as f32 * ch
    }
    fn people_page(&mut self, y0: f32) -> f32 {
        let v = std::mem::take(&mut self.cache.people);
        let w = (self.ui.cv.w - PAD * 2.0 - 28.0) / 3.0;
        for (i, p) in v.iter().enumerate() {
            self.person_card(p, rect(PAD + (i % 3) as f32 * (w + 14.0), y0 + (i / 3) as f32 * (w + 42.0), w, w + 30.0));
        }
        let mut y = y0 + v.len().div_ceil(3) as f32 * (w + 42.0);
        self.cache.people = v;
        let pets = self.lib.with_label("animals");
        if !pets.is_empty() {
            let l = self.ui.th.label;
            self.ui.cv.label(tr("Pets & Animals", "Hewan"), PAD, y + 20.0, 21.0, 700, l, Align::Left);
            y += 44.0;
            self.shelf(17, y, pets.len().min(30), 104.0, 104.0, 10.0, |a, i, r| {
                let id = pets[pets.len() - 1 - i];
                a.cover(id, r, 22.0, "", "", 0.0, Act::Open(id));
            });
            y += 120.0;
        }
        y
    }
    fn duplicates_page(&mut self, y0: f32) -> f32 {
        let v = std::mem::take(&mut self.cache.dups);
        let (w, l, d, b) = (self.ui.cv.w, self.ui.th.label, self.ui.th.dim, self.ui.th.blue);
        let mut y = y0;
        if v.is_empty() {
            let t = if self.indexer.left() > 0 { self.index_text() } else { tr("No duplicates found.", "Tidak ada duplikat.").into() };
            self.ui.cv.icon("square_on_square", w / 2.0, self.ui.cv.h * 0.40, 50.0, d.a(0.35));
            self.ui.cv.label(&t, w / 2.0, self.ui.cv.h * 0.47, 16.0, 500, d, Align::Center);
        }
        for (i, g) in v.iter().enumerate() {
            if y > self.ui.cv.h * 1.5 {
                y += 236.0 * (v.len() - i) as f32;
                break;
            }
            if y > -300.0 {
                let ms: Vec<_> = g.iter().filter_map(|x| self.lib.get(*x)).map(|m| (m.id, m.taken, m.size)).collect();
                let Some(first) = ms.first() else { continue };
                self.ui.cv.label(&util::long_date(util::date(first.1, self.lib.offset)), PAD, y + 14.0, 16.0, 700, l, Align::Left);
                self.ui.cv.label(tr("Merge", "Gabung"), w - PAD, y + 14.0, 16.0, 600, b, Align::Right);
                self.ui.tap(rect(w - 110.0, y - 6.0, 110.0, 40.0), Act::MergeDup(i));
                let cw = ((w - PAD * 2.0 - 8.0) / 2.0).min(180.0);
                for (k, m) in ms.iter().take(2).enumerate() {
                    let r = rect(PAD + k as f32 * (cw + 8.0), y + 34.0, cw, 160.0);
                    self.cells.push((m.0, r));
                    self.cover(m.0, r, 18.0, "", "", 0.0, Act::Open(m.0));
                    self.ui.cv.label(&util::bytes(m.2), r.x + 4.0, r.bottom() + 14.0, 12.5, 500, d, Align::Left);
                }
                if ms.len() > 2 {
                    self.ui.cv.label(&format!("+{}", ms.len() - 2), w - PAD, y + 208.0, 12.5, 600, d, Align::Right);
                }
            }
            y += 236.0;
        }
        self.cache.dups = v;
        y
    }

    pub fn setting(&mut self, y: f32, title: &str, sub: &str, on: bool, act: Act) -> f32 {
        let (w, l, d, card) = (self.ui.cv.w, self.ui.th.label, self.ui.th.dim, self.ui.th.card);
        let r = rect(16.0, y, w - 32.0, 0.0);
        let sh = if sub.is_empty() { 0.0 } else { 18.0 * (self.ui.cv.measure(sub, 13.0, 400) / (r.w - 120.0)).ceil() };
        let r = Rect { h: 52.0 + sh, ..r };
        self.ui.cv.rrect(r, 24.0, card);
        self.ui.cv.label(title, r.x + 18.0, y + 26.0, 16.5, 400, l, Align::Left);
        if sh > 0.0 {
            self.ui.cv.paragraph(sub, rect(r.x + 18.0, y + 40.0, r.w - 116.0, sh + 6.0), 13.0, 400, d, Align::Left, 4);
        }
        self.ui.switch(r.right() - 16.0, r.cy(), on, act);
        y + r.h + 10.0
    }
    fn settings_page(&mut self, y0: f32) -> f32 {
        let (w, l, d, card) = (self.ui.cv.w, self.ui.th.label, self.ui.th.dim, self.ui.th.card);
        let mut y = y0;
        // Appearance
        let r = rect(16.0, y, w - 32.0, 96.0);
        self.ui.cv.rrect(r, 24.0, card);
        self.ui.cv.label(tr("Appearance", "Tampilan"), r.x + 18.0, y + 24.0, 16.5, 400, l, Align::Left);
        let seg = rect(r.x + 14.0, y + 44.0, r.w - 28.0, 40.0);
        self.ui.cv.rrect(seg, 20.0, l.a(0.07));
        let sw = seg.w / 3.0;
        let now = self.lib.user.theme;
        let bg = if self.ui.th.dark { Color::hex(0x5A5A5E) } else { Color::WHITE };
        for (i, n) in [tr("System", "Sistem"), tr("Light", "Terang"), tr("Dark", "Gelap")].iter().enumerate() {
            let c = rect(seg.x + sw * i as f32, seg.y, sw, seg.h);
            if now == i as u8 {
                self.ui.cv.shadow(c.inset(3.0), 17.0, 3.0, Color::BLACK.a(0.12));
                self.ui.cv.rrect(c.inset(3.0), 17.0, bg);
            }
            self.ui.cv.label(n, c.cx(), c.cy(), 14.5, if now == i as u8 { 600 } else { 500 }, l, Align::Center);
            self.ui.tap(c, Act::Theme(i as u8));
        }
        y += 106.0;
        let square = !self.lib.user.aspect;
        y = self.setting(y, tr("Square Photo Grid", "Kisi Foto Persegi"), "", square, Act::Square(!square));
        let on = !self.lib.user.no_index;
        let note = if on && self.indexer.left() > 0 { self.index_text() } else { tr("Finds people, places, things, text and duplicates. Runs on this phone only.", "Mengenali orang, tempat, benda, teks, dan duplikat. Hanya berjalan di ponsel ini.").to_owned() };
        let stars = self.lib.user.stars;
        y = self.setting(y, tr("Star Ratings", "Rating Bintang"), tr("Rate photos from one to five in their details, and filter by rating.", "Beri nilai satu sampai lima di detail foto, lalu saring menurut nilai."), stars, Act::Stars(!stars));
        y = self.setting(y, tr("Photo Recognition", "Pengenalan Foto"), &note, on, Act::Indexing(!on));
        if self.access == Access::Partial {
            y += self.row_card(y, "photo_on_rectangle", tr("Allow All Photos", "Izinkan Semua Foto"), "", Act::Access) + 10.0;
        }
        let r = rect(16.0, y, w - 32.0, 64.0);
        self.ui.cv.rrect(r, 24.0, card);
        self.ui.cv.label(tr("In Your Library", "Di Perpustakaan Anda"), r.x + 18.0, y + 22.0, 16.5, 400, l, Align::Left);
        let size: u64 = self.lib.all.iter().map(|m| m.size).sum();
        self.ui.cv.label(&format!("{}  •  {}", count_text(self.cache.total.0, self.cache.total.1), util::bytes(size)), r.x + 18.0, y + 43.0, 13.0, 400, d, Align::Left);
        y += 84.0;
        let about = tr(
            "Lumina Photos is written entirely in Rust. Everything happens on this phone. It uses the network only while you share an album, to answer guests on your Wi-Fi.\n\nInter typeface (OFL). Framework7 Icons (MIT). Models: YuNet (MIT), SFace, MobileNetV2, U²-Net, LaMa, Depth Anything V2 and PP-OCRv3 (Apache 2.0). Place names © GeoNames, CC BY 4.0.",
            "Lumina Photos ditulis sepenuhnya dengan Rust. Semuanya berjalan di ponsel ini. Jaringan hanya dipakai saat Anda membagikan album, untuk melayani tamu di Wi-Fi Anda.\n\nHuruf Inter (OFL). Framework7 Icons (MIT). Model: YuNet (MIT), SFace, MobileNetV2, U²-Net, LaMa, Depth Anything V2, dan PP-OCRv3 (Apache 2.0). Nama tempat © GeoNames, CC BY 4.0.",
        );
        y + self.ui.cv.paragraph(about, rect(34.0, y, w - 68.0, 340.0), 13.0, 400, d, Align::Left, 18)
    }
    fn customize_page(&mut self, y0: f32) -> f32 {
        let (w, l, d, card) = (self.ui.cv.w, self.ui.th.label, self.ui.th.dim, self.ui.th.card);
        let v = self.sections();
        self.ui.cv.rrect(rect(16.0, y0, w - 32.0, v.len() as f32 * 54.0), 24.0, card);
        for (i, id) in v.iter().enumerate() {
            let info = home::SECTIONS.iter().find(|s| s.0 == *id).unwrap();
            let y = y0 + i as f32 * 54.0;
            let on = !self.lib.user.off.contains(*id);
            self.ui.cv.label(tr(info.1, info.2), 34.0, y + 27.0, 16.5, 400, if on { l } else { d }, Align::Left);
            self.ui.switch(w - 30.0, y + 27.0, on, Act::Section(id, 0));
            for (k, (icon, dir, ok)) in [("chevron_up", -1, i > 0), ("chevron_down", 1, i + 1 < v.len())].into_iter().enumerate() {
                let x = w - 162.0 + k as f32 * 40.0;
                self.ui.cv.icon(icon, x, y + 27.0, 16.0, if ok { l } else { d.a(0.2) });
                if ok {
                    self.ui.tap(rect(x - 20.0, y, 40.0, 54.0), Act::Section(id, dir));
                }
            }
            if i > 0 {
                let c = self.ui.th.sep;
                self.ui.cv.fill(rect(34.0, y, w - 66.0, 0.5), c);
            }
        }
        y0 + v.len() as f32 * 54.0
    }

    // ---------------------------------------------------------------------- search
    pub fn search_content(&mut self) {
        let q = self.query.trim().to_owned();
        if q.is_empty() {
            self.results = None;
            return self.search_home();
        }
        let src = Source::Search(q);
        if self.results.as_ref().is_none_or(|g| g.src != src) {
            self.results = Some(Box::new(GridView::new(src, 20 * 16, self.lib.user.columns)));
        }
        let mut g = self.results.take().unwrap();
        let top = self.ui.inset.top;
        self.draw_grid(&mut g, top + 58.0, 150.0 + self.ui.inset.keyboard);
        let n = g.ids.len();
        if n > 0 {
            let pos = self.ui.scrolls.get(&g.sid).map_or(0.0, |s| s.pos);
            let l = self.ui.th.label;
            let videos = g.ids.iter().filter(|i| self.lib.get(**i).is_some_and(|m| m.video)).count();
            self.ui.cv.label(&count_text(n - videos, videos), PAD, top + 32.0 - pos, 22.0, 700, l, Align::Left);
        }
        self.results = Some(g);
    }
    fn search_home(&mut self) {
        let s = self.ui.cv.screen();
        let (l, d, b, card) = (self.ui.th.label, self.ui.th.dim, self.ui.th.blue, self.ui.th.card);
        let h = self.heights.get(&20).copied().unwrap_or(900.0);
        let pos = self.ui.scroll(20, s, h, false);
        let y0 = self.ui.inset.top + 14.0 - pos;
        let mut y = y0;
        self.ui.cv.label(tr("Search", "Cari"), PAD, y + 18.0, 32.0, 700, l, Align::Left);
        y += 56.0;
        let recent = self.lib.user.recent.clone();
        if !recent.is_empty() {
            self.ui.cv.label(tr("Recent", "Terbaru"), PAD, y + 12.0, 20.0, 700, l, Align::Left);
            self.ui.cv.label(tr("Clear", "Hapus"), s.w - PAD, y + 12.0, 15.0, 500, b, Align::Right);
            self.ui.tap(rect(s.w - 90.0, y - 8.0, 90.0, 40.0), Act::ClearRecent);
            y += 32.0;
            for r in recent.iter().take(5) {
                self.ui.cv.icon("clock", PAD + 9.0, y + 20.0, 17.0, d);
                self.ui.cv.label_max(r, PAD + 32.0, y + 20.0, 16.5, 400, l, Align::Left, s.w - 90.0);
                self.ui.tap(rect(0.0, y, s.w, 40.0), Act::Query(r.clone()));
                y += 40.0;
            }
            y += 14.0;
        }
        let people: Vec<_> = self.cache.people.iter().take(12).cloned().collect();
        if !people.is_empty() {
            self.ui.cv.label(tr("People", "Orang"), PAD, y + 12.0, 20.0, 700, l, Align::Left);
            self.shelf(21, y + 36.0, people.len(), 84.0, 112.0, 12.0, |a, i, r| a.person_card(&people[i], r));
            y += 164.0;
        }
        // Things and places that are really in this library.
        let mut things: Vec<(String, u64, usize)> = vec![];
        for (g, en, id) in [("animals", "Animals", "Hewan"), ("cat", "Cats", "Kucing"), ("dog", "Dogs", "Anjing"), ("food", "Food", "Makanan"), ("flower", "Flowers", "Bunga"), ("beach", "Beach", "Pantai"), ("nature", "Nature", "Alam"), ("mountain", "Mountains", "Gunung"), ("sunset", "Sunset", "Senja"), ("night", "Night", "Malam"), ("car", "Cars", "Mobil"), ("building", "Buildings", "Bangunan")] {
            let ids = self.lib.with_label(g);
            if let (Some(c), true) = (self.lib.best(&ids), ids.len() > 1) {
                things.push((tr(en, id).to_owned(), c, ids.len()));
            }
        }
        y = self.tiles(tr("Things", "Benda"), &things, y);
        let mut at: HashMap<String, Vec<u64>> = HashMap::new();
        for m in &self.lib.all {
            if let Some(f) = self.lib.index.seen.get(&m.id).filter(|f| !f.place.is_empty() && self.lib.visible(m)) {
                at.entry(f.place.split(',').next().unwrap_or("").to_owned()).or_default().push(m.id);
            }
        }
        let mut places: Vec<_> = at.into_iter().filter_map(|(n, v)| Some((n, self.lib.best(&v)?, v.len()))).collect();
        places.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
        places.truncate(10);
        y = self.tiles(tr("Places", "Tempat"), &places, y);
        if y < y0 + 80.0 {
            let t = tr("Search by month, place, person, thing, caption or album. For example: “beach 2025”.", "Cari berdasarkan bulan, tempat, orang, benda, keterangan, atau album. Contoh: “pantai 2025”.");
            let h = self.ui.cv.paragraph(t, rect(34.0, y + 16.0, s.w - 68.0, 70.0), 15.0, 400, d.a(0.0), Align::Left, 3) + 32.0;
            self.ui.cv.rrect(rect(16.0, y, s.w - 32.0, h), 24.0, card);
            self.ui.cv.paragraph(t, rect(34.0, y + 16.0, s.w - 68.0, 70.0), 15.0, 400, d, Align::Left, 3);
            y += h + 12.0;
        }
        self.heights.insert(20, y - y0 + 180.0 + self.ui.inset.keyboard);
    }
    fn tiles(&mut self, title: &str, v: &[(String, u64, usize)], mut y: f32) -> f32 {
        if v.is_empty() {
            return y;
        }
        let l = self.ui.th.label;
        self.ui.cv.label(title, PAD, y + 12.0, 20.0, 700, l, Align::Left);
        y += 34.0;
        let w = (self.ui.cv.w - PAD * 2.0 - 10.0) / 2.0;
        for (i, (n, c, k)) in v.iter().enumerate() {
            let r = rect(PAD + (i % 2) as f32 * (w + 10.0), y + (i / 2) as f32 * 96.0, w, 86.0);
            self.cover(*c, r, 20.0, n, &util::count(*k), 16.0, Act::Query(n.to_lowercase()));
        }
        y + v.len().div_ceil(2) as f32 * 96.0 + 14.0
    }
}
