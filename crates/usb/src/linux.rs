/* =============================================================================================
 * Drives on Linux
 * ---------------------------------------------------------------------------------------------
 * Through UDisks, the system service desktops use. It also answers inside a Flatpak, which sees
 * neither the devices nor the programs of the system.
 * =========================================================================================== */

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs::File;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{Context, Result, ensure};
use nix::sys::statvfs::{FsFlags, statvfs};
use zbus::blocking::Connection;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

use crate::{Drive, Progress, tree};

/* =============================================================================================
 * Finding drives
 * ---------------------------------------------------------------------------------------------
 * Only partitions of external drives. One with a system mount point, swap, LVM or RAID counts
 * as the system disk and is never offered. UDisks tells whether the device is read-only, not
 * whether it is mounted that way.
 * =========================================================================================== */

const SYSTEM: [&str; 7] = ["/", "/boot", "/boot/efi", "/efi", "/home", "/usr", "/var"];

type Objects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

struct Found {
    drive: Drive,
    number: u64,
    partition: OwnedObjectPath,
    disk: OwnedObjectPath,
}

pub fn drives() -> Result<Vec<Drive>> {
    Ok(find()?.into_iter().map(|found| found.drive).collect())
}

fn find() -> Result<Vec<Found>> {
    let answer = call(
        "/org/freedesktop/UDisks2",
        "org.freedesktop.DBus.ObjectManager",
        "GetManagedObjects",
        &(),
    )?;
    let mut all = parse(&answer.body().deserialize()?);
    for Found { drive, .. } in &mut all {
        if let Some(Ok(stat)) = drive.mount.as_deref().map(statvfs) {
            drive.read_only |= stat.flags().contains(FsFlags::ST_RDONLY);
            drive.free = Some(stat.blocks_available() * stat.fragment_size());
        }
    }
    Ok(all)
}

fn call<B: serde::Serialize + zbus::zvariant::DynamicType>(
    path: &str,
    interface: &str,
    method: &str,
    body: &B,
) -> Result<zbus::Message> {
    static BUS: OnceLock<Connection> = OnceLock::new();
    let bus = match BUS.get() {
        Some(bus) => bus,
        None => {
            let bus = Connection::system().context("could not reach the system bus")?;
            BUS.get_or_init(|| bus)
        }
    };
    bus.call_method(
        Some("org.freedesktop.UDisks2"),
        path,
        Some(interface),
        method,
        body,
    )
    .with_context(|| format!("UDisks {method} failed"))
}

fn parse(objects: &Objects) -> Vec<Found> {
    let mut system = HashSet::new();
    let mut found = Vec::new();
    for (path, object) in objects {
        let Some(block) = Block::new(object) else {
            continue;
        };
        let Some(disk) = block.disk(objects) else {
            continue;
        };
        if block.is_system() {
            system.insert(disk.clone());
        }
        let Some(info) = objects
            .get(&disk)
            .and_then(|object| object.get("org.freedesktop.UDisks2.Drive"))
        else {
            continue;
        };
        let bus: Option<&str> = get(info, "ConnectionBus");
        let external = bus == Some("usb") || get(info, "MediaRemovable") == Some(true);
        if external
            && object.contains_key("org.freedesktop.UDisks2.Partition")
            && let Some((drive, number)) = block.describe()
        {
            found.push(Found {
                drive,
                number,
                partition: path.clone(),
                disk,
            });
        }
    }
    found.retain(|f| !system.contains(&f.disk));
    found.sort_by(|a, b| a.drive.device.cmp(&b.drive.device));
    found
}

fn get<'a, T: TryFrom<&'a Value<'a>>>(
    properties: &'a HashMap<String, OwnedValue>,
    name: &str,
) -> Option<T> {
    T::try_from(properties.get(name)?).ok()
}

fn unix_path(value: &Value) -> Option<PathBuf> {
    let bytes = Vec::<u8>::try_from(value.try_clone().ok()?).ok()?;
    let bytes = bytes.strip_suffix(b"\0").unwrap_or(&bytes);
    Some(OsStr::from_bytes(bytes).into())
}

/* =============================================================================================
 * Block devices
 * ---------------------------------------------------------------------------------------------
 * The physical drive is found also through LUKS. UDisks ends paths with a zero byte.
 * =========================================================================================== */

struct Block<'a> {
    block: &'a HashMap<String, OwnedValue>,
    mounts: Vec<PathBuf>,
}

impl<'a> Block<'a> {
    fn new(object: &'a HashMap<String, HashMap<String, OwnedValue>>) -> Option<Self> {
        let mounts = object
            .get("org.freedesktop.UDisks2.Filesystem")
            .and_then(|filesystem| match &**filesystem.get("MountPoints")? {
                Value::Array(mounts) => Some(mounts.iter().filter_map(unix_path).collect()),
                _ => None,
            });
        Some(Self {
            block: object.get("org.freedesktop.UDisks2.Block")?,
            mounts: mounts.unwrap_or_default(),
        })
    }

    fn disk(&self, objects: &Objects) -> Option<OwnedObjectPath> {
        let path = |name| get::<&ObjectPath>(self.block, name).filter(|path| path.as_str() != "/");
        if let Some(disk) = path("Drive") {
            return Some(disk.clone().into());
        }
        let locked = objects.get(path("CryptoBackingDevice")?)?;
        Block::new(locked)?.disk(objects)
    }

    fn is_system(&self) -> bool {
        get::<&str>(self.block, "IdUsage") == Some("raid")
            || get::<&str>(self.block, "IdType") == Some("swap")
            || self
                .mounts
                .iter()
                .any(|m| SYSTEM.iter().any(|s| m == Path::new(s)))
    }

    fn describe(&self) -> Option<(Drive, u64)> {
        let text = |name| get::<&str>(self.block, name).filter(|text| !text.is_empty());
        let kind = text("IdType").unwrap_or_default();
        let version = text("IdVersion").filter(|_| kind == "vfat");
        let drive = Drive {
            device: unix_path(self.block.get("Device")?)?.to_str()?.into(),
            label: text("IdLabel").map(String::from),
            mount: self.mounts.first().cloned(),
            fs: version.unwrap_or(kind).into(),
            size: get(self.block, "Size")?,
            free: None,
            read_only: get(self.block, "ReadOnly") != Some(false),
        };
        Some((drive, get(self.block, "DeviceNumber")?))
    }
}

/* =============================================================================================
 * Copying
 * ---------------------------------------------------------------------------------------------
 * The drive is looked for again and its mount point checked before writing. Another with the
 * same device, label and size looks identical. A file already there with the same size is
 * compared before anything is written: skipped if it matches, an error if not. An interrupted
 * copy is resumed by calling it again.
 * =========================================================================================== */

fn current(drive: &Drive) -> Result<Found> {
    let same =
        |d: &Drive| d.device == drive.device && d.label == drive.label && d.size == drive.size;
    find()?
        .into_iter()
        .find(|found| same(&found.drive))
        .with_context(|| format!("{} is no longer connected or has changed", drive.device))
}

fn open_root(drive: &Drive) -> Result<File> {
    let Found {
        drive: now, number, ..
    } = current(drive)?;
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
        root.metadata()?.dev() == number,
        "another drive is mounted at {}",
        mount.display()
    );
    nix::unistd::access(&mount, nix::unistd::AccessFlags::W_OK)
        .with_context(|| format!("no permission to write to {}", mount.display()))?;
    Ok(root)
}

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

/* =============================================================================================
 * Mounting and ejecting
 * ---------------------------------------------------------------------------------------------
 * Mounted where the desktop would. Ejecting powers off the whole drive.
 * =========================================================================================== */

pub fn mount(drive: &Drive) -> Result<()> {
    act(&current(drive)?.partition, "Filesystem", "Mount")
}

pub fn eject(drive: &Drive) -> Result<()> {
    let now = current(drive)?;
    if now.drive.mount.is_some() {
        act(&now.partition, "Filesystem", "Unmount")?;
    }
    act(&now.disk, "Drive", "PowerOff")
}

fn act(path: &OwnedObjectPath, interface: &str, method: &str) -> Result<()> {
    let interface = format!("org.freedesktop.UDisks2.{interface}");
    let options = HashMap::from([("auth.no_user_interaction", Value::from(true))]);
    call(path.as_str(), &interface, method, &(options,)).map(drop)
}

#[cfg(test)]
mod tests;
