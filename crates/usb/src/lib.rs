/* =============================================================================================
 * USB drives
 * ---------------------------------------------------------------------------------------------
 * Lists them and makes verified copies to FAT32. The file system is `FAT32`, `FAT16` or `FAT12`
 * for FAT, and otherwise the name the system gives. Writing and verifying count half each: the
 * progress is complete only once everything is verified.
 * =========================================================================================== */

#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod system;
mod tree;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

pub use system::{drives, eject, mount};

#[derive(Debug, Clone, PartialEq)]
pub struct Drive {
    pub device: String,
    pub label: Option<String>,
    pub mount: Option<PathBuf>,
    pub fs: String,
    pub size: u64,
    pub free: Option<u64>,
    pub read_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
    pub speed: u64,
    pub verifying: bool,
}

/* =============================================================================================
 * Copying
 * ---------------------------------------------------------------------------------------------
 * The drive is looked for again and checked before writing. Another with the same device, label
 * and size looks identical. A file already there with the same size is compared before anything
 * is written: skipped if it matches, an error if not. An interrupted copy is resumed by calling
 * it again.
 * =========================================================================================== */

impl Drive {
    fn is(&self, other: &Drive) -> bool {
        self.device == other.device && self.label == other.label && self.size == other.size
    }

    fn gone(&self) -> String {
        format!("{} is no longer connected or has changed", self.device)
    }

    fn writable(&self, before: &Drive) -> Result<&Path> {
        ensure!(
            matches!(self.fs.as_str(), "FAT32" | "vfat"),
            "{} is not FAT32 (it is {})",
            self.device,
            if self.fs.is_empty() {
                "unknown"
            } else {
                &self.fs
            }
        );
        let mount = self
            .mount
            .as_deref()
            .with_context(|| format!("{} is not mounted", self.device))?;
        ensure!(
            before.mount.as_deref() == Some(mount),
            "the mount point of {} has changed",
            self.device
        );
        ensure!(!self.read_only, "{} is read-only", self.device);
        Ok(mount)
    }
}

pub fn check(src: &Path, drive: &Drive, dest: &Path) -> Result<Vec<String>> {
    Ok(prepare(src, drive, dest)?.2)
}

fn prepare(
    src: &Path,
    drive: &Drive,
    dest: &Path,
) -> Result<(Vec<tree::Item>, Result<tree::Root>, Vec<String>)> {
    let (items, mut problems) = tree::scan(src, dest)?;
    let root = system::open_root(drive);
    match &root {
        Ok(root) => problems.extend(tree::check(&items, root)?),
        Err(e) => problems.push(format!("{e:#}")),
    }
    Ok((items, root, problems))
}

pub fn copy(
    src: &Path,
    drive: &Drive,
    dest: &Path,
    progress: &mut dyn FnMut(Progress) -> bool,
) -> Result<()> {
    let (items, root, problems) = prepare(src, drive, dest)?;
    ensure!(problems.is_empty(), "cannot copy: {}", problems.join("; "));
    tree::copy(&items, &root?, progress).map_err(|e| {
        if system::open_root(drive).is_ok() {
            return e;
        }
        e.context("the drive was disconnected; reconnect it to resume the copy")
    })
}
