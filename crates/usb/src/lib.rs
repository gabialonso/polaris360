//! Lists USB drives and makes verified copies to FAT32.

mod tree;

use std::fs::{self, File};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};
use nix::sys::statvfs::{FsFlags, statvfs};
use serde_json::Value;

/// Mount points that give away the system disk.
const SYSTEM: [&str; 8] = [
    "/",
    "/boot",
    "/boot/efi",
    "/efi",
    "/home",
    "/usr",
    "/var",
    "[SWAP]",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Drive {
    pub device: String,
    pub label: Option<String>,
    pub mount: Option<PathBuf>,
    /// `FAT32`, `FAT16` or `FAT12` for FAT; otherwise the name lsblk gives (`ext4`, `exfat`).
    pub fs: String,
    pub size: u64,
    pub free: Option<u64>,
    pub read_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Progress {
    /// Writing and verifying count half each: it reaches `total` only once everything is verified.
    pub done: u64,
    pub total: u64,
    /// Bytes per second for the last block, measured against the drive.
    pub speed: u64,
    pub verifying: bool,
}

pub fn drives() -> Result<Vec<Drive>> {
    let mut cmd = Command::new("lsblk");
    // Without NAME, lsblk prints a flat list that does not say which disk a partition is on.
    cmd.args(["-J", "-b", "-o"])
        .arg("NAME,PATH,TYPE,TRAN,RM,RO,SIZE,FSTYPE,FSVER,FSAVAIL,LABEL,MOUNTPOINTS");
    let mut drives = parse(&run(cmd)?)?;
    for drive in &mut drives {
        // lsblk reports whether the device is read-only, not whether it is mounted that way.
        if let Some(Ok(stat)) = drive.mount.as_deref().map(statvfs) {
            drive.read_only |= stat.flags().contains(FsFlags::ST_RDONLY);
        }
    }
    Ok(drives)
}

fn parse(json: &[u8]) -> Result<Vec<Drive>> {
    let json: Value = serde_json::from_slice(json).context("lsblk returned invalid output")?;
    let disks = json["blockdevices"]
        .as_array()
        .context("lsblk listed no devices")?;
    Ok(disks
        .iter()
        .filter(|d| d["type"] == "disk" && (d["tran"] == "usb" || d["rm"] == true))
        .filter(|d| !is_system(d))
        .flat_map(children)
        .filter(|p| p["type"] == "part")
        .filter_map(|p| {
            let text = |name: &str| p[name].as_str().map(String::from);
            let fs = text("fstype").unwrap_or_default();
            Some(Drive {
                device: text("path")?,
                label: text("label"),
                mount: mounts(p).next().map(PathBuf::from),
                fs: text("fsver").filter(|_| fs == "vfat").unwrap_or(fs),
                size: p["size"].as_u64()?,
                free: p["fsavail"].as_u64(),
                read_only: p["ro"] != false,
            })
        })
        .collect())
}

fn children(device: &Value) -> impl Iterator<Item = &Value> {
    device["children"].as_array().into_iter().flatten()
}

fn mounts(device: &Value) -> impl Iterator<Item = &str> {
    let mounts = device["mountpoints"].as_array().into_iter().flatten();
    mounts.filter_map(Value::as_str)
}

/// Also looks at what sits on top of the partitions: LUKS, LVM, RAID.
fn is_system(device: &Value) -> bool {
    device["fstype"] == "swap"
        || mounts(device).any(|m| SYSTEM.contains(&m))
        || children(device).any(is_system)
}

/// The same drive as it is now. Another with the same device, label and size looks identical.
fn current(drive: &Drive) -> Result<Drive> {
    drives()?
        .into_iter()
        .find(|d| d.device == drive.device && d.label == drive.label && d.size == drive.size)
        .with_context(|| format!("{} is no longer connected or has changed", drive.device))
}

/// Opens the root of the drive after checking that it is writable.
fn open_root(drive: &Drive) -> Result<File> {
    let now = current(drive)?;
    ensure!(
        matches!(now.fs.as_str(), "FAT32" | "vfat"),
        "{} is not FAT32 (it is {})",
        now.device,
        if now.fs.is_empty() {
            "unknown"
        } else {
            &now.fs
        }
    );
    let mount = now
        .mount
        .with_context(|| format!("{} is not mounted", now.device))?;
    ensure!(
        drive.mount.as_ref() == Some(&mount),
        "the mount point of {} has changed",
        now.device
    );
    ensure!(!now.read_only, "{} is read-only", now.device);
    let root = File::open(&mount).with_context(|| format!("could not open {mount:?}"))?;
    ensure!(
        root.metadata()?.dev() == fs::metadata(&now.device)?.rdev(),
        "another drive is mounted at {}",
        mount.display()
    );
    nix::unistd::access(&mount, nix::unistd::AccessFlags::W_OK)
        .with_context(|| format!("no permission to write to {}", mount.display()))?;
    Ok(root)
}

/// Problems that prevent copying; empty means it is fine to copy.
///
/// A file already there with the same size is not reported: `copy` compares the contents before
/// writing anything, skips it if they match and fails if they differ.
pub fn check(src: &Path, drive: &Drive, dest: &Path) -> Result<Vec<String>> {
    Ok(prepare(src, drive, dest)?.2)
}

fn prepare(
    src: &Path,
    drive: &Drive,
    dest: &Path,
) -> Result<(Vec<tree::Item>, Result<File>, Vec<String>)> {
    let (items, mut problems) = tree::scan(src, dest)?;
    let root = open_root(drive);
    match &root {
        Ok(root) => problems.extend(tree::check(&items, root)?),
        Err(e) => problems.push(format!("{e:#}")),
    }
    Ok((items, root, problems))
}

/// Copies the contents of `src` (or the file `src`) as `dest`, never overwriting anything.
///
/// Cancelling is an error. To resume an interrupted copy, call it again with the same arguments.
pub fn copy(
    src: &Path,
    drive: &Drive,
    dest: &Path,
    progress: &mut dyn FnMut(Progress) -> bool,
) -> Result<()> {
    let (items, root, problems) = prepare(src, drive, dest)?;
    ensure!(problems.is_empty(), "cannot copy: {}", problems.join("; "));
    tree::copy(&items, &root?, progress).map_err(|e| {
        if open_root(drive).is_ok() {
            return e;
        }
        e.context("the drive was disconnected; reconnect it to resume the copy")
    })
}

/// Mounts a drive that is plugged in, where the desktop would.
pub fn mount(drive: &Drive) -> Result<()> {
    let mut cmd = Command::new("udisksctl");
    cmd.args(["mount", "--no-user-interaction", "-b", &drive.device]);
    run(cmd).map(drop)
}

/// Unmounts the partition and powers off the whole drive.
pub fn eject(drive: &Drive) -> Result<()> {
    for cmd in eject_commands(&current(drive)?) {
        run(cmd)?;
    }
    Ok(())
}

fn eject_commands(drive: &Drive) -> Vec<Command> {
    let command = |action| {
        let mut cmd = Command::new("udisksctl");
        cmd.args([action, "--no-user-interaction", "-b", &drive.device]);
        cmd
    };
    let unmount = drive.mount.as_ref().map(|_| command("unmount"));
    unmount.into_iter().chain([command("power-off")]).collect()
}

fn run(mut cmd: Command) -> Result<Vec<u8>> {
    let name = cmd.get_program().to_string_lossy().into_owned();
    let out = cmd
        .output()
        .with_context(|| format!("could not run {name}; is it installed?"))?;
    if !out.status.success() {
        let action = cmd.get_args().next().unwrap_or_default();
        bail!(
            "{name} {} failed: {}",
            action.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(out.stdout)
}

#[cfg(test)]
mod tests;
