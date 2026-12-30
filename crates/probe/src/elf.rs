//! What a native library needs and offers.
#[derive(Debug, Default, PartialEq)]
pub struct Lib {
    pub bits: u8,
    pub soname: String,
    pub needs: Vec<String>,
    /// Defined, visible names.
    pub offers: Vec<String>,
}

pub fn read(d: &[u8]) -> Option<Lib> {
    if !d.starts_with(b"\x7fELF") || *d.get(5)? != 1 {
        return None;
    }
    let wide = *d.get(4)? == 2;
    let n16 = |p: usize| Some(u16::from_le_bytes(d.get(p..p.checked_add(2)?)?.try_into().ok()?) as usize);
    let n32 = |p: usize| Some(u32::from_le_bytes(d.get(p..p.checked_add(4)?)?.try_into().ok()?) as usize);
    let n64 = |p: usize| Some(u64::from_le_bytes(d.get(p..p.checked_add(8)?)?.try_into().ok()?) as usize);
    let word = |p: usize| if wide { n64(p) } else { n32(p) };
    let (at, size, count) = if wide { (n64(0x28)?, n16(0x3A)?, n16(0x3C)?) } else { (n32(0x20)?, n16(0x2E)?, n16(0x30)?) };
    // Kind, offset, size, link of every section.
    let sec = |i: usize| -> Option<(usize, usize, usize, usize)> {
        let s = at.checked_add(i * size)?;
        if wide { Some((n32(s + 4)?, n64(s + 0x18)?, n64(s + 0x20)?, n32(s + 0x28)?)) } else { Some((n32(s + 4)?, n32(s + 0x10)?, n32(s + 0x14)?, n32(s + 0x18)?)) }
    };
    let text = |table: usize, off: usize| -> Option<String> {
        let (_, o, s, _) = sec(table)?;
        let t = d.get(o..o.checked_add(s)?)?.get(off..)?;
        Some(String::from_utf8_lossy(&t[..t.iter().position(|c| *c == 0)?]).into_owned())
    };
    let mut l = Lib { bits: if wide { 64 } else { 32 }, ..Default::default() };
    for i in 0..count {
        let Some((kind, off, len, link)) = sec(i) else { continue };
        match kind {
            // The list of needs.
            6 => {
                let w = if wide { 8 } else { 4 };
                for e in 0..(len / (w * 2)).min(4096) {
                    let (Some(tag), Some(v)) = (word(off + e * w * 2), word(off + e * w * 2 + w)) else { break };
                    match tag {
                        0 => break,
                        1 => l.needs.extend(text(link, v)),
                        14 => l.soname = text(link, v).unwrap_or_default(),
                        _ => {}
                    }
                }
            }
            // The names other libraries can use.
            11 => {
                let w = if wide { 24 } else { 16 };
                for e in 1..(len / w).min(400_000) {
                    let s = off + e * w;
                    let (info, place) = if wide { (d.get(s + 4), n16(s + 6)) } else { (d.get(s + 12), n16(s + 14)) };
                    let (Some(name), Some(info), Some(place)) = (n32(s), info, place) else { break };
                    if place != 0 && matches!(info >> 4, 1 | 2) {
                        l.offers.extend(text(link, name).filter(|n| !n.is_empty()));
                    }
                }
            }
            _ => {}
        }
    }
    l.offers.sort();
    Some(l)
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_the_test_itself() {
        let me = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        let l = super::read(&me).unwrap();
        assert_eq!(l.bits, 64);
        assert!(l.needs.iter().any(|n| n.starts_with("libc.so")), "{:?}", l.needs);
        // Cut or damaged files end quietly.
        for n in [0, 5, 64, 1000, me.len() / 2] {
            let _ = super::read(&me[..n]);
        }
        let mut bad = me[..4096.min(me.len())].to_vec();
        for i in 0..bad.len() {
            bad[i] ^= 0xFF;
            let _ = super::read(&bad);
            bad[i] ^= 0xFF;
        }
    }
}
