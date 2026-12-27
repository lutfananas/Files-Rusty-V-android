use crate::{
    error::{Error, IoContext, Result},
    job::Job,
    ops::pump,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{fs::File, io::Read, path::Path};

#[derive(Debug, Serialize)]
pub struct TextPreview {
    pub text: String,
    pub truncated: bool,
}

/// First `max` bytes as text; binary content is refused.
pub fn read_text(path: &Path, max: usize) -> Result<TextPreview> {
    let mut buf = Vec::new();
    File::open(path).at(path)?.take(max as u64 + 1).read_to_end(&mut buf).at(path)?;
    let truncated = buf.len() > max;
    buf.truncate(max);
    if buf.contains(&0) {
        return Err(Error::invalid("Not a text file"));
    }
    let text = match String::from_utf8(buf) {
        Ok(t) => t,
        Err(e) => {
            let valid = e.utf8_error().valid_up_to();
            // Cutting at `max` may split one character; anything else is not UTF-8.
            if !truncated || e.as_bytes().len() - valid >= 4 {
                return Err(Error::invalid("Not a UTF-8 text file"));
            }
            String::from_utf8_lossy(&e.as_bytes()[..valid]).into_owned()
        }
    };
    Ok(TextPreview { text, truncated })
}

pub fn sha256(path: &Path, job: &Job) -> Result<String> {
    let mut h = Sha256::new();
    pump(&mut File::open(path).at(path)?, &mut h, path, path, job)?;
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn text_limits_and_binary() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("t");
        fs::write(&p, "ab€").unwrap();
        assert_eq!(read_text(&p, 100).unwrap().text, "ab€");
        let cut = read_text(&p, 3).unwrap();
        assert_eq!((cut.text.as_str(), cut.truncated), ("ab", true));
        fs::write(&p, [1, 0, 2]).unwrap();
        assert!(read_text(&p, 100).is_err());
        fs::write(&p, [b'a', 0xff, b'b']).unwrap();
        assert!(read_text(&p, 100).is_err());
        fs::write(&p, "").unwrap();
        assert_eq!(read_text(&p, 100).unwrap().text, "");
    }

    #[test]
    fn known_hash() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("t");
        fs::write(&p, "abc").unwrap();
        assert_eq!(
            sha256(&p, &Job::default()).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
