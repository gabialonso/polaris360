/* =============================================================================================
 * Finding drives, with made-up UDisks answers
 * ---------------------------------------------------------------------------------------------
 * Each case changes only what it needs of a FAT32 stick, such as a partition on top of a locked
 * one.
 * =========================================================================================== */

use super::*;
use crate::{check, copy};

const DISK: &str = "/org/freedesktop/UDisks2/drives/Stick";

struct Part {
    usage: &'static str,
    kind: &'static str,
    version: &'static str,
    mounts: &'static [&'static str],
    inside: Option<usize>,
}

const FAT: Part = Part {
    usage: "filesystem",
    kind: "vfat",
    version: "FAT32",
    mounts: &[],
    inside: None,
};

fn object(path: &str) -> OwnedObjectPath {
    ObjectPath::try_from(path).unwrap().into()
}

fn bytes(path: &str) -> Vec<u8> {
    [path.as_bytes(), b"\0"].concat()
}

fn properties<const N: usize>(list: [(&str, Value); N]) -> HashMap<String, OwnedValue> {
    list.into_iter()
        .map(|(name, value)| (name.into(), value.try_into().unwrap()))
        .collect()
}

fn disk(bus: &str, media: bool, parts: &[Part]) -> Vec<Found> {
    let block = |i| format!("/org/freedesktop/UDisks2/block_devices/sdb{i}");
    let drive = properties([
        ("ConnectionBus", bus.into()),
        ("MediaRemovable", media.into()),
    ]);
    let mut objects = Objects::from([(
        object(DISK),
        HashMap::from([("org.freedesktop.UDisks2.Drive".into(), drive)]),
    )]);
    for (i, part) in parts.iter().enumerate() {
        let on = |yes: bool, path: &str| Value::from(object(if yes { path } else { "/" }));
        let below = part.inside.map(block).unwrap_or_default();
        let mounts: Vec<_> = part.mounts.iter().map(|m| bytes(m)).collect();
        let mut interfaces = HashMap::from([
            (
                "org.freedesktop.UDisks2.Block".into(),
                properties([
                    ("Device", bytes(&format!("/dev/sdb{i}")).into()),
                    ("DeviceNumber", 2065u64.into()),
                    ("Drive", on(part.inside.is_none(), DISK)),
                    ("CryptoBackingDevice", on(part.inside.is_some(), &below)),
                    ("IdUsage", part.usage.into()),
                    ("IdType", part.kind.into()),
                    ("IdVersion", part.version.into()),
                    ("IdLabel", "GAMES".into()),
                    ("Size", 900u64.into()),
                    ("ReadOnly", false.into()),
                ]),
            ),
            (
                "org.freedesktop.UDisks2.Filesystem".into(),
                properties([("MountPoints", mounts.into())]),
            ),
        ]);
        if part.inside.is_none() {
            interfaces.insert("org.freedesktop.UDisks2.Partition".into(), HashMap::new());
        }
        objects.insert(object(&block(i)), interfaces);
    }
    parse(&objects)
}

fn ghost() -> Drive {
    Drive {
        device: "/dev/polaris-missing".into(),
        label: None,
        mount: Some("/".into()),
        fs: "FAT32".into(),
        size: 1,
        free: Some(1),
        read_only: false,
    }
}

#[test]
fn usb_and_memory_cards_are_listed() {
    const MOUNTED: Part = Part {
        mounts: &["/run/media/user/MY GAMES"],
        ..FAT
    };
    for (bus, media) in [("usb", false), ("sdio", true)] {
        let found = disk(bus, media, &[MOUNTED]);
        assert_eq!(found.len(), 1);
        let drive = Drive {
            device: "/dev/sdb0".into(),
            label: Some("GAMES".into()),
            mount: Some("/run/media/user/MY GAMES".into()),
            fs: "FAT32".into(),
            size: 900,
            free: None,
            read_only: false,
        };
        assert_eq!(found[0].drive, drive);
        assert_eq!(found[0].number, 2065);
        assert_eq!(found[0].disk.as_str(), DISK);
    }
    assert_eq!(disk("usb", false, &[FAT])[0].drive.mount, None);
}

#[test]
fn fat_version_is_visible() {
    let fs = |kind, version| {
        let part = Part {
            kind,
            version,
            ..FAT
        };
        disk("usb", false, &[part])[0].drive.fs.clone()
    };
    assert_eq!(fs("vfat", "FAT16"), "FAT16");
    assert_eq!(fs("ext4", "1.0"), "ext4");
    assert_eq!(fs("", ""), "");
}

#[test]
fn system_disk_on_usb_is_never_listed() {
    let hidden = |parts: &[Part]| disk("usb", true, parts).is_empty();
    for mounts in [&["/"], &["/boot"], &["/boot/efi"], &["/home"], &["/var"]] {
        assert!(hidden(&[FAT, Part { mounts, ..FAT }]));
    }
    let swap = Part {
        usage: "other",
        kind: "swap",
        ..FAT
    };
    assert!(hidden(&[FAT, swap]));
    let lvm = || Part {
        usage: "raid",
        kind: "LVM2_member",
        ..FAT
    };
    assert!(hidden(&[FAT, lvm()]));

    let luks = || Part {
        usage: "crypto",
        kind: "crypto_LUKS",
        ..FAT
    };
    let root = Part {
        kind: "btrfs",
        mounts: &["/home", "/"],
        inside: Some(1),
        ..FAT
    };
    assert!(hidden(&[FAT, luks(), root]));
    let inside = Some(1);
    assert!(hidden(&[FAT, luks(), Part { inside, ..lvm() }]));
    assert_eq!(disk("usb", true, &[FAT, luks()]).len(), 2);
}

#[test]
fn internal_or_unpartitioned_disks_are_not_listed() {
    assert!(disk("", false, &[FAT]).is_empty());
    assert!(disk("usb", true, &[]).is_empty());
}

#[test]
fn a_drive_that_is_gone_is_rejected() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let dest = Path::new("never-created");
    let problems = check(&src, &ghost(), dest).unwrap();
    assert!(problems[0].contains("no longer connected"), "{problems:?}");
    assert!(copy(&src, &ghost(), dest, &mut |_| true).is_err());
    assert!(mount(&ghost()).is_err());
    assert!(eject(&ghost()).is_err());
}
