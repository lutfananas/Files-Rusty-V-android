use crate::{
    entry::{modified_ms, Kind},
    error::{Error, ErrorKind, IoContext, Result},
    fuzzy,
    job::Job,
    ops::partial_path,
};
use serde::Serialize;
use std::{
    cmp::Reverse,
    collections::BinaryHeap,
    fs::{self, File},
    io::{self, BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
};

const MAGIC: &[u8; 8] = b"NXINDEX1";
const NO_PARENT: u32 = u32::MAX;

struct Node {
    /// Position of the parent folder, so each path segment is stored only once.
    parent: u32,
    name: String,
    lower: String,
    kind: Kind,
    size: u64,
    modified_ms: i64,
}

/// In-memory snapshot of a folder tree, used for search and storage analysis.
pub struct Index {
    root: PathBuf,
    nodes: Vec<Node>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub name: String,
    pub path: String,
    pub kind: Kind,
    pub size: u64,
    pub modified_ms: i64,
}

#[derive(Debug, Serialize)]
pub struct KindTotal {
    pub kind: Kind,
    pub files: u64,
    pub bytes: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    pub by_kind: Vec<KindTotal>,
    pub largest: Vec<Hit>,
}

impl Index {
    /// Walks `root`. Unreadable folders (such as Android/data) are skipped, not fatal.
    pub fn build(root: &Path, job: &Job) -> Result<Index> {
        fs::read_dir(root).at(root)?;
        let mut nodes = Vec::new();
        let mut stack = vec![(root.to_path_buf(), NO_PARENT)];
        while let Some((dir, parent)) = stack.pop() {
            job.check()?;
            let Ok(items) = fs::read_dir(&dir) else { continue };
            for item in items.flatten() {
                // `DirEntry::metadata` does not follow links, so cycles are impossible.
                let Ok(meta) = item.metadata() else { continue };
                let name = item.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') || nodes.len() >= NO_PARENT as usize {
                    continue;
                }
                let is_dir = meta.is_dir();
                if is_dir {
                    stack.push((item.path(), nodes.len() as u32));
                }
                job.finish_file();
                nodes.push(Node {
                    parent,
                    lower: name.to_lowercase(),
                    kind: if is_dir { Kind::Folder } else { Kind::of_file(&name) },
                    size: if is_dir { 0 } else { meta.len() },
                    modified_ms: modified_ms(&meta),
                    name,
                });
            }
        }
        Ok(Index { root: root.to_path_buf(), nodes })
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn search(&self, query: &str, kind: Option<Kind>, limit: usize) -> Vec<Hit> {
        let q = query.to_lowercase();
        // A min-heap of the best `limit` hits avoids sorting every match in a large index.
        let mut best = BinaryHeap::with_capacity(limit.min(1024) + 1);
        for (i, n) in self.nodes.iter().enumerate() {
            if kind.is_some_and(|k| k != n.kind) {
                continue;
            }
            if let Some(s) = fuzzy::score_lower(&q, &n.lower) {
                best.push(Reverse((s, n.modified_ms, Reverse(i))));
                if best.len() > limit {
                    best.pop();
                }
            }
        }
        best.into_sorted_vec().into_iter().map(|Reverse((_, _, Reverse(i)))| self.hit(i)).collect()
    }

    pub fn stats(&self, largest: usize) -> Stats {
        let mut by_kind: Vec<KindTotal> =
            Kind::ALL.iter().map(|&kind| KindTotal { kind, files: 0, bytes: 0 }).collect();
        let mut top = BinaryHeap::new();
        for (i, n) in self.nodes.iter().enumerate() {
            let t = &mut by_kind[n.kind as usize];
            t.files += 1;
            // Sizes come from disk or from the cache file; neither may overflow the sum.
            t.bytes = t.bytes.saturating_add(n.size);
            if n.kind != Kind::Folder {
                top.push(Reverse((n.size, i)));
                if top.len() > largest {
                    top.pop();
                }
            }
        }
        let folders = by_kind.remove(Kind::Folder as usize).files;
        by_kind.retain(|t| t.files > 0);
        by_kind.sort_by_key(|t| Reverse(t.bytes));
        Stats {
            files: by_kind.iter().map(|t| t.files).sum(),
            bytes: by_kind.iter().fold(0, |a, t| a.saturating_add(t.bytes)),
            folders,
            by_kind,
            largest: top.into_sorted_vec().into_iter().map(|Reverse((_, i))| self.hit(i)).collect(),
        }
    }

    fn hit(&self, i: usize) -> Hit {
        let n = &self.nodes[i];
        Hit {
            name: n.name.clone(),
            path: self.path_of(i).to_string_lossy().into_owned(),
            kind: n.kind,
            size: n.size,
            modified_ms: n.modified_ms,
        }
    }

    fn path_of(&self, i: usize) -> PathBuf {
        let mut names = vec![self.nodes[i].name.as_str()];
        let mut p = self.nodes[i].parent;
        while p != NO_PARENT {
            let n = &self.nodes[p as usize];
            names.push(&n.name);
            p = n.parent;
        }
        let mut path = self.root.clone();
        path.extend(names.iter().rev());
        path
    }

    pub fn save(&self, file: &Path) -> Result<()> {
        let part = partial_path(file)?;
        let out = File::create_new(&part).at(&part)?;
        let result = self.write_to(BufWriter::new(out)).and_then(|()| fs::rename(&part, file)).at(file);
        if result.is_err() {
            let _ = fs::remove_file(&part);
        }
        result
    }

    fn write_to(&self, mut w: impl Write) -> io::Result<()> {
        w.write_all(MAGIC)?;
        write_str(&mut w, &self.root.to_string_lossy())?;
        w.write_all(&(self.nodes.len() as u32).to_le_bytes())?;
        for n in &self.nodes {
            w.write_all(&n.parent.to_le_bytes())?;
            w.write_all(&[n.kind as u8])?;
            w.write_all(&n.size.to_le_bytes())?;
            w.write_all(&n.modified_ms.to_le_bytes())?;
            write_str(&mut w, &n.name)?;
        }
        w.flush()
    }

    /// Every field is checked, because a damaged cache must lead to a rebuild and never to a crash.
    pub fn load(file: &Path) -> Result<Index> {
        let r = BufReader::new(File::open(file).at(file)?);
        Self::read_from(r).ok_or_else(|| Error::new(ErrorKind::Corrupt, "Search index is damaged"))
    }

    fn read_from(mut r: impl Read) -> Option<Index> {
        if &read_array::<8>(&mut r)? != MAGIC {
            return None;
        }
        let root = PathBuf::from(read_str(&mut r)?);
        let count = u32::from_le_bytes(read_array(&mut r)?);
        let mut nodes = Vec::with_capacity(count.min(1 << 20) as usize);
        for i in 0..count {
            let parent = u32::from_le_bytes(read_array(&mut r)?);
            // Parents always precede children, which also rules out cycles in `path_of`.
            if parent != NO_PARENT && parent >= i {
                return None;
            }
            let kind = Kind::from_u8(read_array::<1>(&mut r)?[0])?;
            let size = u64::from_le_bytes(read_array(&mut r)?);
            let modified_ms = i64::from_le_bytes(read_array(&mut r)?);
            let name = read_str(&mut r)?;
            nodes.push(Node { parent, lower: name.to_lowercase(), name, kind, size, modified_ms });
        }
        Some(Index { root, nodes })
    }
}

fn write_str(w: &mut impl Write, s: &str) -> io::Result<()> {
    w.write_all(&(s.len() as u32).to_le_bytes())?;
    w.write_all(s.as_bytes())
}

fn read_array<const N: usize>(r: &mut impl Read) -> Option<[u8; N]> {
    let mut b = [0u8; N];
    r.read_exact(&mut b).ok()?;
    Some(b)
}

fn read_str(r: &mut impl Read) -> Option<String> {
    let len = u32::from_le_bytes(read_array(r)?) as usize;
    if len > 16 * 1024 {
        return None;
    }
    let mut b = vec![0u8; len];
    r.read_exact(&mut b).ok()?;
    String::from_utf8(b).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn sample() -> (tempfile::TempDir, Index) {
        let d = tempdir().unwrap();
        fs::create_dir_all(d.path().join("DCIM/Camera")).unwrap();
        fs::create_dir_all(d.path().join(".hidden")).unwrap();
        fs::write(d.path().join("DCIM/Camera/report photo.jpg"), vec![0; 300]).unwrap();
        fs::write(d.path().join("report.pdf"), vec![0; 100]).unwrap();
        fs::write(d.path().join(".hidden/report.txt"), "x").unwrap();
        let i = Index::build(d.path(), &Job::default()).unwrap();
        (d, i)
    }

    #[test]
    fn searches_with_full_paths_and_filters() {
        let (d, i) = sample();
        let hits = i.search("report", None, 10);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].name, "report.pdf");
        assert_eq!(hits[1].path, d.path().join("DCIM/Camera/report photo.jpg").to_string_lossy());
        assert_eq!(i.search("report", Some(Kind::Image), 10).len(), 1);
        assert_eq!(i.search("report", None, 1)[0].name, "report.pdf");
        assert!(i.search("report", None, 0).is_empty());
        assert!(i.search("", None, 10).is_empty());
    }

    #[test]
    fn stats_add_up() {
        let (_d, i) = sample();
        let s = i.stats(1);
        assert_eq!((s.files, s.folders, s.bytes), (2, 2, 400));
        assert_eq!(s.largest.len(), 1);
        assert_eq!(s.largest[0].size, 300);
        assert_eq!(s.by_kind[0].kind, Kind::Image);
    }

    #[test]
    fn persists_and_survives_corruption() {
        let (d, i) = sample();
        let f = d.path().join("idx");
        i.save(&f).unwrap();
        let back = Index::load(&f).unwrap();
        assert_eq!(back.len(), i.len());
        assert_eq!(back.search("photo", None, 5)[0].path, i.search("photo", None, 5)[0].path);

        let good = fs::read(&f).unwrap();
        for cut in 0..good.len() {
            assert!(Index::read_from(&good[..cut]).is_none(), "accepted a file cut at {cut}");
        }
        for at in 0..good.len() {
            let mut bad = good.clone();
            bad[at] ^= 0xff;
            if let Some(i) = Index::read_from(&bad[..]) {
                i.search("a", None, 10);
                i.stats(5);
            }
        }
    }
}
