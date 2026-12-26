use super::*;
use serde_json::json;

/// A disk with the given children; each case changes what it needs.
fn disk(tran: &str, rm: bool, children: Value) -> Vec<Drive> {
    let json = json!({"blockdevices": [{
        "path": "/dev/sdb", "type": "disk", "tran": tran, "rm": rm, "ro": false,
        "size": 1000, "fstype": null, "mountpoints": [], "children": children,
    }]});
    parse(json.to_string().as_bytes()).unwrap()
}

fn part(fstype: &str, fsver: &str, mounts: Value) -> Value {
    json!({
        "path": "/dev/sdb1", "type": "part", "tran": null, "rm": true, "ro": false, "size": 900,
        "fstype": fstype, "fsver": fsver, "fsavail": 500, "label": "GAMES", "mountpoints": mounts,
    })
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
fn real_lsblk_output() {
    // Real lsblk layout with made-up labels and sizes: unmounted USB, zram and a system NVMe.
    let drives = parse(include_bytes!("lsblk.json")).unwrap();
    assert_eq!(
        drives,
        [Drive {
            device: "/dev/sda1".into(),
            label: Some("GAMES".into()),
            mount: None,
            fs: "FAT32".into(),
            size: 16007561216,
            free: None,
            read_only: false,
        }]
    );
}

#[test]
fn mounted_usb() {
    // A USB hard disk is not reported as removable.
    for rm in [true, false] {
        let mounts = json!([null, "/run/media/user/MY GAMES"]);
        let drives = disk("usb", rm, json!([part("vfat", "FAT32", mounts)]));
        assert_eq!(drives.len(), 1);
        let mount = drives[0].mount.as_deref();
        assert_eq!(mount, Some(Path::new("/run/media/user/MY GAMES")));
        assert_eq!(drives[0].free, Some(500));
    }
}

#[test]
fn fat_version_is_visible() {
    let fs = |fstype, fsver| {
        disk("usb", true, json!([part(fstype, fsver, json!([]))]))[0]
            .fs
            .clone()
    };
    assert_eq!(fs("vfat", "FAT16"), "FAT16");
    assert_eq!(fs("ext4", "1.0"), "ext4");
}

#[test]
fn system_disk_on_usb_is_never_listed() {
    for mount in SYSTEM {
        let system = part("ext4", "1.0", json!([mount]));
        let other = part("vfat", "FAT32", json!([]));
        assert_eq!(disk("usb", true, json!([other, system])), []);
    }
    let swap = part("swap", "1", json!([]));
    assert_eq!(disk("usb", true, json!([swap])), []);

    let mut luks = part("crypto_LUKS", "2", json!([]));
    luks["children"] = json!([{"type": "crypt", "fstype": "btrfs", "mountpoints": ["/home", "/"]}]);
    assert_eq!(disk("usb", true, json!([luks])), []);
}

#[test]
fn internal_or_unpartitioned_disks_are_not_listed() {
    let data = || json!([part("vfat", "FAT32", json!(["/mnt/data"]))]);
    assert_eq!(disk("nvme", false, data()), []);
    assert_eq!(disk("sata", false, data()), []);
    assert_eq!(disk("usb", true, Value::Null), []);
    assert!(parse(b"{}").is_err());
}

#[test]
fn a_drive_that_is_gone_is_rejected() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let dest = Path::new("never-created");
    let problems = check(&src, &ghost(), dest).unwrap();
    assert!(problems[0].contains("no longer connected"), "{problems:?}");
    assert!(copy(&src, &ghost(), dest, &mut |_| true).is_err());
    assert!(eject(&ghost()).is_err());
}

#[test]
fn eject_command_lines() {
    let lines = |drive: &Drive| -> Vec<String> {
        let commands = eject_commands(drive);
        commands
            .iter()
            .map(|c| format!("{c:?}").replace('"', ""))
            .collect()
    };
    let mut drive = ghost();
    let power_off = "udisksctl power-off --no-user-interaction -b /dev/polaris-missing";
    let unmount = "udisksctl unmount --no-user-interaction -b /dev/polaris-missing";
    assert_eq!(lines(&drive), [unmount, power_off]);
    drive.mount = None;
    assert_eq!(lines(&drive), [power_off]);
}
