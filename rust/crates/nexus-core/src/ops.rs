use crate::{
    entry::extension,
    error::{Error, ErrorKind, IoContext, Result},
    job::Job,
};
use serde::Deserialize;
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Conflict {
    /// Keep both by adding " (2)".
    Rename,
    /// Overwrite files, merge folders.
    Replace,
    Skip,
}

const BUF: usize = 256 * 1024;

/// Rejects names that would escape the folder or that Android storage cannot hold.
pub fn validate_name(name: &str) -> Result<()> {
    if name.trim().is_empty() || name == "." || name == ".." {
        return Err(Error::invalid("Name cannot be empty"));
    }
    if name.len() > 255 {
        return Err(Error::invalid("Name is too long"));
    }
    if name.contains(|c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c)) {
        return Err(Error::invalid(r#"Name cannot contain / \ : * ? " < > |"#));
    }
    Ok(())
}

/// Pure check that a path is specific enough to delete: absolute, free of `..`, and at least
/// three levels deep, which rules out `/`, `/sdcard`, `/storage/emulated` and similar roots.
pub fn check_deletable(path: &Path) -> Result<()> {
    let mut depth = 0;
    let mut absolute = false;
    for c in path.components() {
        match c {
            Component::RootDir => absolute = true,
            Component::Normal(_) => depth += 1,
            Component::Prefix(_) | Component::CurDir => {}
            Component::ParentDir => return Err(Error::invalid("Refusing to delete a relative path")),
        }
    }
    if !absolute || depth < 3 {
        return Err(Error::invalid(format!("Refusing to delete \"{}\"", path.display())));
    }
    Ok(())
}

pub fn create_dir(parent: &Path, name: &str) -> Result<PathBuf> {
    validate_name(name)?;
    let p = parent.join(name);
    fs::create_dir(&p).at(&p)?;
    Ok(p)
}

pub fn create_file(parent: &Path, name: &str) -> Result<PathBuf> {
    validate_name(name)?;
    let p = parent.join(name);
    OpenOptions::new().write(true).create_new(true).open(&p).at(&p)?;
    Ok(p)
}

/// Saves text without ever exposing a half-written file.
pub fn write_text(path: &Path, text: &str) -> Result<()> {
    let part = partial_path(path)?;
    let mut f = OpenOptions::new().write(true).create_new(true).open(&part).at(&part)?;
    let result =
        f.write_all(text.as_bytes()).and_then(|()| f.sync_all()).and_then(|()| fs::rename(&part, path)).at(path);
    if result.is_err() {
        let _ = fs::remove_file(&part);
    }
    result
}

/// Adds up files and bytes below `paths`; read the totals from the job.
pub fn measure_all(paths: &[PathBuf], job: &Job) -> Result<()> {
    paths.iter().try_for_each(|p| measure(p, job))
}

pub fn rename(path: &Path, new_name: &str) -> Result<PathBuf> {
    validate_name(new_name)?;
    let target = parent_of(path)?.join(new_name);
    if target == path {
        return Ok(target);
    }
    // Shared storage is case-insensitive: "a.txt" -> "A.txt" finds the source itself.
    if exists(&target) && !same_file(path, &target) {
        return Err(Error::new(ErrorKind::AlreadyExists, format!("\"{new_name}\" already exists")));
    }
    fs::rename(path, &target).at(path)?;
    Ok(target)
}

/// First free variant of `name` in `dir`: "a.txt", "a (2).txt", "a (3).txt"…
pub fn unique_path(dir: &Path, name: &str, is_dir: bool) -> PathBuf {
    let first = dir.join(name);
    if !exists(&first) {
        return first;
    }
    let has_ext = !is_dir && !extension(name).is_empty();
    let (stem, ext) = name.split_at(if has_ext { name.rfind('.').unwrap_or(name.len()) } else { name.len() });
    (2u64..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !exists(p))
        .expect("an unbounded range always yields a free name")
}

/// Copies `sources` into `dest_dir` and returns the created top-level paths.
pub fn copy(sources: &[PathBuf], dest_dir: &Path, conflict: Conflict, job: &Job) -> Result<Vec<PathBuf>> {
    transfer(sources, dest_dir, conflict, job, false)
}

pub fn move_to(sources: &[PathBuf], dest_dir: &Path, conflict: Conflict, job: &Job) -> Result<Vec<PathBuf>> {
    transfer(sources, dest_dir, conflict, job, true)
}

fn transfer(sources: &[PathBuf], dest_dir: &Path, conflict: Conflict, job: &Job, moving: bool) -> Result<Vec<PathBuf>> {
    if !dest_dir.is_dir() {
        return Err(Error::new(ErrorKind::NotFound, format!("{} is not a folder", dest_dir.display())));
    }
    let real_dest = dest_dir.canonicalize().at(dest_dir)?;
    // Everything is validated before the first byte is written.
    for src in sources {
        if moving {
            check_deletable(src)?;
        }
        let meta = fs::symlink_metadata(src).at(src)?;
        if meta.is_dir() && real_dest.starts_with(src.canonicalize().at(src)?) {
            return Err(Error::invalid(format!("Cannot place \"{}\" inside itself", name_of(src)?)));
        }
        measure(src, job)?;
    }
    let mut out = Vec::new();
    for src in sources {
        job.check()?;
        let name = name_of(src)?;
        let is_dir = fs::symlink_metadata(src).at(src)?.is_dir();
        let plain = dest_dir.join(name);
        let taken = exists(&plain);
        let onto_itself = taken && same_file(src, &plain);
        if moving && onto_itself {
            continue;
        }
        let target = match conflict {
            _ if !taken => plain,
            // "Replace" on the source itself would truncate it before it is read.
            _ if onto_itself => unique_path(dest_dir, name, is_dir),
            Conflict::Rename => unique_path(dest_dir, name, is_dir),
            Conflict::Skip => continue,
            Conflict::Replace => plain,
        };
        if moving && !exists(&target) && fs::rename(src, &target).is_ok() {
            out.push(target);
            continue;
        }
        // Another volume, or a merge: copy, and only then remove the source.
        copy_tree(src, &target, job)?;
        if moving {
            remove(src, None)?;
        }
        out.push(target);
    }
    Ok(out)
}

pub fn delete(paths: &[PathBuf], job: &Job) -> Result<()> {
    paths.iter().try_for_each(|p| check_deletable(p))?;
    paths.iter().try_for_each(|p| measure(p, job))?;
    paths.iter().try_for_each(|p| remove(p, Some(job)))
}

fn copy_tree(src: &Path, dst: &Path, job: &Job) -> Result<()> {
    job.check()?;
    let meta = fs::symlink_metadata(src).at(src)?;
    if meta.is_dir() {
        if !dst.is_dir() {
            fs::create_dir(dst).at(dst)?;
        }
        for item in fs::read_dir(src).at(src)? {
            let item = item.at(src)?;
            copy_tree(&item.path(), &dst.join(item.file_name()), job)?;
        }
        return Ok(());
    }
    job.set_current(name_of(src)?);
    if meta.file_type().is_symlink() {
        copy_symlink(src, dst)?;
    } else {
        copy_file(src, dst, &meta, job)?;
    }
    job.finish_file();
    Ok(())
}

#[cfg(unix)]
fn copy_symlink(src: &Path, dst: &Path) -> Result<()> {
    let to = fs::read_link(src).at(src)?;
    if exists(dst) {
        fs::remove_file(dst).at(dst)?;
    }
    std::os::unix::fs::symlink(to, dst).at(dst)
}

#[cfg(not(unix))]
fn copy_symlink(src: &Path, dst: &Path) -> Result<()> {
    fs::copy(src, dst).map(drop).at(src)
}

/// Writes next to the target and renames at the end, so an interrupted copy never leaves a
/// truncated file under the real name nor destroys the one being replaced.
fn copy_file(src: &Path, dst: &Path, meta: &fs::Metadata, job: &Job) -> Result<()> {
    if dst.is_dir() {
        return Err(Error::new(ErrorKind::AlreadyExists, format!("{} is a folder", dst.display())));
    }
    let part = partial_path(dst)?;
    let mut input = File::open(src).at(src)?;
    let mut output = OpenOptions::new().write(true).create_new(true).open(&part).at(&part)?;
    let result = pump(&mut input, &mut output, src, dst, job)
        .and_then(|()| {
            if let Ok(t) = meta.modified() {
                // Best effort: some volumes refuse timestamps, the content is what matters.
                let _ = output.set_modified(t);
            }
            output.sync_all().at(dst)
        })
        .and_then(|()| fs::rename(&part, dst).at(dst));
    if result.is_err() {
        // `create_new` above guarantees that this file is ours.
        let _ = fs::remove_file(&part);
    }
    result
}

pub fn partial_path(dst: &Path) -> Result<PathBuf> {
    Ok(unique_path(parent_of(dst)?, ".nexus-partial", false))
}

pub(crate) fn pump(input: &mut dyn Read, output: &mut dyn Write, src: &Path, dst: &Path, job: &Job) -> Result<()> {
    let mut buf = vec![0u8; BUF];
    loop {
        job.check()?;
        let n = input.read(&mut buf).at(src)?;
        if n == 0 {
            return Ok(());
        }
        output.write_all(&buf[..n]).at(dst)?;
        job.add_bytes(n as u64);
    }
}

/// Never follows symlinks: only the link itself goes.
fn remove(path: &Path, job: Option<&Job>) -> Result<()> {
    if let Some(j) = job {
        j.check()?;
    }
    let meta = fs::symlink_metadata(path).at(path)?;
    if meta.is_dir() {
        for item in fs::read_dir(path).at(path)? {
            remove(&item.at(path)?.path(), job)?;
        }
        return fs::remove_dir(path).at(path);
    }
    fs::remove_file(path).at(path)?;
    if let Some(j) = job {
        j.set_current(name_of(path)?);
        j.add_bytes(meta.len());
        j.finish_file();
    }
    Ok(())
}

pub(crate) fn measure(path: &Path, job: &Job) -> Result<()> {
    job.check()?;
    let meta = fs::symlink_metadata(path).at(path)?;
    if meta.is_dir() {
        for item in fs::read_dir(path).at(path)? {
            measure(&item.at(path)?.path(), job)?;
        }
    } else {
        job.add_total(1, meta.len());
    }
    Ok(())
}

fn exists(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

#[cfg(unix)]
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (fs::symlink_metadata(a), fs::symlink_metadata(b)) {
        (Ok(x), Ok(y)) => x.dev() == y.dev() && x.ino() == y.ino(),
        _ => false,
    }
}

#[cfg(not(unix))]
fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
}

pub(crate) fn name_of(p: &Path) -> Result<&str> {
    p.file_name().and_then(|n| n.to_str()).ok_or_else(|| Error::invalid(format!("{} has no usable name", p.display())))
}

fn parent_of(p: &Path) -> Result<&Path> {
    p.parent()
        .filter(|q| !q.as_os_str().is_empty())
        .ok_or_else(|| Error::invalid(format!("{} has no parent folder", p.display())))
}

/// Every test that touches files does so inside its own temporary folder.
#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    /// `<tmp>/work/{src/{a.txt,sub/b.txt},dst}`; `work` keeps targets deep enough to delete.
    fn tree() -> (tempfile::TempDir, PathBuf) {
        let d = tempdir().unwrap();
        let w = d.path().join("work");
        fs::create_dir_all(w.join("src/sub")).unwrap();
        fs::create_dir(w.join("dst")).unwrap();
        fs::write(w.join("src/a.txt"), "alpha").unwrap();
        fs::write(w.join("src/sub/b.txt"), "beta").unwrap();
        (d, w)
    }

    fn read(p: PathBuf) -> String {
        fs::read_to_string(p).unwrap()
    }

    #[test]
    fn copies_tree_with_progress_and_no_leftovers() {
        let (_d, w) = tree();
        let job = Job::default();
        copy(&[w.join("src")], &w.join("dst"), Conflict::Rename, &job).unwrap();
        assert_eq!(read(w.join("dst/src/sub/b.txt")), "beta");
        let p = job.progress();
        assert_eq!((p.files_done, p.files_total, p.bytes_done, p.bytes_total), (2, 2, 9, 9));
        assert_eq!(fs::read_dir(w.join("dst/src")).unwrap().count(), 2);
    }

    #[test]
    fn copy_into_same_folder_keeps_original() {
        let (_d, w) = tree();
        let f = w.join("src/a.txt");
        for c in [Conflict::Replace, Conflict::Rename, Conflict::Skip] {
            copy(std::slice::from_ref(&f), &w.join("src"), c, &Job::default()).unwrap();
            assert_eq!(read(f.clone()), "alpha");
        }
        assert_eq!(read(w.join("src/a (4).txt")), "alpha");
    }

    #[test]
    fn conflict_policies() {
        let (_d, w) = tree();
        let (f, dst) = ([w.join("src/a.txt")], w.join("dst"));
        fs::write(dst.join("a.txt"), "old").unwrap();
        assert!(copy(&f, &dst, Conflict::Skip, &Job::default()).unwrap().is_empty());
        assert_eq!(read(dst.join("a.txt")), "old");
        copy(&f, &dst, Conflict::Rename, &Job::default()).unwrap();
        assert_eq!(read(dst.join("a (2).txt")), "alpha");
        copy(&f, &dst, Conflict::Replace, &Job::default()).unwrap();
        assert_eq!(read(dst.join("a.txt")), "alpha");
    }

    #[test]
    fn folder_cannot_go_inside_itself() {
        let (_d, w) = tree();
        let e = copy(&[w.join("src")], &w.join("src/sub"), Conflict::Rename, &Job::default()).unwrap_err();
        assert_eq!(e.kind, ErrorKind::InvalidInput);
        assert!(!w.join("src/sub/src").exists());
    }

    #[test]
    fn move_renames_merges_and_ignores_same_place() {
        let (_d, w) = tree();
        let dst = w.join("dst");
        fs::create_dir_all(dst.join("src")).unwrap();
        fs::write(dst.join("src/keep.txt"), "k").unwrap();
        move_to(&[w.join("src")], &dst, Conflict::Replace, &Job::default()).unwrap();
        assert!(!w.join("src").exists());
        assert_eq!(read(dst.join("src/keep.txt")), "k");
        assert_eq!(read(dst.join("src/a.txt")), "alpha");
        assert!(move_to(&[dst.join("src")], &dst, Conflict::Replace, &Job::default()).unwrap().is_empty());
        assert!(dst.join("src/a.txt").exists());
    }

    #[test]
    fn cancelled_copy_leaves_target_untouched() {
        let (_d, w) = tree();
        let dst = w.join("dst");
        fs::write(dst.join("a.txt"), "old").unwrap();
        let job = Job::default();
        job.cancel();
        let e = copy(&[w.join("src/a.txt")], &dst, Conflict::Replace, &job).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Cancelled);
        assert_eq!(read(dst.join("a.txt")), "old");
        assert_eq!(fs::read_dir(&dst).unwrap().count(), 1);
    }

    #[test]
    #[cfg(unix)]
    fn delete_does_not_follow_symlinks() {
        let (_d, w) = tree();
        std::os::unix::fs::symlink(w.join("src"), w.join("dst/link")).unwrap();
        delete(&[w.join("dst")], &Job::default()).unwrap();
        assert!(w.join("src/a.txt").exists());
        assert!(!w.join("dst").exists());
    }

    #[test]
    fn deletable_guard_is_pure_and_strict() {
        for bad in ["/", "", "a/b/c/d", "/sdcard", "/storage/emulated", "/storage/emulated/0/../../x"] {
            assert!(check_deletable(Path::new(bad)).is_err(), "{bad:?}");
        }
        assert!(check_deletable(Path::new("/storage/emulated/0/Download")).is_ok());
        assert!(check_deletable(Path::new("/storage/1A2B-3C4D/Foto")).is_ok());
    }

    #[test]
    fn text_is_replaced_atomically() {
        let (_d, w) = tree();
        write_text(&w.join("src/a.txt"), "baru").unwrap();
        assert_eq!(read(w.join("src/a.txt")), "baru");
        assert!(write_text(&w.join("gone/a.txt"), "x").is_err());
        assert_eq!(fs::read_dir(w.join("src")).unwrap().count(), 2);
    }

    #[test]
    fn names_are_validated() {
        for bad in ["", "  ", ".", "..", "a/b", "../x", "a\0b", "a:b", &"x".repeat(256)] {
            assert!(validate_name(bad).is_err(), "{bad:?}");
        }
        assert!(validate_name("Laporan 2026 (final).pdf").is_ok());
        let (_d, w) = tree();
        assert!(create_dir(&w, "../evil").is_err());
        assert_eq!(create_dir(&w, "src").unwrap_err().kind, ErrorKind::AlreadyExists);
        assert_eq!(rename(&w.join("src"), "dst").unwrap_err().kind, ErrorKind::AlreadyExists);
        assert!(rename(&w.join("src"), "new").unwrap().join("a.txt").exists());
    }
}
