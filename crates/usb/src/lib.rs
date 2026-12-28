/* =============================================================================================
 * USB drives
 * ---------------------------------------------------------------------------------------------
 * Lists them and makes verified copies to FAT32. The file system is `FAT32`, `FAT16` or `FAT12`
 * for FAT, and otherwise the name the system gives. Writing and verifying count half each: the
 * progress is complete only once everything is verified.
 * =========================================================================================== */

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod tree;

use std::path::PathBuf;

#[cfg(target_os = "linux")]
pub use linux::{check, copy, drives, eject, mount};
#[cfg(not(target_os = "linux"))]
pub use missing::{copy, drives, eject, mount};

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
 * Systems without a copy yet
 * ---------------------------------------------------------------------------------------------
 * No drive is offered, so nothing can be written.
 * =========================================================================================== */

#[cfg(not(target_os = "linux"))]
mod missing {
    use std::path::Path;

    use anyhow::{Result, bail};

    use crate::{Drive, Progress};

    pub fn drives() -> Result<Vec<Drive>> {
        Ok(Vec::new())
    }

    pub fn copy(_: &Path, _: &Drive, _: &Path, _: &mut dyn FnMut(Progress) -> bool) -> Result<()> {
        bail!("copying to USB is not available on this system yet")
    }

    pub fn mount(_: &Drive) -> Result<()> {
        bail!("USB drives are not available on this system yet")
    }

    pub fn eject(_: &Drive) -> Result<()> {
        bail!("USB drives are not available on this system yet")
    }
}
