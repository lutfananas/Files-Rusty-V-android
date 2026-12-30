//! The classes inside a JAR or APK, with what they offer.
use std::io::Read;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Class {
    pub name: String,
    pub parent: String,
    /// "method(Args)Result" and "field:Type", without the private ones.
    pub offers: Vec<String>,
}

/// Every class of all dex files in the archive. `full` says for which ones the insides are wanted.
pub fn archive(d: &[u8], full: &dyn Fn(&str) -> bool) -> Option<Vec<Class>> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(d)).ok()?;
    let mut v = vec![];
    for i in 0..z.len() {
        let Ok(mut f) = z.by_index(i) else { continue };
        if !f.name().starts_with("classes") || !f.name().ends_with(".dex") || f.size() > 256 << 20 {
            continue;
        }
        let mut b = vec![];
        if f.read_to_end(&mut b).is_ok() {
            v.extend(dex(&b, full));
        }
    }
    Some(v)
}

fn dex(d: &[u8], full: &dyn Fn(&str) -> bool) -> Vec<Class> {
    let (mut v, mut at) = (vec![], 0);
    // Newer files hold several of them one after another, with common offsets.
    while d.get(at..at + 4) == Some(b"dex\n") {
        let shared = d.get(at + 4..at + 7).is_some_and(|n| n >= b"041".as_slice());
        let base = if shared { 0 } else { at };
        one(&d[base..], at - base, full, &mut v);
        let size = d.get(at + 0x20..at + 0x24).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()) as usize);
        if size < 0x70 {
            break;
        }
        at += size;
    }
    v
}

fn leb(d: &[u8], p: &mut usize) -> Option<usize> {
    let (mut v, mut s) = (0usize, 0);
    loop {
        let b = *d.get(*p)?;
        *p += 1;
        v |= ((b & 0x7F) as usize) << s;
        s += 7;
        if b < 0x80 || s > 28 {
            return Some(v);
        }
    }
}
/// `Ljava/lang/String;` as `java.lang.String`.
fn plain(t: &str) -> String {
    let n = t.chars().take_while(|c| *c == '[').count();
    let k = &t[n..];
    let s = match k {
        "V" => "void".into(),
        "Z" => "boolean".into(),
        "B" => "byte".into(),
        "S" => "short".into(),
        "C" => "char".into(),
        "I" => "int".into(),
        "J" => "long".into(),
        "F" => "float".into(),
        "D" => "double".into(),
        _ => k.trim_start_matches('L').trim_end_matches(';').replace('/', "."),
    };
    s + &"[]".repeat(n)
}

fn one(d: &[u8], h: usize, full: &dyn Fn(&str) -> bool, out: &mut Vec<Class>) -> Option<()> {
    let n32 = |p: usize| Some(u32::from_le_bytes(d.get(p..p.checked_add(4)?)?.try_into().ok()?) as usize);
    let n16 = |p: usize| Some(u16::from_le_bytes(d.get(p..p.checked_add(2)?)?.try_into().ok()?) as usize);
    let part = |k: usize| Some((n32(h + 0x38 + k * 8)?, n32(h + 0x3C + k * 8)?));
    let (strings, types, protos, fields, methods, classes) = (part(0)?, part(1)?, part(2)?, part(3)?, part(4)?, part(5)?);
    let string = |i: usize| -> Option<String> {
        let mut p = n32((i < strings.0).then_some(strings.1 + i * 4)?)?;
        leb(d, &mut p)?;
        let t = d.get(p..)?;
        Some(String::from_utf8_lossy(&t[..t.iter().position(|c| *c == 0)?]).into_owned())
    };
    let kind = |i: usize| string(n32((i < types.0).then_some(types.1 + i * 4)?)?);
    for c in 0..classes.0.min(200_000) {
        let e = classes.1 + c * 32;
        let Some(name) = n32(e).and_then(kind) else { break };
        let mut k = Class { name: plain(&name), parent: n32(e + 8).and_then(kind).map(|p| plain(&p)).unwrap_or_default(), offers: vec![] };
        let data = n32(e + 24).unwrap_or(0);
        if data > 0 && full(&k.name) {
            let mut p = data;
            let mut read = || -> Option<()> {
                let n = [leb(d, &mut p)?, leb(d, &mut p)?, leb(d, &mut p)?, leb(d, &mut p)?];
                for (g, n) in n.into_iter().enumerate() {
                    let mut i = 0;
                    for _ in 0..n.min(70_000) {
                        i += leb(d, &mut p)?;
                        let access = leb(d, &mut p)?;
                        if g >= 2 {
                            leb(d, &mut p)?;
                        }
                        // Private or made by the compiler.
                        if access & 0x1002 != 0 {
                            continue;
                        }
                        let fixed = if access & 8 != 0 { "static " } else { "" };
                        if g < 2 {
                            let f = fields.1 + i * 8;
                            k.offers.push(format!("{fixed}{}: {}", string(n32(f + 4)?)?, plain(&kind(n16(f + 2)?)?)));
                        } else {
                            let m = methods.1 + i * 8;
                            let pr = protos.1 + n16(m + 2)? * 12;
                            let (back, list) = (plain(&kind(n32(pr + 4)?)?), n32(pr + 8)?);
                            let args: Vec<String> = if list == 0 { vec![] } else { (0..n32(list)?.min(255)).map(|a| Some(plain(&kind(n16(list + 4 + a * 2)?)?))).collect::<Option<_>>()? };
                            k.offers.push(format!("{fixed}{}({}) {back}", string(n32(m + 4)?)?, args.join(", ")));
                        }
                    }
                }
                Some(())
            };
            read();
        }
        out.push(k);
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Reads a real dex archive when the machine has one: PROBE_JAR=<file> cargo test -p probe
    #[test]
    fn reads_a_real_archive() {
        let Ok(p) = std::env::var("PROBE_JAR") else { return };
        let v = archive(&std::fs::read(p).unwrap(), &|_| true).unwrap();
        assert!(v.len() > 50, "{}", v.len());
        assert!(v.iter().all(|c| !c.name.is_empty() && !c.name.contains('/')));
        assert!(v.iter().any(|c| c.offers.iter().any(|o| o.contains("(java.lang.String"))));
        println!("{} classes, e.g. {:#?}", v.len(), v.iter().find(|c| c.offers.len() > 3));
    }
    #[test]
    fn damaged_files_end_quietly() {
        let mut d = vec![0u8; 0x200];
        d[..8].copy_from_slice(b"dex\n039\0");
        for i in 0..0x70 {
            for v in [0xFF, 0x7F, 0x20] {
                let mut b = d.clone();
                b[0x20..0x70].fill(0x40);
                b[i.max(8)] = v;
                dex(&b, &|_| true);
            }
        }
        assert_eq!(plain("[[Ljava/lang/String;"), "java.lang.String[][]");
    }
}
