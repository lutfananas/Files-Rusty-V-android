//! Shared albums inside the app: the invitation page, and reactions and comments on a photo.
use super::*;
use crate::share::{DAY30, EMOJI, HOST, Hub, Level, Post};

/// The sheet with what people say about a photo.
pub struct Talk {
    pub album: u32,
    pub media: u64,
    pub x: Spring,
}
/// The code of a link, kept because working it out takes a moment.
pub type Code = Option<(String, qrcodegen::QrCode)>;

pub fn level_name(l: Level) -> &'static str {
    match l {
        Level::View => tr("View & Comment", "Lihat & Komentar"),
        Level::Add => tr("Add Photos", "Tambah Foto"),
        Level::Manage => tr("Manage Album", "Kelola Album"),
    }
}

impl App {
    /// The link of the newest shared album.
    pub fn invitation(&self) -> Option<String> {
        let id = self.hub.look().albums.last()?.id;
        self.hub.link(id)
    }
    /// Takes over what guests have changed.
    pub fn sync_shared(&mut self) {
        let hub = self.hub.clone();
        if let Some(t) = self.net_at {
            self.ui.busy = true;
            if self.ui.time >= t {
                self.net_at = None;
                self.ui.plat.reachable(true);
                hub.sync();
            }
        }
        let v = hub.ver.load(std::sync::atomic::Ordering::Relaxed);
        if hub.fresh.swap(false, std::sync::atomic::Ordering::Relaxed) {
            self.reload();
        }
        if v != self.hub_ver {
            self.hub_ver = v;
            let s = hub.look();
            self.lib.shared = s.albums.iter().map(|a| (a.id, a.name.clone(), a.posts.iter().map(|p| (p.media.id, p.from)).collect())).collect();
            drop(s);
            self.ver += 1;
        }
        // An invitation that runs out ends the service, too.
        if self.ui.time - self.hub_at > 15.0 {
            self.hub_at = self.ui.time;
            hub.sync();
        }
    }
    /// The library was read again: files that are gone leave the albums, new facts come in.
    pub fn refresh_shared(&mut self) {
        let lib = &self.lib;
        let stale = self.hub.look().albums.iter().flat_map(|a| &a.posts).any(|p| lib.get(p.media.id).is_none_or(|m| *m != p.media));
        if stale {
            self.hub.change(|s| {
                for a in &mut s.albums {
                    a.posts.retain_mut(|p| match lib.get(p.media.id) {
                        Some(m) => {
                            p.media = m.clone();
                            true
                        }
                        // Just arrived, and not in the list yet.
                        None => lib.now - p.media.added < 60_000,
                    });
                }
            });
        }
    }
    /// An edited photo takes the place of the one before it.
    pub fn swap_shared(&mut self, from: u64, to: u64) {
        if self.hub.look().albums.iter().any(|a| a.post(from).is_some()) {
            self.hub.change(|s| s.albums.iter_mut().flat_map(|a| &mut a.posts).filter(|p| p.media.id == from).for_each(|p| {
                p.media.id = to;
                p.media.added = i64::MAX / 2;
            }));
        }
    }
    pub fn share_act(&mut self, s: Sh) {
        let hub = self.hub.clone();
        let now = self.ui.plat.now();
        match s {
            Sh::New(name, ids) => {
                let media = ids.iter().filter_map(|i| self.lib.get(*i).cloned()).collect();
                match hub.change(|s| s.create(name, media, now)) {
                    Ok(id) => {
                        self.sel = None;
                        self.open_net();
                        self.act(Act::Go(Box::new(Go::Invite(id))));
                    }
                    Err(e) => self.say(format!("{}: {e}", tr("Could not share", "Gagal membagikan"))),
                }
            }
            Sh::Add(a) => {
                let media: Vec<_> = self.targets().iter().filter_map(|i| self.lib.get(*i).cloned()).collect();
                hub.change(|s| s.album_mut(a).map(|x| x.add(media, HOST, now)));
                self.sel = None;
                self.say(format!("{} “{}”", tr("Added to", "Ditambahkan ke"), self.lib.title(&Source::Shared(a, Default::default()))));
            }
            Sh::Out(a) => {
                let ids = self.targets();
                hub.change(|s| s.album_mut(a).map(|x| x.posts.retain(|p| !ids.contains(&p.media.id))));
                self.sel = None;
                self.sync_shared();
                self.ver += 1;
            }
            Sh::On(a, on) => {
                hub.change(|s| s.album_mut(a).map(|x| {
                    x.on = on;
                    // Switched on again after it ran out: another thirty days.
                    if on && x.until.is_some_and(|t| t <= now) {
                        x.until = Some(now + DAY30);
                    }
                }));
                if on { self.open_net() } else { hub.sync() }
            }
            Sh::Expire(a, on) => {
                hub.change(|s| s.album_mut(a).map(|x| x.until = on.then_some(now + DAY30)));
                hub.sync();
            }
            Sh::Places(a, on) => {
                hub.change(|s| s.album_mut(a).map(|x| x.places = on));
            }
            Sh::Level(a, None, l) => {
                hub.change(|s| s.album_mut(a).map(|x| x.level = l));
            }
            Sh::Level(a, Some(who), l) => {
                hub.change(|s| s.album_mut(a).and_then(|x| x.members.iter_mut().find(|m| m.id == who)).map(|m| m.level = l));
            }
            Sh::Kick(a, who) => {
                hub.change(|s| s.album_mut(a).map(|x| x.members.retain(|m| m.id != who)));
            }
            Sh::NewLink(a) => {
                if let Some(Err(e)) = hub.change(|s| s.album_mut(a).map(|x| x.renew())) {
                    self.say(format!("{e}"));
                }
            }
            Sh::Drop(a) => {
                hub.change(|s| s.albums.retain(|x| x.id != a));
                hub.sync();
                for st in &mut self.stacks {
                    st.iter_mut().filter(|n| matches!(&n.page, Page::Other(Go::Invite(x)) if *x == a) || matches!(&n.page, Page::Grid(g) if matches!(g.src, Source::Shared(x, _) if x == a))).for_each(|n| n.x.to = 0.0);
                }
            }
            Sh::Net => self.net_at = Some(0.0),
            Sh::Talk => {
                if let Some((album, media)) = self.talked() {
                    let mut x = Spring::new(0.0, 0.40, 0.90);
                    x.to = 1.0;
                    self.ui.scrolls.remove(&91);
                    self.talk = Some(Talk { album, media, x });
                }
            }
            Sh::Hush => {
                if let Some(t) = &mut self.talk {
                    t.x.to = 0.0;
                }
            }
            Sh::React(e) => {
                if let Some(t) = &self.talk {
                    let (a, m) = (t.album, t.media);
                    self.ui.haptic(Haptic::Tick);
                    hub.change(|s| s.album_mut(a).map(|x| x.react(m, HOST, &e)));
                }
            }
            Sh::Unsay(c) => {
                if let Some(t) = &self.talk {
                    let (a, m) = (t.album, t.media);
                    hub.change(|s| s.album_mut(a).and_then(|x| x.posts.iter_mut().find(|p| p.media.id == m)).map(|p| p.comments.retain(|x| x.id != c)));
                }
            }
        }
    }
    fn open_net(&mut self) {
        // The system's question stops all drawing: let the page arrive first.
        // It is asked on the page itself again, should the owner say no.
        self.net_at = Some(self.ui.time + 0.7);
        self.hub.sync();
    }
    /// The photo on screen, if it was opened from a shared album.
    fn talked(&self) -> Option<(u32, u64)> {
        Some((self.album_open()?, self.viewer.as_ref()?.id()?))
    }
    fn album_open(&self) -> Option<u32> {
        match &self.stacks[self.tab].iter().rev().find(|n| n.x.to == 1.0)?.page {
            Page::Grid(g) => match g.src {
                Source::Shared(a, _) => Some(a),
                _ => None,
            },
            _ => None,
        }
    }
    fn post(&self, a: u32, m: u64) -> Option<Post> {
        self.hub.look().album(a)?.post(m).cloned()
    }
    /// Reactions and comments in short, above the toolbar of the viewer.
    pub fn talk_pill(&mut self, m: u64, y: f32) {
        let Some(a) = self.album_open() else { return };
        let Some(p) = self.post(a, m) else { return };
        let mut e: Vec<&String> = p.reactions.values().collect();
        e.sort();
        e.dedup();
        let mut t = e.into_iter().take(4).cloned().collect::<String>();
        if !p.reactions.is_empty() {
            t += &format!(" {}", p.reactions.len());
        }
        let c = if p.comments.is_empty() { if t.is_empty() { tr("Comment", "Komentar").to_owned() } else { String::new() } } else { p.comments.len().to_string() };
        let l = self.ui.th.label;
        let (tw, cw) = (self.ui.cv.measure(&t, 15.0, 600), self.ui.cv.measure(&c, 15.0, 600));
        let w = 30.0 + tw + if t.is_empty() { 0.0 } else { 14.0 } + 24.0 + cw + 16.0;
        let r = rect(self.ui.cv.w / 2.0 - w / 2.0, y - 20.0, w, 40.0);
        self.ui.glass_button(r, Act::Sh(Sh::Talk));
        let mut x = r.x + 17.0;
        if !t.is_empty() {
            self.ui.cv.label(&t, x, r.cy(), 15.0, 600, l, Align::Left);
            x += tw + 14.0;
        }
        self.ui.cv.icon("chat_bubble", x + 9.0, r.cy(), 17.0, l);
        self.ui.cv.label(&c, x + 25.0, r.cy(), 15.0, 600, l, Align::Left);
    }
    pub fn draw_talk(&mut self) {
        let Some(mut t) = self.talk.take() else { return };
        self.ui.run(&mut t.x);
        let s = self.ui.cv.screen();
        let th = self.ui.th;
        let k = t.x.t();
        let Some(p) = self.post(t.album, t.media).filter(|_| t.x.to > 0.0 || t.x.x > 0.02) else {
            self.ui.busy = true;
            return;
        };
        self.ui.cv.fill(s, Color::BLACK.a(0.30 * k));
        self.ui.hits.clear();
        self.ui.hit(s, What::Block);
        self.ui.tap(s, Act::Sh(Sh::Hush));
        let h = (s.h * 0.62).min(560.0);
        let r = rect(8.0, s.h - self.ui.inset.bottom.max(8.0) - h * t.x.x, s.w - 16.0, h);
        self.ui.cv.backdrop();
        let mut g = self.ui.pane(r, 34.0);
        g.tint = th.glass.a(0.80);
        g.blur = 4.0;
        self.ui.cv.glass(g);
        self.ui.hit(r, What::Block);
        let host = self.hub.look().host_name();
        let names = |a: &App, id: u32| a.hub.look().album(t.album).map(|x| x.who(id, &host)).unwrap_or_default();
        // A row of reactions, and any other emoji.
        let n = EMOJI.len() + 1;
        let w = (r.w - 24.0) / n as f32;
        let mine = p.reactions.get(&HOST);
        for i in 0..n {
            let c = rect(r.x + 12.0 + i as f32 * w, r.y + 16.0, w, 46.0);
            let on = i < EMOJI.len() && mine.is_some_and(|m| m == EMOJI[i]);
            let other = mine.filter(|m| i == EMOJI.len() && !EMOJI.contains(&m.as_str()));
            if on || other.is_some() {
                self.ui.cv.rrect(c.inset(1.0), 20.0, th.blue.a(0.28));
            }
            let act = if i < EMOJI.len() { Act::Sh(Sh::React(EMOJI[i].into())) } else { Act::Ask(Ask::Emoji(t.album, t.media)) };
            let size = 25.0 + self.ui.held(&act) * 7.0;
            match (i < EMOJI.len(), other) {
                (true, _) => self.ui.cv.label(EMOJI[i], c.cx(), c.cy(), size, 400, th.label, Align::Center),
                (_, Some(m)) => self.ui.cv.label(m, c.cx(), c.cy(), size, 400, th.label, Align::Center),
                _ => {
                    self.ui.cv.icon("smiley", c.cx(), c.cy(), size, th.dim);
                    0.0
                }
            };
            self.ui.tap(c, act);
        }
        let list = rect(r.x, r.y + 70.0, r.w, r.h - 70.0 - 66.0);
        let content = self.heights.get(&91).copied().unwrap_or(300.0);
        let pos = self.ui.scroll(91, list, content, false);
        self.ui.cv.save();
        self.ui.cv.clip(list, 0.0);
        let (x, w) = (r.x + 20.0, r.w - 40.0);
        let mut y = list.y + 8.0 - pos;
        let y0 = y;
        let from = format!("{} {}", tr("Shared by", "Dibagikan oleh"), names(self, p.from));
        self.ui.cv.label_max(&from, x, y + 8.0, 13.0, 500, th.dim, Align::Left, w);
        y += 26.0;
        if !p.reactions.is_empty() {
            let line = p.reactions.iter().map(|(who, e)| format!("{e} {}", names(self, *who))).collect::<Vec<_>>().join("   ");
            y += self.ui.cv.paragraph(&line, rect(x, y, w, 200.0), 14.5, 500, th.label, Align::Left, 6) + 14.0;
        }
        if p.comments.is_empty() {
            self.ui.cv.label(tr("No comments yet", "Belum ada komentar"), r.cx(), y + 46.0, 15.0, 400, th.dim, Align::Center);
            y += 90.0;
        }
        for c in &p.comments {
            self.ui.cv.label_max(&names(self, c.from), x, y + 9.0, 14.0, 700, th.label, Align::Left, w - 90.0);
            let act = Act::Sh(Sh::Unsay(c.id));
            let d = rect(x + w - 34.0, y - 8.0, 40.0, 34.0);
            self.ui.cv.icon("xmark", d.cx(), d.cy(), 11.0, th.faint);
            if d.y > list.y && d.bottom() < list.bottom() {
                self.ui.tap(d, act);
            }
            let when = util::friendly(c.at, self.lib.now, self.lib.offset);
            self.ui.cv.label(&when, x + w - 40.0, y + 9.0, 12.0, 400, th.dim, Align::Right);
            y += 20.0;
            y += self.ui.cv.paragraph(&c.text, rect(x, y, w, 400.0), 15.5, 400, th.label, Align::Left, 14) + 14.0;
        }
        self.heights.insert(91, y - y0 + 16.0);
        self.ui.cv.restore();
        let b = rect(r.x + 14.0, r.bottom() - 60.0, r.w - 28.0, 46.0);
        self.ui.cv.rrect(b, 23.0, th.label.a(0.08));
        self.ui.cv.label(tr("Add a comment…", "Tulis komentar…"), b.x + 18.0, b.cy(), 16.0, 400, th.dim, Align::Left);
        self.ui.tap(b, Act::Ask(Ask::Say(t.album, t.media)));
        self.talk = Some(t);
    }

    /// One switch, for the rows below.
    pub fn invite_page(&mut self, a: u32, y0: f32) -> f32 {
        let hub: Arc<Hub> = self.hub.clone();
        let link = hub.link(a);
        let host = hub.look().host_name();
        let Some(al) = hub.look().album(a).cloned() else { return y0 };
        let (w, th) = (self.ui.cv.w, self.ui.th);
        let now = self.ui.plat.now();
        let (live, open) = (al.live(now), self.ui.plat.reachable(false));
        let mut y = y0;
        let card = rect(16.0, y, w - 32.0, 330.0);
        self.ui.cv.rrect(card, 28.0, th.card);
        match link.filter(|_| live && open) {
            Some(l) => {
                if self.code.as_ref().is_none_or(|c| c.0 != l) {
                    self.code = qrcodegen::QrCode::encode_text(&l, qrcodegen::QrCodeEcc::Medium).ok().map(|q| (l.clone(), q));
                }
                if let Some((_, q)) = &self.code {
                    let r = rect(card.cx() - 100.0, y + 20.0, 200.0, 200.0);
                    // Always dark on white: some cameras read nothing else.
                    self.ui.cv.rrect(r, 20.0, Color::WHITE);
                    let n = q.size();
                    let k = (r.w - 28.0) / n as f32;
                    for j in 0..n {
                        let mut i = 0;
                        while i < n {
                            let from = i;
                            while i < n && q.get_module(i, j) {
                                i += 1;
                            }
                            if i > from {
                                self.ui.cv.fill(rect(r.x + 14.0 + from as f32 * k, r.y + 14.0 + j as f32 * k, (i - from) as f32 * k + 0.15, k + 0.15), Color::BLACK);
                            }
                            i += 1;
                        }
                    }
                }
                self.ui.cv.label(tr("Scan to join, on the same Wi-Fi", "Pindai untuk gabung, di Wi-Fi yang sama"), card.cx(), y + 242.0, 14.5, 600, th.label, Align::Center);
                let short = l.trim_start_matches("http://").to_owned();
                self.ui.cv.label_max(&short, card.cx(), y + 263.0, 12.0, 400, th.dim, Align::Center, card.w - 40.0);
                let b = rect(card.cx() - 90.0, y + 280.0, 180.0, 40.0);
                self.ui.cv.rrect(b, 20.0, th.blue);
                self.ui.cv.label(tr("Send Link", "Kirim Tautan"), b.cx(), b.cy(), 15.5, 600, Color::WHITE, Align::Center);
                self.ui.tap(b, Act::SendText(l));
            }
            None => {
                let (icon, t, sub, act) = if !al.on {
                    ("eye_slash", tr("Not shared right now", "Sedang tidak dibagikan"), tr("Turn sharing on below to invite people.", "Nyalakan berbagi di bawah untuk mengundang orang."), None)
                } else if !live {
                    ("clock", tr("The link has expired", "Tautan sudah kedaluwarsa"), tr("Turn it on again for another 30 days.", "Nyalakan lagi untuk 30 hari berikutnya."), Some((tr("Turn On", "Nyalakan"), Sh::On(a, true))))
                } else if !open {
                    ("lock_fill", tr("Android blocks the local network", "Android memblokir jaringan lokal"), tr("Allow Lumina to reach devices on your Wi-Fi so that guests can open the album.", "Izinkan Lumina menjangkau perangkat di Wi-Fi Anda agar tamu bisa membuka album."), Some((tr("Allow", "Izinkan"), Sh::Net)))
                } else {
                    ("antenna_radiowaves_left_right", tr("No Wi-Fi", "Tidak ada Wi-Fi"), tr("Connect to a Wi-Fi network or turn on your hotspot. Guests join on the same network.", "Sambungkan ke Wi-Fi atau nyalakan hotspot. Tamu bergabung di jaringan yang sama."), Some((tr("Try Again", "Coba Lagi"), Sh::Net)))
                };
                self.ui.cv.icon(icon, card.cx(), y + 84.0, 50.0, th.dim.a(0.4));
                self.ui.cv.label(t, card.cx(), y + 142.0, 19.0, 700, th.label, Align::Center);
                self.ui.cv.paragraph(sub, rect(card.x + 34.0, y + 162.0, card.w - 68.0, 70.0), 14.5, 400, th.dim, Align::Center, 4);
                if let Some((n, s)) = act {
                    let b = rect(card.cx() - 80.0, y + 262.0, 160.0, 42.0);
                    self.ui.cv.rrect(b, 21.0, th.blue);
                    self.ui.cv.label(n, b.cx(), b.cy(), 15.5, 600, Color::WHITE, Align::Center);
                    self.ui.tap(b, Act::Sh(s));
                }
            }
        }
        y += 340.0;
        y = self.setting(y, tr("Sharing", "Berbagi"), tr("Guests can reach the album while Lumina is open on this phone.", "Tamu bisa membuka album selama Lumina terbuka di ponsel ini."), al.on, Act::Sh(Sh::On(a, !al.on)));
        let until = al.until.map(|t| util::long_date(util::date(t, self.lib.offset)));
        let note = until.map_or(tr("The link works until you turn it off.", "Tautan berlaku sampai Anda mematikannya.").to_owned(), |d| format!("{} {d}.", tr("The link works until", "Tautan berlaku sampai")));
        y = self.setting(y, tr("Expires After 30 Days", "Kedaluwarsa Setelah 30 Hari"), &note, al.until.is_some(), Act::Sh(Sh::Expire(a, al.until.is_none())));
        y = self.setting(y, tr("Include Locations", "Sertakan Lokasi"), tr("Off: guests do not see where a photo was taken, not even in the saved file.", "Mati: tamu tidak melihat lokasi foto, juga tidak di dalam file yang disimpan."), al.places, Act::Sh(Sh::Places(a, !al.places)));
        y += self.row_card(y, "person_badge_plus", tr("New guests can", "Tamu baru boleh"), level_name(al.level), Act::Menu(M::Level(a, None))) + 10.0;
        y += self.row_card(y, "person", tr("Your Name", "Nama Anda"), &host, Act::Ask(Ask::Host)) + 24.0;
        self.ui.cv.label(&format!("{} ({})", tr("Guests", "Tamu"), al.members.len()), 24.0, y, 19.0, 700, th.label, Align::Left);
        y += 20.0;
        if al.members.is_empty() {
            y += 14.0 + self.ui.cv.paragraph(tr("Nobody has joined yet.", "Belum ada yang bergabung."), rect(24.0, y, w - 48.0, 30.0), 14.5, 400, th.dim, Align::Left, 2);
        } else {
            self.ui.cv.rrect(rect(16.0, y, w - 32.0, al.members.len() as f32 * 50.0), 24.0, th.card);
            for (i, m) in al.members.iter().enumerate() {
                self.row(rect(16.0, y, w - 32.0, 50.0), "person", &m.name, level_name(m.level), i + 1 < al.members.len(), Act::Menu(M::Level(a, Some(m.id))));
                y += 50.0;
            }
            y += 14.0;
        }
        y += self.row_card(y + 6.0, "link", tr("New Link", "Tautan Baru"), "", Act::Menu(M::Relink(a))) + 26.0;
        y + 14.0 + self.ui.cv.paragraph(
            tr("The phone itself hosts the album, without a cloud. Only the link opens it. On your Wi-Fi the connection is not encrypted, so share on networks you trust.", "Ponsel ini sendiri yang menyajikan album, tanpa cloud. Album hanya terbuka dengan tautannya. Sambungan di Wi-Fi tidak dienkripsi, jadi bagikan di jaringan yang Anda percaya."),
            rect(28.0, y, w - 56.0, 140.0), 13.0, 400, th.dim, Align::Left, 7,
        )
    }
}
