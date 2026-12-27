use crate::error::{IoContext, Result};
use serde::{Deserialize, Serialize};
use std::{cmp::Ordering, fs, path::Path, time::UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[repr(u8)]
pub enum Kind {
    Folder = 0,
    Image = 1,
    Video = 2,
    Audio = 3,
    Document = 4,
    Archive = 5,
    App = 6,
    Code = 7,
    Other = 8,
}

impl Kind {
    pub const ALL: [Kind; 9] = [
        Kind::Folder,
        Kind::Image,
        Kind::Video,
        Kind::Audio,
        Kind::Document,
        Kind::Archive,
        Kind::App,
        Kind::Code,
        Kind::Other,
    ];

    pub fn from_u8(v: u8) -> Option<Kind> {
        Self::ALL.get(v as usize).copied()
    }

    pub fn of_file(name: &str) -> Kind {
        match extension(name).as_str() {
            "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "heic" | "heif" | "avif" | "dng" | "svg" => Kind::Image,
            "mp4" | "mkv" | "webm" | "mov" | "avi" | "3gp" | "m4v" | "ts" | "flv" => Kind::Video,
            "mp3" | "m4a" | "aac" | "flac" | "wav" | "ogg" | "opus" | "amr" | "mid" => Kind::Audio,
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp" | "txt" | "md" | "rtf"
            | "epub" | "csv" | "log" => Kind::Document,
            "zip" | "rar" | "7z" | "tar" | "gz" | "xz" | "bz2" | "zst" | "tgz" => Kind::Archive,
            "apk" | "apks" | "xapk" | "apkm" | "aab" => Kind::App,
            "kt" | "kts" | "java" | "rs" | "py" | "js" | "tsx" | "jsx" | "c" | "h" | "cpp" | "hpp" | "go" | "rb"
            | "sh" | "json" | "xml" | "yaml" | "yml" | "toml" | "html" | "css" | "sql" | "gradle" | "ini"
            | "properties" => Kind::Code,
            _ => Kind::Other,
        }
    }
}

/// Lower-case extension without the dot. Dotfiles such as `.nomedia` have none.
pub fn extension(name: &str) -> String {
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => name[i + 1..].to_lowercase(),
        _ => String::new(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub kind: Kind,
    pub size: u64,
    pub modified_ms: i64,
    pub hidden: bool,
}

impl Entry {
    /// Describes the entry itself; symlinks are resolved only to tell folders from files.
    pub fn from_path(path: &Path) -> Result<Entry> {
        let meta = fs::metadata(path).or_else(|_| fs::symlink_metadata(path)).at(path)?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let is_dir = meta.is_dir();
        Ok(Entry {
            kind: if is_dir { Kind::Folder } else { Kind::of_file(&name) },
            hidden: name.starts_with('.'),
            path: path.to_string_lossy().into_owned(),
            size: if is_dir { 0 } else { meta.len() },
            modified_ms: modified_ms(&meta),
            name,
        })
    }

    pub fn is_dir(&self) -> bool {
        self.kind == Kind::Folder
    }
}

pub(crate) fn modified_ms(meta: &fs::Metadata) -> i64 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SortKey {
    #[default]
    Name,
    Size,
    Modified,
    Kind,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ListOptions {
    pub sort: SortKey,
    pub descending: bool,
    pub show_hidden: bool,
    /// Case-insensitive substring filter on the name.
    pub filter: String,
}

pub fn list_dir(path: &Path, opts: &ListOptions) -> Result<Vec<Entry>> {
    let needle = opts.filter.trim().to_lowercase();
    let mut out = Vec::new();
    for item in fs::read_dir(path).at(path)? {
        // A single unreadable entry must not hide the rest of the folder.
        let Ok(item) = item else { continue };
        let Ok(entry) = Entry::from_path(&item.path()) else { continue };
        if (entry.hidden && !opts.show_hidden) || (!needle.is_empty() && !entry.name.to_lowercase().contains(&needle)) {
            continue;
        }
        out.push(entry);
    }
    sort_entries(&mut out, opts.sort, opts.descending);
    Ok(out)
}

pub fn sort_entries(entries: &mut [Entry], key: SortKey, descending: bool) {
    entries.sort_by(|a, b| {
        // Folders stay on top regardless of direction.
        b.is_dir().cmp(&a.is_dir()).then_with(|| {
            let primary = match key {
                SortKey::Name => Ordering::Equal,
                SortKey::Size => a.size.cmp(&b.size),
                SortKey::Modified => a.modified_ms.cmp(&b.modified_ms),
                SortKey::Kind => extension(&a.name).cmp(&extension(&b.name)),
            };
            let ord = primary.then_with(|| natural_cmp(&a.name, &b.name));
            if descending {
                ord.reverse()
            } else {
                ord
            }
        })
    });
}

/// Orders "file2" before "file10", ignoring case.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (la, lb) = (a.to_lowercase(), b.to_lowercase());
    let (mut x, mut y) = (la.as_str(), lb.as_str());
    loop {
        match (x.chars().next(), y.chars().next()) {
            (None, None) => return a.cmp(b),
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(cx), Some(cy)) if cx.is_ascii_digit() && cy.is_ascii_digit() => {
                let (nx, rx) = split_digits(x);
                let (ny, ry) = split_digits(y);
                let (tx, ty) = (nx.trim_start_matches('0'), ny.trim_start_matches('0'));
                // Compared as text so that digit runs of any length are safe.
                let ord = tx.len().cmp(&ty.len()).then_with(|| tx.cmp(ty));
                if ord != Ordering::Equal {
                    return ord;
                }
                (x, y) = (rx, ry);
            }
            (Some(cx), Some(cy)) => {
                if cx != cy {
                    return cx.cmp(&cy);
                }
                (x, y) = (&x[cx.len_utf8()..], &y[cy.len_utf8()..]);
            }
        }
    }
}

fn split_digits(s: &str) -> (&str, &str) {
    s.split_at(s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[Entry]) -> Vec<&str> {
        v.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn natural_order() {
        let mut v = vec!["file10", "File3", "file1", "a", "file02"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["a", "file1", "file02", "File3", "file10"]);
        let huge = "9".repeat(60);
        assert_eq!(natural_cmp(&huge, "10"), Ordering::Greater);
    }

    #[test]
    fn extension_and_kind_edges() {
        assert_eq!(extension(".nomedia"), "");
        assert_eq!(extension("name."), "");
        assert_eq!(extension(""), "");
        assert_eq!(Kind::of_file("A.JPG"), Kind::Image);
        assert_eq!(Kind::of_file("a.tar.gz"), Kind::Archive);
        for (i, k) in Kind::ALL.iter().enumerate() {
            assert_eq!(*k as usize, i);
        }
    }

    #[test]
    fn listing_filters_and_sorts() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("zdir")).unwrap();
        fs::write(d.path().join("b10.txt"), "12345").unwrap();
        fs::write(d.path().join("b9.txt"), "1").unwrap();
        fs::write(d.path().join(".secret"), "").unwrap();

        let l = list_dir(d.path(), &ListOptions::default()).unwrap();
        assert_eq!(names(&l), ["zdir", "b9.txt", "b10.txt"]);

        let by_size = ListOptions { sort: SortKey::Size, descending: true, show_hidden: true, ..Default::default() };
        assert_eq!(names(&list_dir(d.path(), &by_size).unwrap()), ["zdir", "b10.txt", "b9.txt", ".secret"]);

        let filtered = ListOptions { filter: "B1".into(), ..Default::default() };
        assert_eq!(names(&list_dir(d.path(), &filtered).unwrap()), ["b10.txt"]);
    }

    #[test]
    fn missing_folder_is_not_found() {
        let d = tempfile::tempdir().unwrap();
        let e = list_dir(&d.path().join("gone"), &ListOptions::default()).unwrap_err();
        assert_eq!(e.kind, crate::ErrorKind::NotFound);
    }

    #[test]
    #[cfg(unix)]
    fn dangling_symlink_is_still_listed() {
        let d = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(d.path().join("gone"), d.path().join("dead")).unwrap();
        assert_eq!(list_dir(d.path(), &ListOptions::default()).unwrap().len(), 1);
    }
}
