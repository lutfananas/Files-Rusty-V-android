//! Text shaping and the glyph/icon atlases.
use cosmic_text::{
    Attrs, Buffer, CacheKey, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent, Weight, Wrap,
    fontdb,
};
use std::{collections::HashMap, rc::Rc};

pub const ATLAS: u32 = 2048;
pub const COLOR_ATLAS: u32 = 1024;

/// Shelf packer: glyphs arrive in similar heights, so shelves stay tight.
pub struct Packer {
    size: u32,
    shelves: Vec<(u32, u32, u32)>, // y, height, next x
    bottom: u32,
}
impl Packer {
    pub fn new(size: u32) -> Self {
        Self { size, shelves: vec![], bottom: 0 }
    }
    pub fn alloc(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let (w, h) = (w + 2, h + 2);
        for s in &mut self.shelves {
            if s.1 >= h && s.1 <= h + h / 3 + 2 && s.2 + w <= self.size {
                let x = s.2;
                s.2 += w;
                return Some((x + 1, s.0 + 1));
            }
        }
        if self.bottom + h > self.size || w > self.size {
            return None;
        }
        self.shelves.push((self.bottom, h, w));
        self.bottom += h;
        Some((1, self.bottom - h + 1))
    }
}

#[derive(Clone, Copy)]
pub struct Sprite {
    pub uv: [f32; 4],
    pub left: f32,
    pub top: f32,
    pub w: f32,
    pub h: f32,
    pub color: bool,
}

pub struct Upload {
    pub color: bool,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct LayoutKey {
    text: String,
    size: u32,
    weight: u16,
    width: u32,
    lines: u16,
}

pub struct Layout {
    /// First glyph and width of every line.
    pub lines: Vec<(usize, f32)>,
    pub glyphs: Vec<(CacheKey, f32, f32)>,
    pub w: f32,
    pub h: f32,
}

/// Draws a colour emoji: the picture (colours already multiplied by alpha), and where its left edge
/// and its top lie as seen from the start of the baseline.
pub type EmojiPainter = Box<dyn Fn(&str, f32) -> Option<(super::Image, f32, f32)>>;

/// Splits a text into pieces, and tells which are emoji.
fn pieces(t: &str) -> Vec<(&str, bool)> {
    let (mut out, mut from, mut was, mut join) = (vec![], 0, false, false);
    let mut it = t.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        let coloured = it.peek().is_some_and(|n| n.1 == '\u{FE0F}');
        let is = match c as u32 {
            0x200D | 0xFE0F | 0xE0020..=0xE007F => was,
            0x1F000..=0x1FAFF => true,
            0x231A | 0x231B | 0x23E9..=0x23EC | 0x23F0 | 0x23F3 | 0x25FD | 0x25FE | 0x2614 | 0x2615 | 0x2648..=0x2653 | 0x267F | 0x2693 | 0x26A1 | 0x26AA | 0x26AB | 0x26BD | 0x26BE | 0x26C4 | 0x26C5 | 0x26CE | 0x26D4 | 0x26EA => true,
            0x26F2 | 0x26F3 | 0x26F5 | 0x26FA | 0x26FD | 0x2705 | 0x270A | 0x270B | 0x2728 | 0x274C | 0x274E | 0x2753..=0x2755 | 0x2757 | 0x2795..=0x2797 | 0x27B0 | 0x27BF | 0x2B1B | 0x2B1C | 0x2B50 | 0x2B55 => true,
            0xA9 | 0xAE | 0x203C..=0x3299 => coloured || (was && join),
            _ => false,
        };
        join = c == '\u{200D}';
        if is != was {
            if i > from {
                out.push((&t[from..i], was));
            }
            (from, was) = (i, is);
        }
    }
    if from < t.len() {
        out.push((&t[from..], was));
    }
    out
}

pub struct TextEngine {
    /// Where the system draws emoji itself, because their fonts come in ever new formats.
    pub emoji: Option<EmojiPainter>,
    emoji_font: Option<(String, Vec<fontdb::ID>)>,
    /// What an emoji glyph stands for.
    emoji_text: HashMap<(fontdb::ID, u16), String>,
    fonts: FontSystem,
    swash: SwashCache,
    layouts: HashMap<LayoutKey, (Rc<Layout>, u64)>,
    glyphs: HashMap<CacheKey, Option<Sprite>>,
    icons: HashMap<&'static str, (tiny_skia::Path, bool)>,
    icon_sprites: HashMap<(&'static str, u32), Option<Sprite>>,
    pack: Packer,
    pack_color: Packer,
    pub uploads: Vec<Upload>,
    frame: u64,
    overflow: bool,
}

fn parse_icons() -> HashMap<&'static str, (tiny_skia::Path, bool)> {
    let src: &'static str = include_str!("../../../../assets/icons.tsv");
    src.lines()
        .filter_map(|l| {
            let mut it = l.split('\t');
            let (name, rule, d) = (it.next()?, it.next()?, it.next()?);
            let bez = kurbo::BezPath::from_svg(d).ok()?;
            let mut pb = tiny_skia::PathBuilder::new();
            let f = |p: kurbo::Point| (p.x as f32, p.y as f32);
            for el in bez.elements() {
                match *el {
                    kurbo::PathEl::MoveTo(p) => pb.move_to(f(p).0, f(p).1),
                    kurbo::PathEl::LineTo(p) => pb.line_to(f(p).0, f(p).1),
                    kurbo::PathEl::QuadTo(a, p) => pb.quad_to(f(a).0, f(a).1, f(p).0, f(p).1),
                    kurbo::PathEl::CurveTo(a, b, p) => pb.cubic_to(f(a).0, f(a).1, f(b).0, f(b).1, f(p).0, f(p).1),
                    kurbo::PathEl::ClosePath => pb.close(),
                }
            }
            Some((name, (pb.finish()?, rule == "e")))
        })
        .collect()
}

impl TextEngine {
    pub fn new(font_dirs: &[&str]) -> Self {
        let mut db = fontdb::Database::new();
        db.load_font_data(include_bytes!("../../../../assets/Inter.ttf").to_vec());
        for d in font_dirs {
            db.load_fonts_dir(d);
        }
        db.set_sans_serif_family("Inter Variable");
        let emoji = db.faces().find_map(|f| f.families.iter().map(|n| &n.0).find(|n| n.to_lowercase().ends_with("emoji")).cloned());
        let emoji_font = emoji.map(|n| (n.clone(), db.faces().filter(|f| f.families.iter().any(|x| x.0 == n)).map(|f| f.id).collect()));
        Self {
            emoji: None,
            emoji_font,
            emoji_text: HashMap::new(),
            fonts: FontSystem::new_with_locale_and_db("en-US".into(), db),
            swash: SwashCache::new(),
            layouts: HashMap::new(),
            glyphs: HashMap::new(),
            icons: parse_icons(),
            icon_sprites: HashMap::new(),
            pack: Packer::new(ATLAS),
            pack_color: Packer::new(COLOR_ATLAS),
            uploads: vec![],
            frame: 0,
            overflow: false,
        }
    }

    /// Once per frame: drop layouts nobody used lately, and rebuild a full atlas.
    pub fn begin_frame(&mut self) {
        self.frame += 1;
        let f = self.frame;
        if f % 240 == 0 {
            self.layouts.retain(|_, v| f - v.1 < 480);
        }
        if std::mem::take(&mut self.overflow) {
            self.pack = Packer::new(ATLAS);
            self.pack_color = Packer::new(COLOR_ATLAS);
            self.glyphs.clear();
            self.icon_sprites.clear();
        }
    }

    /// `size` and `width` are in physical pixels. `lines` caps the line count (0 = unlimited).
    pub fn layout(&mut self, text: &str, size: f32, weight: u16, width: Option<f32>, lines: u16) -> Rc<Layout> {
        let key = LayoutKey {
            text: text.to_owned(),
            size: size.to_bits(),
            weight,
            width: width.map_or(0, |w| w.max(1.0).to_bits()),
            lines,
        };
        let frame = self.frame;
        if let Some(l) = self.layouts.get_mut(&key) {
            l.1 = frame;
            return l.0.clone();
        }
        let one = lines == 1;
        let mut l = self.shape(text, size, weight, if one { None } else { width }, lines);
        if let (true, Some(w)) = (one, width) {
            if l.w > w {
                // Ellipsis by bisection on character count.
                let chars: Vec<char> = text.chars().collect();
                let (mut lo, mut hi) = (0, chars.len());
                while lo + 1 < hi {
                    let mid = (lo + hi) / 2;
                    let s: String = chars[..mid].iter().collect::<String>().trim_end().to_owned() + "…";
                    if self.shape(&s, size, weight, None, 1).w <= w { lo = mid } else { hi = mid }
                }
                let s: String = chars[..lo].iter().collect::<String>().trim_end().to_owned() + "…";
                l = self.shape(&s, size, weight, None, 1);
            }
        }
        let l = Rc::new(l);
        self.layouts.insert(key, (l.clone(), frame));
        l
    }

    fn shape(&mut self, text: &str, size: f32, weight: u16, width: Option<f32>, lines: u16) -> Layout {
        let lh = (size * 1.26).round();
        let mut buf = Buffer::new(&mut self.fonts, Metrics::new(size, lh));
        buf.set_wrap(if width.is_some() { Wrap::WordOrGlyph } else { Wrap::None });
        buf.set_size(width, None);
        // Large text is set tighter, like a display cut.
        let tracking = if size > 60.0 { -0.022 } else { -0.011 };
        let attrs = Attrs::new()
            .family(Family::Name("Inter Variable"))
            .weight(Weight(weight))
            .letter_spacing(tracking);
        let emoji = self.emoji_font.as_ref().map(|f| (f, pieces(text))).filter(|p| p.1.iter().any(|x| x.1));
        match &emoji {
            Some((f, p)) => {
                let other = attrs.clone().family(Family::Name(&f.0)).weight(Weight::NORMAL);
                buf.set_rich_text(p.iter().map(|(t, e)| (*t, if *e { other.clone() } else { attrs.clone() })), &attrs, Shaping::Advanced, None);
            }
            None => buf.set_text(text, &attrs, Shaping::Advanced, None),
        }
        buf.shape_until_scroll(&mut self.fonts, false);
        let mut out = Layout { glyphs: vec![], lines: vec![], w: 0.0, h: 0.0 };
        for (n, run) in buf.layout_runs().enumerate() {
            if lines > 0 && n >= lines as usize {
                break;
            }
            out.lines.push((out.glyphs.len(), run.line_w));
            out.w = out.w.max(run.line_w);
            out.h = run.line_top + run.line_height;
            for g in run.glyphs {
                let p = g.physical((0.0, run.line_y), 1.0);
                if emoji.as_ref().is_some_and(|e| e.0.1.contains(&g.font_id)) {
                    self.emoji_text.entry((g.font_id, g.glyph_id)).or_insert_with(|| run.text.get(g.start..g.end).unwrap_or_default().to_owned());
                }
                out.glyphs.push((p.cache_key, p.x as f32, p.y as f32));
            }
        }
        out
    }

    pub fn glyph(&mut self, key: CacheKey) -> Option<Sprite> {
        if let Some(s) = self.glyphs.get(&key) {
            return *s;
        }
        if let (Some(paint), Some(t)) = (&self.emoji, self.emoji_text.get(&(key.font_id, key.glyph_id))) {
            let made = paint(t, f32::from_bits(key.font_size_bits));
            let s = made.and_then(|(img, left, top)| self.place(img.w, img.h, img.px, true, left, top));
            self.glyphs.insert(key, s);
            return s;
        }
        let img = self.swash.get_image_uncached(&mut self.fonts, key);
        let sprite = img.and_then(|img| {
            let (w, h) = (img.placement.width, img.placement.height);
            if w == 0 || h == 0 {
                return None;
            }
            let color = matches!(img.content, SwashContent::Color);
            let data = match img.content {
                SwashContent::SubpixelMask => img.data.chunks(4).map(|c| c[1]).collect(),
                _ => img.data,
            };
            self.add(w, h, data, color, img.placement.left as f32, img.placement.top as f32)
        });
        self.glyphs.insert(key, sprite);
        sprite
    }

    fn add(&mut self, w: u32, h: u32, mut data: Vec<u8>, color: bool, left: f32, top: f32) -> Option<Sprite> {
        if color {
            for p in data.chunks_mut(4) {
                for i in 0..3 {
                    p[i] = (p[i] as u32 * p[3] as u32 / 255) as u8;
                }
            }
        }
        self.place(w, h, data, color, left, top)
    }
    fn place(&mut self, w: u32, h: u32, data: Vec<u8>, color: bool, left: f32, top: f32) -> Option<Sprite> {
        let (pack, size) = if color { (&mut self.pack_color, COLOR_ATLAS) } else { (&mut self.pack, ATLAS) };
        let Some((x, y)) = pack.alloc(w, h) else {
            self.overflow = true;
            return None;
        };
        self.uploads.push(Upload { color, x, y, w, h, data });
        let s = size as f32;
        Some(Sprite {
            uv: [x as f32 / s, y as f32 / s, (x + w) as f32 / s, (y + h) as f32 / s],
            left,
            top,
            w: w as f32,
            h: h as f32,
            color,
        })
    }

    pub fn icon(&mut self, name: &'static str, px: u32) -> Option<Sprite> {
        if let Some(s) = self.icon_sprites.get(&(name, px)) {
            return *s;
        }
        let sprite = self.icons.get(name).and_then(|(path, eo)| {
            let mut pm = tiny_skia::Pixmap::new(px, px)?;
            let rule = if *eo { tiny_skia::FillRule::EvenOdd } else { tiny_skia::FillRule::Winding };
            let k = px as f32 / 56.0;
            let mut paint = tiny_skia::Paint::default();
            paint.set_color_rgba8(255, 255, 255, 255);
            // A few icons come from a smaller artboard: put those in the middle. Small optical offsets stay.
            let b = path.bounds();
            let off = |lo: f32, hi: f32| { let d = 28.0 - (lo + hi) / 2.0; if d.abs() > 3.0 { d } else { 0.0 } };
            let t = tiny_skia::Transform::from_translate(off(b.left(), b.right()), off(b.top(), b.bottom())).post_scale(k, k);
            pm.fill_path(path, &paint, rule, t, None);
            Some(pm.data().chunks(4).map(|p| p[3]).collect::<Vec<u8>>())
        });
        debug_assert!(sprite.is_some(), "unknown icon {name}");
        let sprite = sprite.and_then(|d| self.add(px, px, d, false, 0.0, 0.0));
        self.icon_sprites.insert((name, px), sprite);
        sprite
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packer_never_overlaps() {
        let mut p = Packer::new(256);
        let mut got: Vec<(u32, u32, u32, u32)> = vec![];
        for i in 0..400u32 {
            let (w, h) = (5 + i * 7 % 23, 6 + i * 5 % 19);
            if let Some((x, y)) = p.alloc(w, h) {
                assert!(x + w <= 256 && y + h <= 256);
                for g in &got {
                    assert!(x + w <= g.0 || g.0 + g.2 <= x || y + h <= g.1 || g.1 + g.3 <= y);
                }
                got.push((x, y, w, h));
            }
        }
        assert!(got.len() > 100);
    }
    #[test]
    fn text_is_ellipsized_and_icons_parse() {
        let mut t = TextEngine::new(&[]);
        let full = t.layout("A fairly long album title", 40.0, 600, None, 1).w;
        assert!(full > 200.0);
        assert!(t.layout("A fairly long album title", 40.0, 600, Some(180.0), 1).w <= 180.0);
        assert!(t.icons.len() > 140);
        assert!(t.icon("heart", 60).is_some());
        // The variable font must react to weight.
        assert!(t.layout("Library", 40.0, 700, None, 1).w > t.layout("Library", 40.0, 400, None, 1).w);
    }
    #[test]
    fn emoji_are_told_from_text() {
        let p = |t| pieces(t).into_iter().map(|p| format!("{}{}", if p.1 { "!" } else { "" }, p.0)).collect::<Vec<_>>().join("|");
        assert_eq!(p("Hi 😍👍🏽 you"), "Hi |!😍👍🏽| you");
        assert_eq!(p("❤️ 5 • ★"), "!❤️| 5 • ★");
        assert_eq!(p("🙋‍♂️a"), "!🙋‍♂️|a");
        assert_eq!(p(""), "");
        assert_eq!(p("© 2026 →"), "© 2026 →");
    }
}
