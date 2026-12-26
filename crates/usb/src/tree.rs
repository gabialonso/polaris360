//! Walks, checks and copies a tree into a folder that is already open.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::path::{Component, Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail, ensure};
use nix::fcntl::{AT_FDCWD, PosixFadviseAdvice, RenameFlags, posix_fadvise as fadvise, renameat2};
use nix::sys::statvfs::fstatvfs;
use sha1::{Digest, Sha1};

use crate::Progress;

const BLOCK: u64 = 8 << 20;
/// Limit of FATX, the console's file system.
const MAX_NAME: usize = 42;

#[derive(Debug)]
pub struct Item {
    from: PathBuf,
    /// Relative to the root of the drive.
    to: PathBuf,
    dir: bool,
    size: u64,
}

/// What to create, each folder before its contents, and the problems visible so far.
pub fn scan(src: &Path, dest: &Path) -> Result<(Vec<Item>, Vec<String>)> {
    if !dest.components().all(|c| matches!(c, Component::Normal(_))) {
        let problem = format!("the destination {} is outside the drive", dest.display());
        return Ok((Vec::new(), vec![problem]));
    }
    let mut items: Vec<_> = dest
        .ancestors()
        .skip(1)
        .filter(|a| !a.as_os_str().is_empty())
        .map(|a| Item {
            from: src.into(),
            to: a.into(),
            dir: true,
            size: 0,
        })
        .collect();
    items.reverse();
    let mut problems = Vec::new();
    walk(src, dest, &mut items, &mut problems)?;

    let mut seen = HashSet::new();
    for item in &items {
        let to = item.to.display();
        let name = item.to.file_name().unwrap_or_default().to_str();
        if name.is_none_or(|n| {
            n.ends_with(['.', ' '])
                || n.contains(|c: char| c.is_control() || "<>:\"\\|?*".contains(c))
        }) {
            problems.push(format!("invalid name on FAT32: {to}"));
        }
        if name.is_some_and(|n| n.chars().count() > MAX_NAME) {
            problems.push(format!("name longer than {MAX_NAME} characters: {to}"));
        }
        if !seen.insert(item.to.to_string_lossy().to_lowercase()) {
            problems.push(format!("differs from another name only by case: {to}"));
        }
        if item.size >= 4 << 30 {
            problems.push(format!("4 GiB or larger: {to}"));
        }
    }
    Ok((items, problems))
}

fn walk(from: &Path, to: &Path, items: &mut Vec<Item>, problems: &mut Vec<String>) -> Result<()> {
    let context = || format!("could not read {}", from.display());
    let meta = from.symlink_metadata().with_context(context)?;
    if !meta.is_dir() && !meta.is_file() {
        problems.push(format!("is a link or a special file: {}", from.display()));
        return Ok(());
    }
    // With an empty destination, `src` maps to the root of the drive.
    if !to.as_os_str().is_empty() {
        items.push(Item {
            from: from.into(),
            to: to.into(),
            dir: meta.is_dir(),
            size: if meta.is_dir() { 0 } else { meta.len() },
        });
    } else if meta.is_file() {
        problems.push("the destination has no file name".into());
    }
    if meta.is_dir() {
        for entry in fs::read_dir(from).with_context(context)? {
            let entry = entry.with_context(context)?;
            walk(&entry.path(), &to.join(entry.file_name()), items, problems)?;
        }
    }
    Ok(())
}

/// Path to the open folder: if the drive goes away, this never leads to what replaces it.
fn path(root: &File) -> PathBuf {
    format!("/proc/self/fd/{}", root.as_raw_fd()).into()
}

fn len(path: &Path) -> Result<Option<u64>> {
    match path.symlink_metadata() {
        Ok(m) if m.is_file() => Ok(Some(m.len())),
        Ok(_) => Ok(None),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn check(items: &[Item], root: &File) -> Result<Vec<String>> {
    let stat = fstatvfs(root).context("could not get the free space")?;
    // On FAT the fragment is the cluster.
    let cluster = stat.fragment_size();
    check_with(
        items,
        &path(root),
        stat.blocks_available() * cluster,
        cluster,
    )
}

fn check_with(items: &[Item], root: &Path, free: u64, cluster: u64) -> Result<Vec<String>> {
    let mut problems = Vec::new();
    let mut needed = 0;
    for item in items {
        let to = item.to.display();
        match root.join(&item.to).symlink_metadata() {
            Ok(m) if item.dir && m.is_dir() => {}
            Ok(m) if !item.dir && m.is_file() && m.len() == item.size => {}
            Ok(_) => problems.push(format!("already exists and is different: {to}")),
            // NotADirectory: the clash was already reported for the parent folder.
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                let size = if item.dir {
                    // Up to 5 entries of 32 bytes per 42-character name, plus `.` and `..`.
                    let inside = items.iter().filter(|i| i.to.parent() == Some(&item.to));
                    (inside.count() as u64 * 5 + 2) * 32
                } else {
                    item.size
                };
                // Leftovers of an interrupted copy are deleted before writing.
                let left = len(&root.join(part(item))).unwrap_or_default().unwrap_or(0);
                needed += size.next_multiple_of(cluster);
                needed = needed.saturating_sub(left.next_multiple_of(cluster));
            }
            Err(e) => return Err(e).with_context(|| format!("could not read {to}")),
        }
    }
    if needed > free {
        problems.push(format!(
            "not enough space: {:.1} MB needed, {:.1} MB free",
            needed as f64 / 1e6,
            free as f64 / 1e6
        ));
    }
    Ok(problems)
}

/// Temporary name that only an earlier copy of this same file could have created.
fn part(item: &Item) -> PathBuf {
    let id = Sha1::digest(format!("{:?} {}", item.to, item.size));
    let id = u64::from_be_bytes(*id.first_chunk().expect("SHA-1 is 20 bytes"));
    item.to.with_file_name(format!(".polaris-{id:016x}.part"))
}

struct Meter<'a> {
    /// In half bytes: each byte is written and verified.
    halves: u64,
    total: u64,
    last: Instant,
    progress: &'a mut dyn FnMut(Progress) -> bool,
}

impl Meter<'_> {
    fn tick(&mut self, bytes: usize, halves: u64, verifying: bool) -> Result<()> {
        self.halves += bytes as u64 * halves;
        let go_on = (self.progress)(Progress {
            done: self.halves / 2,
            total: self.total,
            speed: (bytes as f64 / self.last.elapsed().as_secs_f64().max(1e-6)) as u64,
            verifying,
        });
        self.last = Instant::now();
        ensure!(go_on, "copy cancelled");
        Ok(())
    }
}

pub fn copy(items: &[Item], root: &File, progress: &mut dyn FnMut(Progress) -> bool) -> Result<()> {
    let base = path(root);
    let mut meter = Meter {
        halves: 0,
        total: items.iter().map(|i| i.size).sum(),
        last: Instant::now(),
        progress,
    };
    let mut missing = Vec::new();
    // Existing files first: if one is different, stop before writing anything.
    for item in items {
        let to = base.join(&item.to);
        if item.dir || len(&to)?.is_none() {
            missing.push(item);
            continue;
        }
        let same = same(&item.from, &to, &mut meter)
            .with_context(|| format!("could not compare {}", item.to.display()))?;
        ensure!(
            same,
            "already exists and is different: {}",
            item.to.display()
        );
    }
    for item in missing {
        let to = base.join(&item.to);
        let result = if !item.dir {
            copy_file(item, &base, &mut meter)
        } else if to.is_dir() {
            Ok(())
        } else {
            fs::create_dir(&to).map_err(Into::into)
        };
        result.with_context(|| format!("could not copy {}", item.to.display()))?;
    }
    for item in items.iter().filter(|i| i.dir) {
        File::open(base.join(&item.to))
            .and_then(|d| d.sync_all())
            .with_context(|| format!("could not sync {}", item.to.display()))?;
    }
    root.sync_all().context("could not sync the root folder")
}

fn copy_file(item: &Item, base: &Path, meter: &mut Meter) -> Result<()> {
    let part = base.join(part(item));
    match fs::remove_file(&part) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    let result = write(item, &part, meter).and_then(|()| {
        renameat2(
            AT_FDCWD,
            &part,
            AT_FDCWD,
            &base.join(&item.to),
            RenameFlags::RENAME_NOREPLACE,
        )
        .context("could not rename to the final name")
    });
    if result.is_err() {
        // If the drive is gone, the next copy cleans it up.
        let _ = fs::remove_file(&part);
    }
    result
}

fn write(item: &Item, part: &Path, meter: &mut Meter) -> Result<()> {
    let mut src = File::open(&item.from)?;
    let mut out = File::create_new(part)?;
    let mut hash = Sha1::new();
    let mut size = 0;
    let mut buf = Vec::new();
    while read(&mut src, &mut buf)? {
        size += buf.len() as u64;
        ensure!(size <= item.size, "the source changed during the copy");
        hash.update(&buf);
        out.write_all(&buf)?;
        // Without this we would measure the speed of the cache.
        out.sync_data()?;
        meter.tick(buf.len(), 1, false)?;
    }
    ensure!(size == item.size, "the source changed during the copy");
    out.sync_all()?;
    drop(out);

    let mut written = uncached(part)?;
    let mut check = Sha1::new();
    while read(&mut written, &mut buf)? {
        check.update(&buf);
        meter.tick(buf.len(), 1, true)?;
    }
    if hash.finalize() != check.finalize() {
        bail!("the written data does not match the source; the drive may be failing");
    }
    Ok(())
}

/// Opens a file to read it back from the drive, not from memory.
///
/// DONTNEED is a request: Linux drops pages already written, but does not guarantee it, and it does
/// not reach the drive's internal cache.
fn uncached(path: &Path) -> Result<File> {
    let file = File::open(path)?;
    file.sync_all()?;
    fadvise(&file, 0, 0, PosixFadviseAdvice::POSIX_FADV_DONTNEED)?;
    Ok(file)
}

fn read(file: &mut File, buf: &mut Vec<u8>) -> Result<bool> {
    buf.clear();
    Ok(file.take(BLOCK).read_to_end(buf)? > 0)
}

fn same(src: &Path, dest: &Path, meter: &mut Meter) -> Result<bool> {
    let (mut src, mut dest) = (File::open(src)?, uncached(dest)?);
    let (mut a, mut b) = (Vec::new(), Vec::new());
    loop {
        let more = read(&mut dest, &mut b)?;
        read(&mut src, &mut a)?;
        if a != b {
            return Ok(false);
        }
        if !more {
            return Ok(true);
        }
        meter.tick(b.len(), 2, true)?;
    }
}

#[cfg(test)]
mod tests;
