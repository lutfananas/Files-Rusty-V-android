use crate::{
    error::{Error, ErrorKind, IoContext, Result},
    job::Job,
    ops::{measure, name_of, partial_path, pump, unique_path, validate_name},
};
use std::{
    fs::{self, File},
    io::{BufReader, BufWriter, Write},
    path::{Path, PathBuf},
};
use zip::{result::ZipError, write::SimpleFileOptions, CompressionMethod, ZipArchive, ZipWriter};

type Writer = ZipWriter<BufWriter<File>>;

fn zip_err(path: &Path, e: ZipError) -> Error {
    match e {
        ZipError::Io(e) => Error::io(path, e),
        ZipError::UnsupportedArchive(m) => Error::invalid(format!("Unsupported archive: {m}")),
        e => Error::new(ErrorKind::Corrupt, format!("{}: {e}", path.display())),
    }
}

/// Packs `sources` into a new zip in `dest_dir`; returns its path.
pub fn create(sources: &[PathBuf], dest_dir: &Path, name: &str, job: &Job) -> Result<PathBuf> {
    validate_name(name)?;
    if sources.is_empty() {
        return Err(Error::invalid("Nothing to compress"));
    }
    sources.iter().try_for_each(|s| measure(s, job))?;
    let dest = unique_path(dest_dir, name, false);
    let part = partial_path(&dest)?;
    let zip = ZipWriter::new(BufWriter::new(File::create_new(&part).at(&part)?));
    let result = write_all(zip, sources, &part, job).and_then(|()| fs::rename(&part, &dest).at(&dest));
    if result.is_err() {
        // `create_new` above guarantees that this file is ours.
        let _ = fs::remove_file(&part);
    }
    result.map(|()| dest)
}

fn write_all(mut zip: Writer, sources: &[PathBuf], part: &Path, job: &Job) -> Result<()> {
    for s in sources {
        add(&mut zip, s, name_of(s)?, part, job)?;
    }
    zip.finish().map_err(|e| zip_err(part, e))?.flush().at(part)
}

fn add(zip: &mut Writer, path: &Path, rel: &str, part: &Path, job: &Job) -> Result<()> {
    job.check()?;
    let meta = fs::symlink_metadata(path).at(path)?;
    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .large_file(meta.len() >= u32::MAX as u64);
    if meta.is_dir() {
        zip.add_directory(rel, opts).map_err(|e| zip_err(path, e))?;
        for item in fs::read_dir(path).at(path)? {
            let p = item.at(path)?.path();
            // Compressing a folder into itself would otherwise pack the archive being written.
            if p != part {
                let child = format!("{rel}/{}", name_of(&p)?);
                add(zip, &p, &child, part, job)?;
            }
        }
    } else if meta.is_file() {
        job.set_current(rel);
        zip.start_file(rel, opts).map_err(|e| zip_err(path, e))?;
        pump(&mut File::open(path).at(path)?, zip, path, part, job)?;
        job.finish_file();
    }
    Ok(())
}

struct Item {
    rel: PathBuf,
    is_dir: bool,
    is_link: bool,
}

/// Unpacks into a new folder named after the archive; returns that folder.
pub fn extract(archive: &Path, dest_dir: &Path, job: &Job) -> Result<PathBuf> {
    let file = BufReader::new(File::open(archive).at(archive)?);
    let mut zip = ZipArchive::new(file).map_err(|e| zip_err(archive, e))?;
    let mut plan = Vec::with_capacity(zip.len());
    for i in 0..zip.len() {
        let e = zip.by_index_raw(i).map_err(|e| zip_err(archive, e))?;
        // `enclosed_name` is None for absolute paths and for ".." that climbs out.
        let rel = e
            .enclosed_name()
            .ok_or_else(|| Error::new(ErrorKind::Corrupt, format!("Unsafe path in archive: {}", e.name())))?;
        if e.encrypted() {
            return Err(Error::invalid("Password-protected archives are not supported"));
        }
        if !e.is_dir() {
            job.add_total(1, e.size());
        }
        plan.push(Item { rel, is_dir: e.is_dir(), is_link: e.is_symlink() });
    }
    let name = name_of(archive)?;
    let stem = name.rfind('.').filter(|&i| i > 0).map_or(name, |i| &name[..i]);
    let root = unique_path(dest_dir, stem, true);
    fs::create_dir(&root).at(&root)?;
    let result = plan.iter().enumerate().try_for_each(|(i, item)| unpack(&mut zip, i, item, archive, &root, job));
    if let Err(e) = result {
        // `create_dir` above guarantees that the folder is ours and holds only extracted files.
        let _ = fs::remove_dir_all(&root);
        return Err(e);
    }
    Ok(root)
}

fn unpack(
    zip: &mut ZipArchive<BufReader<File>>,
    i: usize,
    item: &Item,
    archive: &Path,
    root: &Path,
    job: &Job,
) -> Result<()> {
    job.check()?;
    let out = root.join(&item.rel);
    if item.is_dir {
        return fs::create_dir_all(&out).at(&out);
    }
    // Links are skipped, since one could point later entries outside the folder.
    if !item.is_link {
        if let Some(p) = out.parent() {
            fs::create_dir_all(p).at(p)?;
        }
        job.set_current(&item.rel.to_string_lossy());
        let mut e = zip.by_index(i).map_err(|e| zip_err(archive, e))?;
        pump(&mut e, &mut File::create(&out).at(&out)?, archive, &out, job)?;
    }
    job.finish_file();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn round_trip() {
        let d = tempdir().unwrap();
        fs::create_dir_all(d.path().join("docs/empty")).unwrap();
        fs::write(d.path().join("docs/ü.txt"), "halo ".repeat(5000)).unwrap();
        let z = create(&[d.path().join("docs")], d.path(), "docs.zip", &Job::default()).unwrap();
        assert!(fs::metadata(&z).unwrap().len() < 5000);
        let job = Job::default();
        let out = extract(&z, d.path(), &job).unwrap();
        assert_eq!(out, d.path().join("docs (2)"));
        assert_eq!(fs::read_to_string(out.join("docs/ü.txt")).unwrap().len(), 25000);
        assert!(out.join("docs/empty").is_dir());
        assert_eq!(job.progress().bytes_done, 25000);
    }

    #[test]
    fn archive_inside_its_own_source() {
        let d = tempdir().unwrap();
        fs::create_dir(d.path().join("s")).unwrap();
        fs::write(d.path().join("s/a"), "x").unwrap();
        let z = create(&[d.path().join("s")], &d.path().join("s"), "s.zip", &Job::default()).unwrap();
        assert_eq!(ZipArchive::new(File::open(z).unwrap()).unwrap().len(), 2);
    }

    #[test]
    fn zip_slip_is_rejected_before_writing() {
        let d = tempdir().unwrap();
        let p = d.path().join("evil.zip");
        let mut z = ZipWriter::new(File::create(&p).unwrap());
        z.start_file("ok.txt", SimpleFileOptions::default()).unwrap();
        z.start_file("../outside.txt", SimpleFileOptions::default()).unwrap();
        z.write_all(b"x").unwrap();
        z.finish().unwrap();
        assert_eq!(extract(&p, d.path(), &Job::default()).unwrap_err().kind, ErrorKind::Corrupt);
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1);
    }

    #[test]
    fn garbage_is_corrupt() {
        let d = tempdir().unwrap();
        let p = d.path().join("x.zip");
        fs::write(&p, "not a zip").unwrap();
        assert_eq!(extract(&p, d.path(), &Job::default()).unwrap_err().kind, ErrorKind::Corrupt);
    }
}
