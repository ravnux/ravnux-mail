//! Reads the table of contents of ZIP files, and single files from them.
//! Only what is needed to look inside attachments, with fixed limits.

pub struct Item {
    pub name: String,
    pub size: u64,
    pub packed: u64,
    pub locked: bool,
    method: u16,
    at: usize,
}

fn u16_at(d: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(i..i.checked_add(2)?)?.try_into().ok()?))
}

fn u32_at(d: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(i..i.checked_add(4)?)?.try_into().ok()?))
}

/// All entries, at most 5000.
pub fn list(d: &[u8]) -> Option<Vec<Item>> {
    let from = d.len().saturating_sub(66_000);
    let end = from + d.get(from..)?.windows(4).rposition(|w| w == b"PK\x05\x06")?;
    let mut i = u32_at(d, end + 16)? as usize;
    let mut out = Vec::new();
    while out.len() < 5_000 && d.get(i..i.checked_add(4)?) == Some(b"PK\x01\x02") {
        let (name, extra, note) = (u16_at(d, i + 28)? as usize, u16_at(d, i + 30)? as usize, u16_at(d, i + 32)? as usize);
        out.push(Item {
            name: crate::util::cut(&crate::util::clean(&String::from_utf8_lossy(d.get(i + 46..i + 46 + name)?)), 300),
            size: u64::from(u32_at(d, i + 24)?),
            packed: u64::from(u32_at(d, i + 20)?),
            locked: u16_at(d, i + 8)? & 1 != 0,
            method: u16_at(d, i + 10)?,
            at: u32_at(d, i + 42)? as usize,
        });
        i += 46 + name + extra + note;
    }
    (!out.is_empty()).then_some(out)
}

/// The content of one entry, or nothing if it is locked or larger than `max`.
pub fn get(d: &[u8], x: &Item, max: usize) -> Option<Vec<u8>> {
    if x.locked || d.get(x.at..x.at.checked_add(4)?)? != b"PK\x03\x04" {
        return None;
    }
    let start = x.at + 30 + u16_at(d, x.at + 26)? as usize + u16_at(d, x.at + 28)? as usize;
    let body = d.get(start..start.checked_add(usize::try_from(x.packed).ok()?)?)?;
    match x.method {
        0 if body.len() <= max => Some(body.to_vec()),
        8 => miniz_oxide::inflate::decompress_to_vec_with_limit(body, max).ok(),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) fn make(files: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut dir) = (Vec::new(), Vec::new());
    for (n, d) in files {
        let z = miniz_oxide::deflate::compress_to_vec(d, 6);
        let at = out.len() as u32;
        let mut mid = vec![20, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        mid.extend((z.len() as u32).to_le_bytes());
        mid.extend((d.len() as u32).to_le_bytes());
        mid.extend((n.len() as u16).to_le_bytes());
        mid.extend([0, 0]);
        out.extend(b"PK\x03\x04");
        out.extend(&mid);
        out.extend(n.as_bytes());
        out.extend(&z);
        dir.extend(b"PK\x01\x02\x14\x00");
        dir.extend(&mid);
        dir.extend([0; 10]);
        dir.extend(at.to_le_bytes());
        dir.extend(n.as_bytes());
    }
    let at = out.len() as u32;
    out.extend(&dir);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((dir.len() as u32).to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_survives_damage() {
        let z = make(&[("a.txt", b"hallo hallo hallo"), ("b/c.xml", b"<x/>")]);
        let l = list(&z).unwrap();
        assert_eq!(l.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["a.txt", "b/c.xml"]);
        assert_eq!(get(&z, &l[0], 100).unwrap(), b"hallo hallo hallo");
        assert!(get(&z, &l[0], 5).is_none());
        for i in 0..z.len() {
            for m in [0xff, 0x80, 1] {
                let mut x = z.clone();
                x[i] ^= m;
                for e in list(&x).unwrap_or_default() {
                    let _ = get(&x, &e, 1000);
                }
            }
            let _ = list(&z[..i]);
        }
    }
}
