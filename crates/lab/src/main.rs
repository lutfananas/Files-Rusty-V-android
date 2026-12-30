//! Runs the real app and renderer without a phone: contact sheets, scripted screenshots, timings.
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
        c => anyhow::bail!("unknown command {c:?}"),
    }
    Ok(())
}
