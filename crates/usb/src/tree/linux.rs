/* =============================================================================================
 * Copying on Linux
 * ---------------------------------------------------------------------------------------------
 * Paths go through the descriptor of the open folder. SAFETY: the descriptor of `flush` is open and
 * the call takes no pointers.
 * =========================================================================================== */

use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

use anyhow::Result;
use nix::fcntl::{AT_FDCWD, PosixFadviseAdvice, RenameFlags, posix_fadvise as fadvise, renameat2};
use nix::libc;
use nix::sys::statvfs::fstatvfs;
use nix::unistd::syncfs;

use super::BLOCK;

pub struct Root {
    file: File,
    path: PathBuf,
}

impl Root {
    pub fn new(file: File) -> Self {
        let path = format!("/proc/self/fd/{}", file.as_raw_fd()).into();
        Self { file, path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn space(&self) -> Result<(u64, u64)> {
        let stat = fstatvfs(&self.file)?;
        let cluster = stat.fragment_size();
        Ok((stat.blocks_available() * cluster, cluster))
    }

    pub fn sync(&self) -> Result<()> {
        Ok(syncfs(&self.file)?)
    }

    pub fn settle(&self) -> Result<()> {
        self.sync()?;
        Ok(self.file.sync_all()?)
    }
}

pub fn create(part: &Path, _size: u64, _alone: bool) -> io::Result<File> {
    File::create_new(part)
}

pub fn flush(file: &File, start: u64, len: u64) -> Result<()> {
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

pub fn rename_new(part: &Path, to: &Path) -> io::Result<()> {
    let flags = RenameFlags::RENAME_NOREPLACE;
    Ok(renameat2(AT_FDCWD, part, AT_FDCWD, to, flags)?)
}

/* =============================================================================================
 * Reading back
 * ---------------------------------------------------------------------------------------------
 * DONTNEED is a request: Linux drops the pages already written but does not guarantee it.
 * =========================================================================================== */

pub struct Reader(File);

impl Reader {
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::uncached(File::open(path)?)
    }

    pub fn synced(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        file.sync_data()?;
        Self::uncached(file)
    }

    fn uncached(file: File) -> io::Result<Self> {
        fadvise(&file, 0, 0, PosixFadviseAdvice::POSIX_FADV_DONTNEED)?;
        fadvise(
            &file,
            0,
            BLOCK as i64,
            PosixFadviseAdvice::POSIX_FADV_WILLNEED,
        )?;
        Ok(Self(file))
    }

    pub fn read(&mut self, buf: &mut Vec<u8>) -> io::Result<bool> {
        super::read(&mut self.0, buf)
    }
}
