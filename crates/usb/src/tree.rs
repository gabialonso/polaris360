//! Walks, checks and copies a tree into a folder that is already open.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use anyhow::{Context, Result, bail, ensure};
use nix::fcntl::{AT_FDCWD, PosixFadviseAdvice, RenameFlags, posix_fadvise as fadvise, renameat2};
use nix::libc;
use nix::sys::statvfs::fstatvfs;
use nix::unistd::syncfs;
use sha1::{Digest, Sha1};

use crate::Progress;

const BLOCK: u64 = 2 << 20;
/// Small files are written together up to these limits.
const BATCH_BYTES: u64 = 64 << 20;
const BATCH_FILES: usize = 768;
type Hash = sha1::digest::Output<Sha1>;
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
    let mut inside = HashMap::<_, u64>::new();
    for item in items {
        *inside.entry(item.to.parent()).or_default() += 1;
    }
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
                    let inside = inside.get(&Some(&*item.to)).unwrap_or(&0);
                    (inside * 5 + 2) * 32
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
    let (dirs, files): (Vec<_>, Vec<_>) = missing.into_iter().partition(|item| item.dir);
    for item in dirs {
        let to = base.join(&item.to);
        if !to.is_dir() {
            fs::create_dir(&to).with_context(|| format!("could not copy {}", item.to.display()))?;
        }
    }
    let mut files = files.as_slice();
    while !files.is_empty() {
        let mut size = 0;
        let full = files.iter().position(|item| {
            size += item.size;
            size > BATCH_BYTES
        });
        // A file larger than a batch goes on its own.
        let len = full.unwrap_or(files.len()).clamp(1, BATCH_FILES);
        let (batch, rest) = files.split_at(len.min(files.len()));
        copy_batch(batch, root, &base, &mut meter)?;
        files = rest;
    }
    syncfs(root).context("could not sync the drive")?;
    // `syncfs` does not empty the drive's own cache; this does.
    root.sync_all().context("could not sync the root folder")
}

/// Files get their final name only once the whole batch is on the drive and matches the source.
///
/// Syncing and closing in batches matters on slow drives: each sync rewrites the allocation table,
/// and with the `flush` option desktops use for FAT, Linux waits 0.1 s every time a file is closed.
fn copy_batch(batch: &[&Item], root: &File, base: &Path, meter: &mut Meter) -> Result<()> {
    let parts: Vec<_> = batch.iter().map(|item| base.join(part(item))).collect();
    for part in &parts {
        match fs::remove_file(part) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    let result = write_batch(batch, &parts, root, base, meter);
    if result.is_err() {
        // If the drive is gone, the next copy cleans them up.
        for part in &parts {
            let _ = fs::remove_file(part);
        }
    }
    result
}

fn write_batch(
    batch: &[&Item],
    parts: &[PathBuf],
    root: &File,
    base: &Path,
    meter: &mut Meter,
) -> Result<()> {
    let context = |item: &Item| format!("could not copy {}", item.to.display());
    let (mut files, mut hashes) = (Vec::new(), Vec::new());
    let mut fill = || {
        for (item, part) in batch.iter().zip(parts) {
            let meter = (batch.len() == 1).then_some(&mut *meter);
            let (file, hash) = write(item, part, meter).with_context(|| context(item))?;
            files.push(file);
            hashes.push(hash);
        }
        if let [file] = files.as_slice() {
            return Ok(file.sync_all()?);
        }
        // Only now that every file has its place on the drive, and strictly in order: jumping back
        // and forth is what slows a flash drive down the most.
        for (item, file) in batch.iter().zip(&files) {
            for start in (0..item.size).step_by(BLOCK as usize) {
                let len = BLOCK.min(item.size - start);
                flush(file, start, len)
                    .and_then(|()| meter.tick(len as usize, 1, false))
                    .with_context(|| context(item))?;
            }
        }
        Ok(syncfs(root)?)
    };
    let filled: Result<()> = fill();
    // The wait for each file is spent at the same time.
    thread::scope(|scope| {
        for file in files {
            let failed = filled.is_err();
            scope.spawn(move || {
                if failed {
                    // Closing would first write what is still in memory.
                    let _ = file.set_len(0);
                }
            });
        }
    });
    filled?;
    for ((item, part), hash) in batch.iter().zip(parts).zip(hashes) {
        verify(part, hash, meter)
            .and_then(|()| {
                let to = base.join(&item.to);
                renameat2(AT_FDCWD, part, AT_FDCWD, &to, RenameFlags::RENAME_NOREPLACE)
                    .context("could not rename to the final name")
            })
            .with_context(|| context(item))?;
    }
    Ok(())
}

/// Reads and writes at the same time, so that neither disk waits for the other.
///
/// Without a `meter` the data may stay in memory, for the caller to flush.
fn write(item: &Item, part: &Path, mut meter: Option<&mut Meter>) -> Result<(File, Hash)> {
    let mut src = File::open(&item.from)?;
    let mut out = File::create_new(part)?;
    let mut size = 0;
    let hash = thread::scope(|scope| {
        let (send, blocks) = mpsc::sync_channel::<io::Result<Vec<u8>>>(2);
        let reader = scope.spawn(move || {
            let mut hash = Sha1::new();
            loop {
                let mut buf = Vec::with_capacity(item.size.min(BLOCK) as usize);
                let read = read(&mut src, &mut buf);
                if matches!(read, Ok(false)) {
                    break;
                }
                hash.update(&buf);
                // The writer stopped, or has to know that reading failed.
                if send.send(read.map(|_| buf)).is_err() {
                    break;
                }
            }
            hash.finalize()
        });
        for block in blocks {
            let block = block?;
            let start = size;
            size += block.len() as u64;
            ensure!(size <= item.size, "the source changed during the copy");
            out.write_all(&block)?;
            if let Some(meter) = &mut meter {
                // Without this we would measure the speed of the cache.
                flush(&out, start, block.len() as u64)?;
                meter.tick(block.len(), 1, false)?;
            }
        }
        Ok::<_, anyhow::Error>(reader.join().expect("hashing does not panic"))
    })?;
    ensure!(size == item.size, "the source changed during the copy");
    Ok((out, hash))
}

/// Starts writing a block to the drive and waits for the one before it.
///
/// Unlike `sync_data`, it leaves the allocation table for the end and the drive is never idle.
fn flush(file: &File, start: u64, len: u64) -> Result<()> {
    let sync = |start: u64, len: u64, flags| {
        // SAFETY: the descriptor is open and the call takes no pointers.
        let result =
            unsafe { libc::sync_file_range(file.as_raw_fd(), start as i64, len as i64, flags) };
        nix::errno::Errno::result(result).map(drop)
    };
    sync(start, len, libc::SYNC_FILE_RANGE_WRITE)?;
    if let Some(before) = start.checked_sub(BLOCK) {
        let wait = libc::SYNC_FILE_RANGE_WAIT_BEFORE
            | libc::SYNC_FILE_RANGE_WRITE
            | libc::SYNC_FILE_RANGE_WAIT_AFTER;
        sync(before, BLOCK, wait)?;
    }
    Ok(())
}

fn verify(part: &Path, expected: Hash, meter: &mut Meter) -> Result<()> {
    let mut written = uncached(File::open(part)?)?;
    let mut hash = Sha1::new();
    let mut buf = Vec::new();
    while read(&mut written, &mut buf)? {
        hash.update(&buf);
        meter.tick(buf.len(), 1, true)?;
    }
    if hash.finalize() != expected {
        bail!("the written data does not match the source; the drive may be failing");
    }
    Ok(())
}

/// Opens a file to read it back from the drive, not from memory.
///
/// DONTNEED is a request: Linux drops pages already written, but does not guarantee it, and it does
/// not reach the drive's internal cache.
fn uncached(file: File) -> Result<File> {
    fadvise(&file, 0, 0, PosixFadviseAdvice::POSIX_FADV_DONTNEED)?;
    // Without this, a small file takes two trips to the drive instead of one.
    fadvise(
        &file,
        0,
        BLOCK as i64,
        PosixFadviseAdvice::POSIX_FADV_WILLNEED,
    )?;
    Ok(file)
}

fn read(file: &mut File, buf: &mut Vec<u8>) -> io::Result<bool> {
    buf.clear();
    Ok(file.take(BLOCK).read_to_end(buf)? > 0)
}

fn same(src: &Path, dest: &Path, meter: &mut Meter) -> Result<bool> {
    let (mut src, mut dest) = (File::open(src)?, File::open(dest)?);
    // Another program may have just written it.
    dest.sync_data()?;
    dest = uncached(dest)?;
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
