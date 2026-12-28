/* =============================================================================================
 * Copying on Windows
 * ---------------------------------------------------------------------------------------------
 * Flushing the open root folder of a FAT drive flushes the whole volume, without being an
 * administrator: see `FatCommonFlushBuffers` in Microsoft's fastfat, in Windows-driver-samples.
 * The path has to name the volume and not its letter, which another drive could take. A large
 * file reserves its space first and is written through, so that the progress is that of the
 * drive; small ones wait for the flush of their batch. SAFETY: every pointer comes from a value
 * that outlives the call and every path ends in zero.
 * =========================================================================================== */

use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::windows::{ffi::OsStrExt, fs::OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use anyhow::Result;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_NO_BUFFERING, FILE_FLAG_SEQUENTIAL_SCAN,
    FILE_FLAG_WRITE_THROUGH, GetDiskFreeSpaceExW, GetDiskFreeSpaceW, MOVEFILE_WRITE_THROUGH,
    MoveFileExW,
};

use super::BLOCK;

pub struct Root {
    file: File,
    path: PathBuf,
}

impl Root {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)?;
        let path = path.into();
        Ok(Self { file, path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn space(&self) -> Result<(u64, u64)> {
        let path = wide(&self.path);
        let (mut free, mut sectors, mut bytes) = (0, 0, 0);
        done(unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut free, null_mut(), null_mut()) })?;
        done(unsafe {
            GetDiskFreeSpaceW(
                path.as_ptr(),
                &mut sectors,
                &mut bytes,
                null_mut(),
                null_mut(),
            )
        })?;
        Ok((free, u64::from(sectors) * u64::from(bytes)))
    }

    pub fn sync(&self) -> Result<()> {
        Ok(self.file.sync_all()?)
    }

    pub fn settle(&self) -> Result<()> {
        self.sync()
    }
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn done(result: i32) -> io::Result<()> {
    if result == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn create(part: &Path, size: u64, alone: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    if alone {
        options.custom_flags(FILE_FLAG_WRITE_THROUGH);
    }
    let file = options.open(part)?;
    if alone {
        file.set_len(size)?;
    }
    Ok(file)
}

pub fn flush(_: &File, _: u64, _: u64) -> Result<()> {
    Ok(())
}

pub fn rename_new(part: &Path, to: &Path) -> io::Result<()> {
    let (part, to) = (wide(part), wide(to));
    done(unsafe { MoveFileExW(part.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) })
}

/* =============================================================================================
 * Reading back
 * ---------------------------------------------------------------------------------------------
 * Without buffering, Windows first writes what is pending and then reads from the drive. It needs
 * memory and lengths that are multiples of a sector, so only the last read can be shorter.
 * =========================================================================================== */

#[derive(Clone)]
#[repr(C, align(4096))]
struct Page([u8; 4096]);

pub struct Reader {
    file: File,
    pages: Vec<Page>,
    ended: bool,
}

impl Reader {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_NO_BUFFERING | FILE_FLAG_SEQUENTIAL_SCAN)
            .open(path)?;
        let pages = vec![Page([0; 4096]); BLOCK as usize / size_of::<Page>()];
        Ok(Self {
            file,
            pages,
            ended: false,
        })
    }

    pub fn synced(path: &Path) -> io::Result<Self> {
        Self::open(path)
    }

    pub fn read(&mut self, buf: &mut Vec<u8>) -> io::Result<bool> {
        buf.clear();
        while !self.ended && buf.len() < BLOCK as usize {
            let left = (BLOCK as usize - buf.len()) / size_of::<Page>();
            let pages = &mut self.pages[..left];
            let bytes = unsafe {
                std::slice::from_raw_parts_mut(pages.as_mut_ptr().cast::<u8>(), size_of_val(pages))
            };
            let read = self.file.read(bytes)?;
            buf.extend_from_slice(&bytes[..read]);
            self.ended = !read.is_multiple_of(size_of::<Page>()) || read == 0;
        }
        Ok(!buf.is_empty())
    }
}
