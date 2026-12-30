//! Runs the real app and renderer without a phone: contact sheets, scripted screenshots, timings.
mod dng;
mod film;
mod phone;
use anyhow::{Context, Result};
use lumina::edit::{self, Adj, Recipe, look};
use lumina::gfx::{self, Image};

pub fn open(path: &str) -> Result<Image> {
    let i = image::open(path).with_context(|| path.to_owned())?.into_rgba8();
    Ok(Image { w: i.width(), h: i.height(), px: i.into_raw() })
}
pub fn save(path: &str, i: &Image) -> Result<()> {
    let rgb: Vec<u8> = i.px.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    Ok(image::save_buffer(path, &rgb, i.w, i.h, image::ExtendedColorType::Rgb8)?)
}
fn sheet(items: &[Image], cols: u32) -> Image {
    let (w, h) = (items[0].w, items[0].h);
    let rows = (items.len() as u32).div_ceil(cols);
    let mut s = Image { w: w * cols, h: h * rows, px: vec![20; (w * cols * h * rows * 4) as usize] };
    for (n, i) in items.iter().enumerate() {
        let (x, y) = (n as u32 % cols * w, n as u32 / cols * h);
        for r in 0..h {
            let d = (((y + r) * s.w + x) * 4) as usize;
            s.px[d..d + (w * 4) as usize].copy_from_slice(&i.px[(r * w * 4) as usize..((r + 1) * w * 4) as usize]);
        }
    }
    s
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    let inst = gfx::instance();
    let r = gfx::Renderer::new(&inst, None)?;
    let dev = r.dev.clone();
    let neutral = dev.lut(&look::NEUTRAL.bake(0.0, 0.0));
    match arg(0) {
        // looks <photo> <out>: the photo in every look
        "looks" => {
            let img = open(arg(1))?;
            let base = dev.photo_tex(&img, &neutral);
            let k = 300.0 / img.w.max(img.h) as f32;
            let (w, h) = ((img.w as f32 * k) as u32, (img.h as f32 * k) as u32);
            let mut out = vec![dev.develop(&base, &Recipe::default().params(1.0, 1.0), w, h)?];
            for l in look::LOOKS {
                let t = dev.with_look(&base, &dev.lut(&l.bake(0.0, 0.0)));
                let rec = Recipe { look: l.id.into(), ..Default::default() };
                out.push(dev.develop(&t, &rec.params(img.w as f32, img.h as f32), w, h)?);
            }
            save(arg(2), &sheet(&out, 7))?;
        }
        // adjust <photo> <out>: each slider at -1 and +1, plus Auto
        "adjust" => {
            let img = open(arg(1))?;
            let t = dev.photo_tex(&img, &neutral);
            let k = 300.0 / img.w.max(img.h) as f32;
            let (w, h) = ((img.w as f32 * k) as u32, (img.h as f32 * k) as u32);
            let mut out = vec![];
            let mut push = |rec: Recipe| -> Result<()> {
                out.push(dev.develop(&t, &rec.params(img.w as f32, img.h as f32), w, h)?);
                Ok(())
            };
            push(Recipe::default())?;
            let mut a = Recipe::default();
            edit::auto::apply(&mut a, &edit::auto::enhance(&img), 1.0);
            println!("auto {:?}", a.adj);
            push(a)?;
            for k in Adj::ALL {
                for v in [-1.0, 1.0] {
                    if v > 0.0 || !k.one_sided() {
                        let mut r = Recipe::default();
                        r.adj[k as usize] = v;
                        push(r)?;
                    }
                }
            }
            save(arg(2), &sheet(&out, 7))?;
        }
        // ml <photo>...: labels, faces, timing; subject cut-outs go to /tmp-like dir given by LAB_OUT
        "ml" => {
            let mut people = lumina::ml::People::default();
            for p in &args[1..] {
                let img = open(p)?.fit_within(800);
                let t = std::time::Instant::now();
                let mut f = lumina::ml::analyse(&img);
                f.faces.iter_mut().for_each(|x| people.assign(x));
                let l: Vec<_> = f.labels.iter().map(|l| lumina::ml::label_name(*l)).chain(f.labels.iter().filter(|l| **l >= 1000).map(|l| lumina::ml::label_words(*l))).collect();
                println!("{} {:?} faces {:?} doc {} sharp {:.2} {:?}", p.rsplit('/').next().unwrap(), l, f.faces.iter().map(|x| x.person).collect::<Vec<_>>(), f.doc, f.sharp, t.elapsed());
            }
        }
        // read <photo>...: the writing in photos
        "read" => {
            for p in &args[1..] {
                let img = open(p)?.fit_within(2400);
                let t = std::time::Instant::now();
                let v = lumina::ml::text::read(&img)?;
                println!("== {} {:.0?}\n{}", p.rsplit('/').next().unwrap(), t.elapsed(), lumina::ml::text::plain(&v));
                println!("   {:?} id {}", lumina::ml::text::finds(&lumina::ml::text::plain(&v)), lumina::ml::text::identity(&lumina::ml::text::plain(&v)));
            }
        }
        "cut" => {
            let t = std::time::Instant::now();
            let mut c = lumina::ml::cut_out(&open(arg(1))?.fit_within(800))?;
            println!("{:?}", t.elapsed());
            c.px.chunks_exact_mut(4).for_each(|p| (0..3).for_each(|i| p[i] = ((p[i] as u32 * p[3] as u32 + [40, 160, 90][i] * (255 - p[3] as u32)) / 255) as u8));
            save(arg(2), &c)?;
        }
        // dng <photo> <out.dng> <scale> <exposure>: what a sensor would have seen, 1.6 stops of sky lost to white
        "dng" => {
            let i = open(arg(1))?;
            let (k, ev): (f32, f32) = (arg(3).parse()?, arg(4).parse()?);
            let (w, h) = ((i.w as f32 * k) as usize / 2 * 2, (i.h as f32 * k) as usize / 2 * 2);
            let lin = |v: u8| { let v = v as f32 / 255.0; if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } };
            let d = dng::dng(w, h, &dng::Shot { turn: 1, baseline: 0.0, lens: true }, |x, y| {
                let p = (((y as f32 / k) as u32).min(i.h - 1) * i.w + ((x as f32 / k) as u32).min(i.w - 1)) as usize * 4;
                std::array::from_fn(|c| { let v = lin(i.px[p + c]); v * (1.0 + 2.0 * v * v) * ev.exp2() })
            });
            std::fs::write(arg(2), d)?;
        }
        // raw <file> <out> <max>: developed, with its map of light beside it
        "raw" => {
            let t = std::time::Instant::now();
            let p = lumina::raw::open(std::fs::File::open(arg(1))?, arg(3).parse()?)?;
            println!("{}x{} deep {} light {:?} in {:?}", p.w, p.h, p.deep, p.gain.as_ref().map(|g| (g.w, g.h, g.cap)), t.elapsed());
            let g = p.gain.as_ref().map(|g| Image { w: g.w, h: g.h, px: g.px.iter().flat_map(|v| [(gfx::unhalf(v[1]) / g.cap[1] * 255.0) as u8; 4]).collect() });
            let i = p.plain().img;
            save(arg(2), &match g { Some(g) => sheet(&[i.fit_within(1000), g.resized(i.fit_within(1000).w, i.fit_within(1000).h)], 2), None => i })?;
        }
        // heal <photo> <out> x y w h (fractions), extend <photo> <out>
        "heal" => {
            let mut img = open(arg(1))?;
            let v: Vec<f32> = args[3..7].iter().map(|s| s.parse().unwrap()).collect();
            let s = edit::Stroke { tool: 3, color: [0.0; 4], width: v[2], pts: vec![[v[0], v[1]], [v[0], v[1] + v[3]]] };
            let t = std::time::Instant::now();
            img = edit::run_op(img, &edit::PixelOp::Heal(s));
            println!("{:?}", t.elapsed());
            save(arg(2), &img)?;
        }
        "extend" => {
            let t = std::time::Instant::now();
            let img = edit::fill::extend(&open(arg(1))?, [0.2, 0.1, 0.2, 0.1]);
            println!("{:?}", t.elapsed());
            save(arg(2), &img)?;
        }
        // near <photo> <out>, reframe <photo> <out> x y z, blur <photo> <out> amount
        "near" => {
            let img = open(arg(1))?;
            let t = std::time::Instant::now();
            let n = lumina::ml::depth::near(&img)?;
            println!("{:?} pivot {:.2}", t.elapsed(), n.pivot);
            save(arg(2), &Image { w: n.w, h: n.h, px: n.v.iter().flat_map(|v| [(v * 255.0) as u8; 4]).collect() })?;
        }
        "reframe" => {
            let c: Vec<f32> = args[3..6].iter().map(|s| s.parse().unwrap()).collect();
            let img = open(arg(1))?;
            let t = std::time::Instant::now();
            // The live preview beside the finished picture.
            let n = lumina::ml::depth::near(&img)?;
            let tex = dev.with_near(&dev.photo_tex(&img, &neutral), n.w, n.h, &n.v);
            let live = dev.develop(&tex, &gfx::PhotoParams { cam: [c[0], c[1], c[2], n.pivot], ..Default::default() }, img.w, img.h)?;
            let out = edit::run_op(img, &edit::PixelOp::Reframe([c[0], c[1], c[2]]));
            println!("{:?}", t.elapsed());
            save(arg(2), &sheet(&[live, out], 2))?;
        }
        "blur" => {
            let r = Recipe { blur: arg(3).parse()?, ..Default::default() };
            save(arg(2), &lumina::ui::render(&dev, open(arg(1))?.into(), &r)?.0)?;
        }
        // music <out dir>
        "music" => std::thread::scope(|s| {
            for k in 0..lumina::music::MOODS.len() {
                s.spawn(move || {
                    let t = std::time::Instant::now();
                    println!("{:?} {:.1} s", lumina::music::file(arg(1).as_ref(), k), t.elapsed().as_secs_f32());
                });
            }
        }),
        // show <out dir> <style> <pace> <file>…
        "show" => phone::show(r, arg(1), arg(2).parse()?, arg(3).parse()?, &std::env::args().skip(5).collect::<Vec<_>>())?,
        // film <video> <out dir> <recipe json>
        "film" => phone::edit(&r, arg(1), arg(2), &serde_json::from_str(arg(3))?)?,
        // app <photo dir> <script>: the whole app on a pretend phone
        "app" => phone::run(r, arg(1), arg(2))?,
        c => anyhow::bail!("unknown command {c:?}"),
    }
    Ok(())
}
