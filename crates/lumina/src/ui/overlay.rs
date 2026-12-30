//! Menus, prompts and notices: glass that grows out of whatever was touched.
use super::*;
use crate::library::Source;

pub struct Item {
    icon: &'static str,
    text: String,
    act: Act,
    danger: bool,
    on: bool,
    gap: bool,
}
pub struct Menu {
    title: String,
    items: Vec<Item>,
    from: Rect,
    pub x: Spring,
    /// Photo lifted out of the grid by a long press, and where it came from.
    pub peek: Option<(u64, Rect)>,
    /// Where the lifted photo is right now.
    pub lifted: Rect,
    /// Opened by the action that is running now, so that action must not close it.
    pub fresh: bool,
}
pub struct Prompt {
    pub ask: Ask,
    title: &'static str,
    hint: &'static str,
    text: String,
    ids: Vec<u64>,
    pub x: Spring,
}

fn item(icon: &'static str, text: impl Into<String>, act: Act) -> Item {
    Item { icon, text: text.into(), act, danger: false, on: false, gap: false }
}
impl Item {
    fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
    fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }
    /// Starts a new group.
    fn gap(mut self) -> Self {
        self.gap = true;
        self
    }
}

impl App {
    pub fn open_menu(&mut self, k: M) {
        let ids = self.targets();
        let one = ids.first().and_then(|i| self.lib.get(*i)).cloned();
        let trash = one.as_ref().is_some_and(|m| self.lib.trash.iter().any(|t| t.id == m.id));
        let f = self.filter;
        let mut title = String::new();
        let mut v: Vec<Item> = vec![];
        match &k {
            M::Filter => {
                v.push(item("circle", tr("All Items", "Semua Item"), Act::Filter(Filter { by_added: f.by_added, ..Default::default() })).on(!f.active()));
                v.push(item("heart", tr("Favorites", "Favorit"), Act::Filter(Filter { fav: !f.fav, ..f })).on(f.fav).gap());
                v.push(item("slider_horizontal_3", tr("Edited", "Diedit"), Act::Filter(Filter { edited: !f.edited, ..f })).on(f.edited));
                v.push(item("photo", tr("Photos", "Foto"), Act::Filter(Filter { photos: !f.photos, ..f })).on(f.photos));
                v.push(item("videocam", tr("Videos", "Video"), Act::Filter(Filter { videos: !f.videos, ..f })).on(f.videos));
                v.push(item("viewfinder", tr("Screenshots", "Jepretan Layar"), Act::Filter(Filter { shots: !f.shots, ..f })).on(f.shots));
                let stars = if f.stars > 0 { format!("{} {}+", tr("Rating", "Rating"), f.stars) } else { tr("Star Rating", "Rating Bintang").into() };
                v.push(item("star", stars, Act::Menu(M::Stars)).on(f.stars > 0));
                v.push(item("calendar", tr("Sort by Date Captured", "Urut Tanggal Diambil"), Act::Filter(Filter { by_added: false, ..f })).on(!f.by_added).gap());
                v.push(item("clock", tr("Sort by Recently Added", "Urut Baru Ditambahkan"), Act::Filter(Filter { by_added: true, ..f })).on(f.by_added));
                let sq = !self.lib.user.aspect;
                v.push(item("square_grid_3x2", if sq { tr("Aspect Ratio Grid", "Kisi Rasio Asli") } else { tr("Square Photo Grid", "Kisi Persegi") }, Act::Square(!sq)).gap());
            }
            M::Stars => {
                title = tr("Star Rating", "Rating Bintang").into();
                v.push(item("", tr("Any", "Semua"), Act::Filter(Filter { stars: 0, ..f })).on(f.stars == 0));
                for n in 1..=5u8 {
                    v.push(item("star_fill", if n == 5 { "5".to_owned() } else { format!("{n} {}", tr("and up", "ke atas")) }, Act::Filter(Filter { stars: n, ..f })).on(f.stars == n));
                }
            }
            M::Viewer | M::Selected => {
                if trash {
                    v.push(item("arrow_counterclockwise", tr("Recover", "Pulihkan"), Act::Op(Op::Restore)));
                    v.push(item("trash", tr("Delete Permanently", "Hapus Permanen"), Act::Op(Op::Delete)).danger());
                } else {
                    self.common_items(&mut v, &ids, &one, k == M::Viewer);
                }
            }
            M::Page(s) => {
                v.push(item("play_rectangle", tr("Play Slideshow", "Putar Salindia"), Act::Show(ShowAct::Start(Box::new(self.whole(s))))));
                match s {
                    Source::Shared(a, p) => {
                        let part = |p: Part| Act::Part(p);
                        v.push(item("qrcode", tr("Invite People", "Undang Orang"), Act::Go(Box::new(Go::Invite(*a)))));
                        v.push(item("circle", tr("All Items", "Semua Item"), part(Part::default())).on(*p == Part::default()).gap());
                        v.push(item("photo", tr("Photos", "Foto"), part(Part { video: Some(false), ..*p })).on(p.video == Some(false)));
                        v.push(item("videocam", tr("Videos", "Video"), part(Part { video: Some(true), ..*p })).on(p.video == Some(true)));
                        v.push(item("person", tr("Added By…", "Ditambahkan Oleh…"), Act::Menu(M::By(*a, *p))).on(p.from.is_some()));
                        v.push(item("pencil", tr("Rename Album", "Ganti Nama Album"), Act::Ask(Ask::RenameShared(*a))).gap());
                        v.push(item("trash", tr("Delete Shared Album", "Hapus Album Bersama"), Act::Menu(M::DropShared(*a))).danger());
                    }
                    Source::Album(a) => {
                        v.push(item("pencil", tr("Rename Album", "Ganti Nama Album"), Act::Ask(Ask::RenameAlbum(*a))));
                        v.push(item("trash", tr("Delete Album", "Hapus Album"), Act::Menu(M::DropAlbum(*a))).danger().gap());
                    }
                    Source::Person(p) => v.push(item("person", tr("Edit Name", "Edit Nama"), Act::Ask(Ask::NamePerson(*p)))),
                    _ => {}
                }
                let sq = !self.lib.user.aspect;
                v.push(item("square_grid_3x2", if sq { tr("Aspect Ratio Grid", "Kisi Rasio Asli") } else { tr("Square Photo Grid", "Kisi Persegi") }, Act::Square(!sq)));
            }
            M::AddTo => {
                title = tr("Add to Album", "Tambah ke Album").into();
                v.push(item("plus", tr("New Album…", "Album Baru…"), Act::Op(Op::NewAlbum)));
                for a in &self.lib.user.albums {
                    v.push(item("rectangle_stack", a.name.clone(), Act::Op(Op::AddTo(a.id))));
                }
            }
            M::Live => {
                title = tr("Live Photo", "Live Photo").into();
                let on = self.viewer.as_ref().and_then(|v| v.id()).is_some_and(|i| self.lib.user.loops.contains(&i));
                v.push(item("smallcircle_circle", tr("Hold to Play", "Tahan untuk Memutar"), Act::Live(live::Lv::Loop(false))).on(!on));
                v.push(item("repeat", tr("Loop", "Berulang"), Act::Live(live::Lv::Loop(true))).on(on));
                v.push(item("arrow_left_right", tr("Save Bounce Video", "Simpan Bolak-balik"), Act::Live(live::Lv::Bounce)).gap());
                v.push(item("timelapse", tr("Save Long Exposure", "Eksposur Panjang"), Act::Live(live::Lv::Long)));
                v.push(item("film", tr("Save as Video", "Simpan sebagai Video"), Act::Live(live::Lv::Video)));
            }
            M::AddShared => {
                title = tr("Shared Albums", "Album Bersama").into();
                v.push(item("plus", tr("New Shared Album…", "Album Bersama Baru…"), Act::Ask(Ask::NewShared)));
                for a in &self.lib.shared {
                    v.push(item("person_2", a.1.clone(), Act::Sh(Sh::Add(a.0))));
                }
            }
            M::Level(a, who) => {
                let s = self.hub.look();
                let Some(al) = s.album(*a) else { return };
                let now = match who {
                    Some(w) => {
                        title = al.who(*w, "");
                        al.members.iter().find(|m| m.id == *w).map(|m| m.level)
                    }
                    None => {
                        title = tr("New guests can", "Tamu baru boleh").into();
                        Some(al.level)
                    }
                };
                for (l, icon) in [(Level::View, "eye"), (Level::Add, "plus"), (Level::Manage, "slider_horizontal_3")] {
                    v.push(item(icon, shared::level_name(l), Act::Sh(Sh::Level(*a, *who, l))).on(now == Some(l)));
                }
                if let Some(w) = who {
                    v.push(item("minus", tr("Remove Guest", "Keluarkan Tamu"), Act::Sh(Sh::Kick(*a, *w))).danger().gap());
                }
            }
            M::Relink(a) => {
                title = tr("The old link stops working and all guests must join again.", "Tautan lama tidak berlaku lagi dan semua tamu harus bergabung ulang.").into();
                v.push(item("link", tr("Make a New Link", "Buat Tautan Baru"), Act::Sh(Sh::NewLink(*a))).danger());
            }
            M::DropShared(a) => {
                title = tr("Delete this shared album with its comments? Photos stay in your library.", "Hapus album bersama ini beserta komentarnya? Foto tetap ada di perpustakaan.").into();
                v.push(item("trash", tr("Delete Shared Album", "Hapus Album Bersama"), Act::Sh(Sh::Drop(*a))).danger());
            }
            M::By(a, p) => {
                title = tr("Added By", "Ditambahkan Oleh").into();
                let s = self.hub.look();
                let host = s.host_name();
                if let Some(al) = s.album(*a) {
                    let mut who: Vec<u32> = al.posts.iter().map(|p| p.from).collect();
                    who.sort_unstable();
                    who.dedup();
                    v.push(item("person_2", tr("Everyone", "Semua Orang"), Act::Part(Part { from: None, ..*p })).on(p.from.is_none()));
                    for w in who {
                        v.push(item("person", al.who(w, &host), Act::Part(Part { from: Some(w), ..*p })).on(p.from == Some(w)));
                    }
                }
            }
            M::Album(a) => {
                title = self.lib.title(&Source::Album(*a));
                v.push(item("pencil", tr("Rename Album", "Ganti Nama Album"), Act::Ask(Ask::RenameAlbum(*a))));
                v.push(item("trash", tr("Delete Album", "Hapus Album"), Act::Menu(M::DropAlbum(*a))).danger());
            }
            M::DropAlbum(a) => {
                title = tr("Delete this album? Its photos stay in your library.", "Hapus album ini? Fotonya tetap ada di perpustakaan.").into();
                v.push(item("trash", tr("Delete Album", "Hapus Album"), Act::Op(Op::DropAlbum(*a))).danger());
            }
            M::Person(p) => {
                title = self.lib.title(&Source::Person(*p));
                v.push(item("person", if self.lib.user.people.contains_key(p) { tr("Edit Name", "Edit Nama") } else { tr("Add Name", "Beri Nama") }, Act::Ask(Ask::NamePerson(*p))));
                v.push(item("play_rectangle", tr("Play as Memory", "Putar sebagai Kenangan"), Act::Show(ShowAct::Start(Box::new(self.whole(&Source::Person(*p)))))));
            }
            M::Aspect => {
                let list: [(&str, f32); 10] = [(tr("Freeform", "Bebas"), 0.0), (tr("Original", "Asli"), -1.0), (tr("Square", "Persegi"), 1.0), ("9:16", 9.0 / 16.0), ("4:5", 0.8), ("5:7", 5.0 / 7.0), ("3:4", 0.75), ("2:3", 2.0 / 3.0), ("16:9", 16.0 / 9.0), ("4:3", 4.0 / 3.0)];
                let now = self.editor.as_ref().map_or(0.0, |e| e.aspect);
                v.extend(list.into_iter().map(|(n, a)| item("", n, Act::Ed(Ed::Aspect(a))).on(a == now)));
            }
            M::EditMore => {
                v.push(item("doc_on_doc", tr("Copy Edits", "Salin Editan"), Act::Ed(Ed::Copy)));
                if self.lib.user.copied.is_some() {
                    v.push(item("doc_on_clipboard", tr("Paste Edits", "Tempel Editan"), Act::Ed(Ed::Paste)));
                }
                v.push(item("arrow_counterclockwise", tr("Revert to Original", "Kembalikan ke Asli"), Act::Ed(Ed::Reset)).danger().gap());
            }
            M::Extend => {
                title = tr("Extend the picture", "Perluas gambar").into();
                for (i, (ic, en, id)) in [("viewfinder", "All Sides", "Semua Sisi"), ("arrow_left_right", "Wider", "Lebih Lebar"), ("arrow_up_down", "Taller", "Lebih Tinggi")].into_iter().enumerate() {
                    v.push(item(ic, tr(en, id), Act::Ed(Ed::Extend(i as u8))));
                }
            }
            M::Discard => {
                title = tr("Discard your changes?", "Buang perubahan Anda?").into();
                v.push(item("trash", tr("Discard Changes", "Buang Perubahan"), Act::Ed(Ed::Discard)).danger());
            }
            M::Show => {
                title = tr("How long each photo stays", "Lama tiap foto tampil").into();
                let now = self.show.as_ref().map_or(2, |s| s.choice().1);
                for (i, n) in show::PACES.iter().enumerate() {
                    v.push(item("timer", tr(n.0, n.1), Act::Show(ShowAct::Pace(i as u8))).on(i as u8 == now));
                }
            }
            M::ShowStyle => {
                title = tr("Transition", "Transisi").into();
                let now = self.show.as_ref().map_or(0, |s| s.choice().0);
                for (i, n) in show::STYLES.iter().enumerate() {
                    v.push(item("", tr(n.0, n.1), Act::Show(ShowAct::Style(i as u8))).on(i as u8 == now));
                }
            }
            M::Music => {
                title = tr("Music", "Musik").into();
                let now = self.show.as_ref().map(|s| s.music.clone());
                for (i, n) in crate::music::MOODS.iter().enumerate() {
                    let m = Music::Mood(i);
                    v.push(item("music_note_2", tr(n.0, n.1), Act::Show(ShowAct::Music(m.clone()))).on(now == Some(m)));
                }
                v.push(item("music_note_list", tr("Choose a Song…", "Pilih Lagu…"), Act::Show(ShowAct::Songs)).on(matches!(now, Some(Music::Song(..)))).gap());
                v.push(item("speaker_slash_fill", tr("No Music", "Tanpa Musik"), Act::Show(ShowAct::Music(Music::None))).on(now == Some(Music::None)));
            }
            M::Songs => {
                title = tr("Songs on this phone", "Lagu di ponsel ini").into();
                for s in self.songs.iter().take(1000) {
                    let name = if s.artist.is_empty() { s.title.clone() } else { format!("{} – {}", s.title, s.artist) };
                    v.push(item("music_note_2", name, Act::Show(ShowAct::Music(Music::Song(s.id, s.title.clone())))));
                }
            }
        }
        // A menu opened from a menu stays where the first one was.
        let (from, x, peek) = match self.menu.take() {
            Some(m) if m.x.to > 0.0 => (m.from, m.x, m.peek.filter(|_| k == M::AddTo)),
            _ => {
                // Asked for by the X button or the Back key: always under the X.
                let x = rect(16.0, self.ui.inset.top + 6.0, 44.0, 44.0);
                let r = if k == M::Discard { x } else { self.ui.press.as_ref().map_or(rect(self.ui.cv.w / 2.0, self.ui.cv.h / 2.0, 0.0, 0.0), |p| p.r) };
                (r, Spring::new(0.0, 0.36, 0.74), None)
            }
        };
        let mut x = x;
        x.to = 1.0;
        self.ui.scrolls.remove(&90);
        self.menu = Some(Menu { title, items: v, from, x, peek, lifted: from, fresh: true });
    }

    fn whole(&self, s: &Source) -> Moment {
        let ids = self.lib.list(s, &Filter::default());
        Moment { title: self.lib.title(s), sub: count_text(ids.len(), 0), cover: self.lib.best(&ids).unwrap_or(0), ids: self.lib.highlights(&ids, 60) }
    }

    fn common_items(&self, v: &mut Vec<Item>, ids: &[u64], one: &Option<crate::platform::Media>, viewer: bool) {
        let single = ids.len() == 1;
        let photos = ids.iter().filter_map(|i| self.lib.get(*i)).any(|m| !m.video);
        let hidden = ids.iter().all(|i| self.lib.user.hidden.contains(i));
        let edited = ids.iter().any(|i| self.lib.user.edits.contains_key(i));
        if !viewer {
            v.push(item("square_arrow_up", tr("Share…", "Bagikan…"), Act::Op(Op::Share)));
            let fav = one.as_ref().is_some_and(|m| self.lib.is_fav(m));
            v.push(item(if fav { "heart_fill" } else { "heart" }, if fav { tr("Unfavorite", "Hapus dari Favorit") } else { tr("Favorite", "Favorit") }, Act::Op(Op::Fav(!fav))));
        }
        v.push(item("rectangle_stack_badge_plus", tr("Add to Album…", "Tambah ke Album…"), Act::Menu(M::AddTo)));
        v.push(item("person_2", tr("Add to Shared Album…", "Tambah ke Album Bersama…"), Act::Menu(M::AddShared)));
        if single {
            v.push(item("play_rectangle", tr("Play as Slideshow", "Putar sebagai Salindia"), Act::Op(Op::Play)));
        }
        if let Some(Nav { page: Page::Grid(g), .. }) = self.stacks[self.tab].last() {
            if let Source::Shared(a, _) = g.src {
                v.push(item("minus", tr("Remove from Album", "Keluarkan dari Album"), Act::Sh(Sh::Out(a))));
            }
            if let Source::Album(a) = g.src {
                if single {
                    v.push(item("photo", tr("Make Album Cover", "Jadikan Sampul Album"), Act::Op(Op::KeepAsCover(a))));
                }
                v.push(item("minus", tr("Remove from Album", "Keluarkan dari Album"), Act::Op(Op::OutOf(a))));
            }
        }
        if viewer && one.as_ref().is_some_and(|m| m.video) {
            v.push(item("camera_viewfinder", tr("Save Frame as Photo", "Simpan Frame sebagai Foto"), Act::Op(Op::Frame)).gap());
        }
        if photos {
            v.push(item("square_on_square", tr("Duplicate", "Duplikat"), Act::Op(Op::Duplicate)).gap());
            if single && edited {
                v.push(item("doc_on_doc", tr("Copy Edits", "Salin Editan"), Act::Op(Op::CopyEdits)));
            }
            if self.lib.user.copied.is_some() {
                v.push(item("doc_on_clipboard", tr("Paste Edits", "Tempel Editan"), Act::Op(Op::PasteEdits)));
            }
            if edited {
                v.push(item("arrow_counterclockwise", tr("Revert to Original", "Kembalikan ke Asli"), Act::Op(Op::Revert)));
            }
        }
        if single {
            if photos {
                v.push(item("device_phone_portrait", tr("Use as Wallpaper", "Jadikan Wallpaper"), Act::Op(Op::Wallpaper)).gap());
            }
            v.push(item("arrow_up_right", tr("Open With…", "Buka Dengan…"), Act::Op(Op::OpenWith)));
        }
        v.push(item(if hidden { "eye" } else { "eye_slash" }, if hidden { tr("Unhide", "Tampilkan") } else { tr("Hide", "Sembunyikan") }, Act::Op(Op::Hide(!hidden))).gap());
        if !viewer {
            v.push(item("trash", tr("Delete", "Hapus"), Act::Op(Op::Trash)).danger());
        }
    }

    pub fn peek(&mut self, id: u64) {
        let from = self.cells.iter().find(|c| c.0 == id).map(|c| c.1).unwrap_or_default();
        let mut x = Spring::new(0.0, 0.40, 0.76);
        x.to = 1.0;
        self.menu = Some(Menu { title: String::new(), items: vec![], from, x, peek: Some((id, from)), lifted: from, fresh: true });
        let one = self.lib.get(id).cloned();
        let mut v = vec![];
        if self.lib.trash.iter().any(|m| m.id == id) {
            v.push(item("arrow_counterclockwise", tr("Recover", "Pulihkan"), Act::Op(Op::Restore)));
            v.push(item("trash", tr("Delete Permanently", "Hapus Permanen"), Act::Op(Op::Delete)).danger());
        } else {
            self.common_items(&mut v, &[id], &one, false);
        }
        self.menu.as_mut().unwrap().items = v;
        self.ui.scrolls.remove(&90);
    }

    // --------------------------------------------------------------------- prompts
    pub fn ask(&mut self, k: Ask) {
        let ids = self.targets();
        let first = ids.first().copied().unwrap_or(0);
        let u = &self.lib.user;
        let (title, hint, text) = match &k {
            Ask::NewAlbum => (tr("New Album", "Album Baru"), tr("Album name", "Nama album"), String::new()),
            Ask::RenameAlbum(a) => (tr("Rename Album", "Ganti Nama Album"), tr("Album name", "Nama album"), self.lib.title(&Source::Album(*a))),
            Ask::NamePerson(p) => (tr("Who is this?", "Siapa ini?"), tr("Name", "Nama"), u.people.get(p).cloned().unwrap_or_default()),
            Ask::Caption => (tr("Caption", "Keterangan"), tr("Add a caption", "Tambah keterangan"), u.caption.get(&first).cloned().unwrap_or_default()),
            Ask::NewShared => (tr("New Shared Album", "Album Bersama Baru"), tr("Album name", "Nama album"), String::new()),
            Ask::RenameShared(a) => (tr("Rename Album", "Ganti Nama Album"), tr("Album name", "Nama album"), self.lib.title(&Source::Shared(*a, Default::default()))),
            Ask::Host => (tr("Your Name", "Nama Anda"), tr("Guests see this name", "Tamu melihat nama ini"), self.hub.look().host.clone()),
            Ask::Emoji(..) => (tr("React", "Beri Reaksi"), tr("Any emoji", "Emoji apa saja"), String::new()),
            Ask::Say(..) => (tr("Comment", "Komentar"), tr("Say something", "Tulis sesuatu"), String::new()),
            Ask::Word => (tr("Add Keyword", "Tambah Kata Kunci"), tr("Keyword", "Kata kunci"), String::new()),
        };
        self.ui.plat.keyboard(Some(&text));
        let mut x = Spring::new(0.0, 0.36, 0.82);
        x.to = 1.0;
        self.prompt = Some(Prompt { ask: k, title, hint, text, ids, x });
    }
    pub fn prompt_ok(&mut self) {
        let Some(p) = &mut self.prompt else { return };
        p.x.to = 0.0;
        self.ui.plat.keyboard(None);
        let t = p.text.trim().to_owned();
        let (ask, ids) = (p.ask.clone(), std::mem::take(&mut p.ids));
        let first = ids.first().copied();
        let u = &mut self.lib.user;
        match ask {
            Ask::NewAlbum if !t.is_empty() => {
                let id = u.albums.iter().map(|a| a.id).max().unwrap_or(0) + 1;
                u.albums.push(crate::library::Album { id, name: t, items: ids });
                self.sel = None;
                self.say(tr("Album created", "Album dibuat"));
            }
            Ask::RenameAlbum(a) if !t.is_empty() => u.albums.iter_mut().filter(|x| x.id == a).for_each(|x| x.name = t.clone()),
            Ask::NamePerson(p) => {
                if t.is_empty() {
                    u.people.remove(&p);
                } else if let Some(other) = u.people.iter().find(|(k, n)| **k != p && n.eq_ignore_ascii_case(&t)).map(|(k, _)| *k) {
                    // Same name, same person: join the two groups.
                    for f in self.lib.index.seen.values_mut().flat_map(|f| &mut f.faces) {
                        if f.person == p {
                            f.person = other;
                        }
                    }
                    self.indexer.touched();
                    self.say(tr("Merged with the same name", "Digabung dengan nama yang sama"));
                } else {
                    u.people.insert(p, t);
                }
            }
            Ask::Caption => {
                if let Some(i) = first {
                    if t.is_empty() { u.caption.remove(&i); } else { u.caption.insert(i, t); }
                }
            }
            Ask::NewShared if !t.is_empty() => return self.share_act(Sh::New(t, ids)),
            Ask::RenameShared(a) if !t.is_empty() => {
                self.hub.change(|s| s.album_mut(a).map(|x| x.name = t));
            }
            Ask::Host => self.hub.change(|s| s.host = t),
            Ask::Emoji(a, m) => {
                let e: String = t.split_whitespace().collect();
                if crate::share::is_emoji(&e) {
                    self.hub.change(|s| s.album_mut(a).map(|x| x.react(m, crate::share::HOST, &e)));
                } else if !e.is_empty() {
                    self.say(tr("Only emoji, please", "Hanya emoji"));
                }
            }
            Ask::Say(a, m) => {
                let now = self.ui.plat.now();
                self.hub.change(|s| s.album_mut(a).map(|x| x.comment(m, crate::share::HOST, &t, now)));
            }
            Ask::Word if !t.is_empty() => {
                if let Some(i) = first {
                    let w = u.keywords.entry(i).or_default();
                    if !w.contains(&t) {
                        w.push(t);
                    }
                }
            }
            _ => {}
        }
        self.changed();
    }
    /// Reads what the system keyboard typed since the last frame.
    pub fn poll_text(&mut self) {
        if self.prompt.is_none() && !self.typing {
            return;
        }
        self.ui.busy = true;
        let Some((t, enter)) = self.ui.plat.typed() else { return };
        if let Some(p) = self.prompt.as_mut().filter(|p| p.x.to > 0.0) {
            p.text = t;
            if enter {
                self.act(Act::PromptOk);
            }
        } else if self.typing {
            if self.query != t {
                self.query = t;
            }
            if enter {
                self.stop_typing();
            }
        }
    }

    // --------------------------------------------------------------------- drawing
    /// Menus over the editor and the player are dark, like everything there.
    pub fn over_dark(&mut self, draw: impl FnOnce(&mut Self)) {
        let th = self.ui.th;
        if self.editor.is_some() || self.show.is_some() {
            self.ui.th = Theme::new(true);
        }
        draw(self);
        self.ui.th = th;
    }
    pub fn draw_overlays(&mut self) {
        self.draw_talk();
        if let Some(mut m) = self.menu.take() {
            self.ui.run(&mut m.x);
            self.draw_menu(&mut m);
            if m.x.to > 0.0 || m.x.x > 0.02 {
                self.menu = Some(m);
            } else {
                self.ui.busy = true;
            }
        }
        if let Some(mut p) = self.prompt.take() {
            self.ui.run(&mut p.x);
            self.draw_prompt(&p);
            if p.x.to > 0.0 || p.x.x > 0.02 {
                self.prompt = Some(p);
            } else {
                self.ui.busy = true;
            }
        }
        self.draw_film();
        if let Some((s, at, mut x)) = self.toast.take() {
            let age = self.ui.time - at;
            // A save in progress keeps its notice up.
            x.to = (age < 2.0 || (self.saving > 0 && age < 60.0)) as u8 as f32;
            self.ui.run(&mut x);
            let t = x.x.max(0.0);
            let w = self.ui.cv.measure(&s, 15.0, 600).min(300.0) + 44.0;
            let y = self.ui.inset.top + 8.0 - (1.0 - t) * 70.0;
            let r = rect(self.ui.cv.w / 2.0 - w / 2.0, y, w, 44.0);
            self.ui.cv.backdrop();
            let mut g = self.ui.pane(r, 22.0);
            g.alpha = t.min(1.0);
            self.ui.cv.glass(g);
            let l = self.ui.th.label.a(t.min(1.0));
            self.ui.cv.label_max(&s, r.cx(), r.cy(), 15.0, 600, l, Align::Center, 300.0);
            if x.to > 0.0 || t > 0.02 {
                self.ui.busy = true;
                self.toast = Some((s, at, x));
            }
        }
    }

    /// How far a video being written has come.
    fn draw_film(&mut self) {
        let Some((p, mut x)) = self.film.take() else { return };
        self.ui.run(&mut x);
        let t = x.x.max(0.0);
        let f = p.done.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1000.0;
        // Below the buttons of a slideshow.
        let low = if self.show.is_some() { 60.0 } else { 0.0 };
        // Small after a moment, so the buttons under it can be used; a tap opens it again.
        let (since, mut wide) = self.film_wide;
        wide.to = if self.ui.time - since < 4.0 { 1.0 } else { 0.0 };
        self.ui.run(&mut wide);
        self.film_wide.1 = wide;
        let k = wide.x.clamp(0.0, 1.05);
        let (rw, rh) = (lerp(42.0, 270.0, k), lerp(42.0, 52.0, k));
        let r = rect((self.ui.cv.w - rw) / 2.0, self.ui.inset.top + 34.0 - rh / 2.0 + low - (1.0 - t) * (90.0 + low), rw, rh);
        self.ui.cv.backdrop();
        let mut g = self.ui.pane(r, rh / 2.0);
        g.alpha = t.min(1.0);
        self.ui.cv.glass(g);
        let l = self.ui.th.label.a(t.min(1.0));
        let cx = r.x + lerp(21.0, 28.0, k);
        self.ui.cv.ring(cx, r.cy(), 12.0, 3.4, 1.0, l.a(0.18));
        self.ui.cv.ring(cx, r.cy(), 12.0, 3.4, f.max(0.02), self.ui.th.blue);
        self.ui.hit(r, What::Block);
        self.ui.tap(r, Act::WideFilm);
        if k > 0.6 {
            let l = l.a(((k - 0.6) / 0.4).min(1.0));
            self.ui.cv.label(&format!("{} {:.0}%", tr("Saving video", "Menyimpan video"), f * 100.0), r.x + 52.0, r.cy(), 15.0, 600, l, Align::Left);
            self.ui.cv.icon("xmark", r.right() - 26.0, r.cy(), 15.0, l);
            self.ui.tap(rect(r.right() - 52.0, r.y, 52.0, r.h), Act::StopFilm);
        }
        self.ui.busy = true;
        if x.to > 0.0 || t > 0.02 {
            self.film = Some((p, x));
        }
    }
    fn draw_menu(&mut self, m: &mut Menu) {
        let s = self.ui.cv.screen();
        let t = m.x.x.max(0.0);
        let a = m.x.t();
        let open = m.x.to > 0.0;
        if open {
            self.ui.hits.clear();
            self.ui.hit(s, What::Block);
            self.ui.tap(s, Act::CloseMenu);
        }
        let th = self.ui.th;
        self.ui.cv.backdrop();
        // The lifted photo floats over a softened grid.
        let mut anchor = m.from;
        if let Some((id, from)) = m.peek {
            let mut g = Glass::new(s.inset(-30.0), 0.0, th.bg.a(0.25));
            (g.blur, g.refract, g.shadow, g.alpha) = (3.4, 0.0, 0.0, a);
            self.ui.cv.glass(g);
            if let Some(media) = self.lib.get(id) {
                let room = rect(30.0, self.ui.inset.top + 26.0, s.w - 60.0, s.h * 0.44);
                let full = room.fit(media.aspect());
                let r = Rect { x: lerp(from.x, full.x, t), y: lerp(from.y, full.y, t), w: lerp(from.w, full.w, t).max(1.0), h: lerp(from.h, full.h, t).max(1.0) };
                m.lifted = r;
                self.ui.cv.shadow(r, 22.0 * a, 26.0, Color::BLACK.a(0.32 * a));
                self.ui.thumb_uv(media, r, 22.0 * a, uv_crop(media.aspect(), &r), Color::WHITE);
                self.ui.tap(full, Act::Open(id));
                anchor = rect(full.cx() - 1.0, full.bottom() + 6.0, 2.0, 0.0);
            }
        }
        // Size and place: near the control, inside the screen.
        let w = 258.0;
        let th_ = if m.title.is_empty() { 0.0 } else { 24.0 + 17.0 * (self.ui.cv.measure(&m.title, 13.5, 600) / (w - 40.0)).ceil() };
        let gaps = m.items.iter().skip(1).filter(|i| i.gap).count() as f32 * 9.0;
        let content = th_ + m.items.len() as f32 * 43.0 + gaps + 16.0;
        let below = s.h - self.ui.inset.bottom - 20.0 - (anchor.bottom() + 8.0);
        let above = anchor.y - self.ui.inset.top - 16.0;
        let down = below >= content || below >= above || m.peek.is_some();
        let h = content.min(if down { below } else { above }).max(80.0);
        let x = (anchor.cx() - w / 2.0).clamp(14.0, s.w - w - 14.0);
        let y = if down { anchor.bottom() + 8.0 } else { anchor.y - 8.0 - h };
        let full = rect(x, y, w, h);
        // It grows out of the button like a drop being pulled open.
        let seed = if m.peek.is_some() { rect(anchor.cx() - 30.0, anchor.y, 60.0, 20.0) } else { m.from };
        let r = Rect { x: lerp(seed.x, full.x, t), y: lerp(seed.y, full.y, t), w: lerp(seed.w, full.w, t).max(8.0), h: lerp(seed.h, full.h, t).max(8.0) };
        let rad = lerp(seed.h.min(seed.w) / 2.0, 30.0, a);
        let mut g = self.ui.pane(r, rad);
        g.tint = th.glass.a(if th.dark { 0.62 } else { 0.70 });
        g.blur = 3.3;
        g.shadow = 0.24;
        g.alpha = (a * 3.0).min(1.0);
        self.ui.cv.glass(g);
        let pos = if open { self.ui.scroll(90, full, content, false) } else { 0.0 };
        self.ui.cv.save();
        self.ui.cv.clip(r.inset(1.0), 0.0);
        self.ui.cv.fade((a * 1.7 - 0.7).max(0.0));
        self.ui.cv.zoom(r.x, r.y, (r.w / full.w).min(1.2));
        let (ox, mut yy) = (r.x, r.y + 8.0 - pos);
        if th_ > 0.0 {
            self.ui.cv.paragraph(&m.title, rect(ox + 20.0, yy + 7.0, w - 40.0, 80.0), 13.5, 600, th.dim, Align::Left, 4);
            yy += th_;
        }
        for (i, it) in m.items.iter().enumerate() {
            if it.gap && i > 0 {
                self.ui.cv.fill(rect(ox + 20.0, yy + 4.0, w - 40.0, 0.7), th.sep);
                yy += 9.0;
            }
            let row = rect(ox, yy, w, 43.0);
            yy += 43.0;
            let held = self.ui.held(&it.act);
            if held > 0.0 {
                self.ui.cv.rrect(rect(ox + 8.0, row.y + 1.0, w - 16.0, 41.0), 20.0, th.label.a(0.09 * held.min(1.0)));
            }
            let c = if it.danger { th.red } else { th.label };
            if it.on {
                self.ui.cv.icon("checkmark_alt", ox + 22.0, row.cy(), 14.0, c);
            }
            if !it.icon.is_empty() {
                self.ui.cv.icon(it.icon, ox + 46.0, row.cy(), 20.0, c);
            }
            let tx = if it.icon.is_empty() { ox + 38.0 } else { ox + 66.0 };
            self.ui.cv.label_max(&it.text, tx, row.cy(), 16.0, 400, c, Align::Left, w - (tx - ox) - 16.0);
            if open && row.bottom() > r.y && row.y < r.bottom() {
                self.ui.tap(row, it.act.clone());
            }
        }
        self.ui.cv.restore();
    }

    fn draw_prompt(&mut self, p: &Prompt) {
        let s = self.ui.cv.screen();
        let t = p.x.x.max(0.0);
        let th = self.ui.th;
        self.ui.cv.fill(s, Color::BLACK.a(0.28 * p.x.t()));
        self.ui.hits.clear();
        self.ui.hit(s, What::Block);
        let w = 300.0;
        let h = 176.0;
        let mid = (s.h - self.ui.inset.keyboard) * 0.46;
        let r = rect(s.cx() - w / 2.0, mid - h / 2.0, w, h);
        self.ui.cv.save();
        self.ui.cv.fade(p.x.t());
        self.ui.cv.zoom(r.cx(), r.cy(), lerp(1.12, 1.0, t));
        self.ui.cv.backdrop();
        let mut g = self.ui.pane(r, 34.0);
        g.tint = th.glass.a(0.74);
        g.blur = 3.6;
        self.ui.cv.glass(g);
        self.ui.cv.label(p.title, r.x + 24.0, r.y + 34.0, 18.0, 700, th.label, Align::Left);
        let f = rect(r.x + 16.0, r.y + 58.0, w - 32.0, 44.0);
        self.ui.cv.rrect(f, 22.0, th.label.a(0.07));
        let tw = self.ui.cv.measure(&p.text, 16.5, 400);
        let off = (tw - (f.w - 36.0)).max(0.0);
        self.ui.cv.save();
        self.ui.cv.clip(f.inset(6.0), 0.0);
        if p.text.is_empty() {
            self.ui.cv.label(p.hint, f.x + 16.0, f.cy(), 16.5, 400, th.dim, Align::Left);
        } else {
            self.ui.cv.label(&p.text, f.x + 16.0 - off, f.cy(), 16.5, 400, th.label, Align::Left);
        }
        if (self.ui.time * 1.8) as i64 % 2 == 0 {
            self.ui.cv.rrect(rect(f.x + 17.0 - off + tw, f.cy() - 11.0, 2.0, 22.0), 1.0, th.blue);
        }
        self.ui.cv.restore();
        let bw = (w - 42.0) / 2.0;
        for (i, (n, a, c)) in [(tr("Cancel", "Batal"), Act::PromptCancel, th.label.a(0.08)), (tr("Save", "Simpan"), Act::PromptOk, th.blue)].into_iter().enumerate() {
            let b = rect(r.x + 16.0 + i as f32 * (bw + 10.0), r.bottom() - 60.0, bw, 44.0);
            let k = self.ui.held(&a);
            self.ui.cv.rrect(b.inset(-k * 1.5), 22.0, c);
            self.ui.cv.label(n, b.cx(), b.cy(), 16.0, 600, if i == 1 { Color::WHITE } else { th.label }, Align::Center);
            self.ui.tap(b, a);
        }
        self.ui.cv.restore();
    }
}
