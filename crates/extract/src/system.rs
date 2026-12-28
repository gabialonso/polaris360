/* =============================================================================================
 * What each operating system does its own way
 * ---------------------------------------------------------------------------------------------
 * Free space, console windows, permissions and the last check of the extracted tree.
 * =========================================================================================== */

#[cfg(unix)]
pub use unix::*;
#[cfg(windows)]
pub use windows::*;

/* =============================================================================================
 * Linux
 * ---------------------------------------------------------------------------------------------
 * Links may stay if they lead inside the folder. Hard links count their names: one that is
 * missing here is outside.
 * =========================================================================================== */

#[cfg(unix)]
mod unix {
    use std::collections::HashMap;
    use std::fs::{self, Metadata};
    use std::io;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use anyhow::{Context, Result, bail, ensure};

    use crate::walk;

    pub fn free_space(dir: &Path) -> Result<u64> {
        let stat = nix::sys::statvfs::statvfs(dir)
            .with_context(|| format!("could not read the free space in {}", dir.display()))?;
        Ok(stat.blocks_available() * stat.fragment_size())
    }

    pub fn hide_console(_: &mut Command) {}

    pub fn open_up(dir: &Path, meta: &Metadata) -> io::Result<()> {
        let mode = meta.permissions().mode();
        if mode & 0o700 != 0o700 {
            fs::set_permissions(dir, PermissionsExt::from_mode(mode | 0o700))?;
        }
        Ok(())
    }

    pub fn check_tree(root: &Path) -> Result<()> {
        let real = root.canonicalize()?;
        let mut hard: HashMap<_, (u64, PathBuf)> = HashMap::new();
        for (path, meta) in walk(root).context("could not check the extracted files")? {
            let shown = path.strip_prefix(root).unwrap_or(&path).display();
            if meta.is_symlink() {
                let inside = !fs::read_link(&path)?.is_absolute()
                    && path.canonicalize().is_ok_and(|p| p.starts_with(&real));
                ensure!(inside, "unsafe or broken link in the archive: {shown}");
            } else if meta.is_file() {
                if meta.nlink() > 1 {
                    hard.entry((meta.dev(), meta.ino()))
                        .or_insert((meta.nlink(), path))
                        .0 -= 1;
                }
            } else {
                ensure!(
                    meta.is_dir(),
                    "the archive contains something that is not a file or folder: {shown}"
                );
            }
        }
        if let Some((_, path)) = hard.values().find(|(left, _)| *left > 0) {
            bail!("hard link to outside the folder: {}", path.display());
        }
        Ok(())
    }
}

/* =============================================================================================
 * Windows
 * ---------------------------------------------------------------------------------------------
 * SAFETY: every pointer given to the system comes from a value that outlives the call, the path
 * ends in zero and the handle stays open. `check_entries` already refused the links it knew of,
 * so here there must be none; a file with more than one name is a hard link. Without its flag,
 * each program would open a console window.
 * =========================================================================================== */

#[cfg(windows)]
mod windows {
    use std::fs::{File, Metadata};
    use std::io;
    use std::os::windows::{ffi::OsStrExt, io::AsRawHandle, process::CommandExt};
    use std::path::Path;
    use std::process::Command;

    use anyhow::{Context, Result, ensure};
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetDiskFreeSpaceExW, GetFileInformationByHandle,
    };

    use crate::walk;

    pub fn free_space(dir: &Path) -> Result<u64> {
        let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
        let mut free = 0;
        let done = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if done == 0 {
            return Err(io::Error::last_os_error())
                .with_context(|| format!("could not read the free space in {}", dir.display()));
        }
        Ok(free)
    }

    pub fn hide_console(cmd: &mut Command) {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    pub fn open_up(_: &Path, _: &Metadata) -> io::Result<()> {
        Ok(())
    }

    pub fn check_tree(root: &Path) -> Result<()> {
        for (path, meta) in walk(root).context("could not check the extracted files")? {
            let shown = path.strip_prefix(root).unwrap_or(&path).display();
            let plain = meta.is_dir() || meta.is_file() && names(&path)? == 1;
            ensure!(plain, "unsafe link in the archive: {shown}");
        }
        Ok(())
    }

    fn names(path: &Path) -> io::Result<u32> {
        let file = File::open(path)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        let done = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) };
        if done == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(info.nNumberOfLinks)
    }
}
