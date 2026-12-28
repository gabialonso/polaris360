/* =============================================================================================
 * Verified copy
 * ---------------------------------------------------------------------------------------------
 * Walks, checks and copies a tree into a folder that is already open. Nothing is overwritten:
 * every file is written under a temporary name, flushed, read back from the drive, compared and
 * only then renamed.
 * =========================================================================================== */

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

/* =============================================================================================
 * Limits
 * ---------------------------------------------------------------------------------------------
 * Small files are written together up to a number of bytes and files. Names have the limit of
 * FATX, the file system of the console.
 * =========================================================================================== */

const BLOCK: u64 = 2 << 20;
const BATCH_BYTES: u64 = 64 << 20;
const BATCH_FILES: usize = 768;
type Hash = sha1::digest::Output<Sha1>;
const MAX_NAME: usize = 42;

/* =============================================================================================
 * What to copy
 * ---------------------------------------------------------------------------------------------
 * Each folder comes before its contents, with the problems visible so far: names FAT32 refuses,
 * links and files of 4 GiB or more.
 * =========================================================================================== */

#[derive(Debug)]
pub struct Item {
    from: PathBuf,
    to: PathBuf,
    dir: bool,
    size: u64,
}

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

/* =============================================================================================
 * Checking the drive
 * ---------------------------------------------------------------------------------------------
 * Its paths go through the open folder, so that if the drive goes away they never lead to what
 * replaces it. The space counts whole clusters and up to 5 entries of 32 bytes per name, and
 * what an interrupted copy left is deleted before writing.
 * =========================================================================================== */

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
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                let size = if item.dir {
                    let inside = inside.get(&Some(&*item.to)).unwrap_or(&0);
                    (inside * 5 + 2) * 32
                } else {
                    item.size
                };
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

fn part(item: &Item) -> PathBuf {
    let id = Sha1::digest(format!("{:?} {}", item.to, item.size));
    let id = u64::from_be_bytes(*id.first_chunk().expect("SHA-1 is 20 bytes"));
    item.to.with_file_name(format!(".polaris-{id:016x}.part"))
}

/* =============================================================================================
 * Copying
 * ---------------------------------------------------------------------------------------------
 * Progress is counted in half bytes, since each one is written and verified. Existing files go
 * first: if one is different, it stops before writing anything. At the end the drive is also
 * told to empty its own cache.
 * =========================================================================================== */

struct Meter<'a> {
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
        let len = full.unwrap_or(files.len()).clamp(1, BATCH_FILES);
        let (batch, rest) = files.split_at(len.min(files.len()));
        copy_batch(batch, root, &base, &mut meter)?;
        files = rest;
    }
    syncfs(root).context("could not sync the drive")?;
    root.sync_all().context("could not sync the root folder")
}

/* =============================================================================================
 * Batches
 * ---------------------------------------------------------------------------------------------
 * Files get their final name once the whole batch is on the drive and matches. On slow drives
 * each sync rewrites the allocation table and Linux waits 0.1 s per closed file, so both are
 * done in batches, with the waits at the same time. Blocks are flushed strictly in order:
 * jumping back and forth is what slows a flash drive down the most. After a failure files are
 * emptied first, because closing would write what is still in memory.
 * =========================================================================================== */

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
    thread::scope(|scope| {
        for file in files {
            let failed = filled.is_err();
            scope.spawn(move || {
                if failed {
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

/* =============================================================================================
 * Writing
 * ---------------------------------------------------------------------------------------------
 * Reads and writes at the same time, so that neither disk waits for the other. Each block
 * starts on its way to the drive while the one before it ends; otherwise the speed would be
 * that of the cache. SAFETY: the descriptor is open and the call takes no pointers.
 * =========================================================================================== */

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
                flush(&out, start, block.len() as u64)?;
                meter.tick(block.len(), 1, false)?;
            }
        }
        Ok::<_, anyhow::Error>(reader.join().expect("hashing does not panic"))
    })?;
    ensure!(size == item.size, "the source changed during the copy");
    Ok((out, hash))
}

fn flush(file: &File, start: u64, len: u64) -> Result<()> {
    let sync = |start: u64, len: u64, flags| {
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

/* =============================================================================================
 * Reading back
 * ---------------------------------------------------------------------------------------------
 * From the drive and not from memory. DONTNEED is a request: Linux drops the pages already
 * written but does not guarantee it, and it does not reach the internal cache of the drive.
 * =========================================================================================== */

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

fn uncached(file: File) -> Result<File> {
    fadvise(&file, 0, 0, PosixFadviseAdvice::POSIX_FADV_DONTNEED)?;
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
