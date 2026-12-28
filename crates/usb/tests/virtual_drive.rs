/* =============================================================================================
 * Copying to a virtual drive on Windows
 * ---------------------------------------------------------------------------------------------
 * A FAT32 virtual disk stands for the USB drive: Windows uses the same file system driver, and
 * detaching it is like pulling the drive out. It needs an administrator, so it only runs when
 * asked for: cargo test -p polaris-usb --test virtual_drive -- --ignored
 * Known limit: Windows does not see it as USB, so how a real one is found and ejected is not
 * tested here.
 * =========================================================================================== */

#![cfg(windows)]

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

use polaris_usb::{Drive, copy, drives, eject};

struct Disk(PathBuf);

impl Disk {
    fn new(dir: &Path) -> Self {
        let disk = Self(dir.join("usb.vhd"));
        disk.part(
            "create vdisk file=\"{}\" maximum=600 type=expandable\nselect vdisk file=\"{}\"\n\
             attach vdisk\ncreate partition primary\nformat fs=fat32 quick label=POLARIS\nassign",
        );
        disk
    }

    fn part(&self, script: &str) {
        let file = self.0.with_extension("txt");
        fs::write(&file, script.replace("{}", self.0.to_str().unwrap())).unwrap();
        let out = Command::new("diskpart").arg("/s").arg(&file).output();
        let out = out.unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{text}");
    }

    fn detach(&self) {
        self.part("select vdisk file=\"{}\"\ndetach vdisk");
    }

    fn attach(&self) {
        self.part("select vdisk file=\"{}\"\nattach vdisk");
    }

    fn drive(&self) -> Option<Drive> {
        let all = drives().unwrap();
        all.into_iter()
            .find(|drive| drive.label.as_deref() == Some("POLARIS"))
    }

    fn wait(&self) -> Drive {
        let start = Instant::now();
        loop {
            match self.drive() {
                Some(drive) => return drive,
                None if start.elapsed() > Duration::from_secs(20) => panic!("no drive appeared"),
                None => sleep(Duration::from_millis(200)),
            }
        }
    }
}

fn noise(len: usize, mut seed: u32) -> Vec<u8> {
    let mut data = Vec::with_capacity(len);
    while data.len() < len {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        data.push((seed >> 24) as u8);
    }
    data
}

fn assert_same(src: &Path, copied: &Path) {
    for entry in fs::read_dir(src).unwrap() {
        let from = entry.unwrap().path();
        let to = copied.join(from.file_name().unwrap());
        if from.is_dir() {
            assert_same(&from, &to);
        } else {
            assert!(fs::read(&from).unwrap() == fs::read(&to).unwrap(), "{to:?}");
        }
    }
    let count = |dir: &Path| fs::read_dir(dir).unwrap().count();
    assert_eq!(count(src), count(copied), "{copied:?}");
}

#[test]
#[ignore = "creates a virtual disk, which needs an administrator"]
fn copies_survives_a_disconnection_and_ejects() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("usb-{}", std::process::id()));
    let src = dir.join("src");
    fs::create_dir_all(src.join("media")).unwrap();
    fs::write(src.join("default.xex"), noise(80 << 20, 1)).unwrap();
    fs::write(src.join("exact.bin"), noise(4 << 20, 2)).unwrap();
    for i in 0..1000 {
        fs::write(src.join(format!("media/{i}.bin")), noise(i * 7, i as u32)).unwrap();
    }
    let game = Path::new("Games/Red Condor");
    let disk = Disk::new(&dir);

    let drive = disk.wait();
    let mount = drive.mount.clone().unwrap();
    assert_eq!((drive.fs.as_str(), drive.read_only), ("FAT32", false));
    let system = std::env::var("SystemDrive").unwrap();
    assert!(
        drives()
            .unwrap()
            .iter()
            .all(|d| !d.mount.as_ref().unwrap().starts_with(&system))
    );

    let mut pulled = false;
    let error = copy(&src, &drive, game, &mut |p| {
        if !pulled && p.done > 10 << 20 {
            disk.detach();
            pulled = true;
        }
        true
    })
    .unwrap_err();
    assert!(
        format!("{error:#}").contains("was disconnected"),
        "{error:#}"
    );
    assert!(disk.drive().is_none());

    disk.attach();
    let again = disk.wait();
    assert_eq!(again.device, drive.device);
    let mut last = None;
    let start = Instant::now();
    copy(&src, &again, game, &mut |p| {
        last = Some(p);
        true
    })
    .unwrap();
    println!("copied and verified in {:?}", start.elapsed());
    let last = last.unwrap();
    assert!(last.verifying && last.done == last.total);

    disk.detach();
    disk.attach();
    let drive = disk.wait();
    assert_same(&src, &mount.join(game));

    let mut wrote = false;
    copy(&src, &drive, game, &mut |p| {
        wrote |= !p.verifying;
        true
    })
    .unwrap();
    assert!(!wrote);

    fs::write(mount.join(game).join("exact.bin"), noise(4 << 20, 9)).unwrap();
    let error = copy(&src, &drive, game, &mut |_| true).unwrap_err();
    assert!(
        format!("{error:#}").contains("already exists and is different"),
        "{error:#}"
    );
    assert!(fs::read(mount.join(game).join("exact.bin")).unwrap() == noise(4 << 20, 9));

    let large = dir.join("large.bin");
    File::create(&large).unwrap().set_len(700 << 20).unwrap();
    let error = copy(&large, &drive, Path::new("large.bin"), &mut |_| true).unwrap_err();
    assert!(
        format!("{error:#}").contains("not enough space"),
        "{error:#}"
    );

    let open = File::open(mount.join(game).join("exact.bin")).unwrap();
    assert!(eject(&drive).is_err());
    drop(open);
    eject(&drive).unwrap();
    let start = Instant::now();
    while disk.drive().is_some() {
        assert!(start.elapsed() < Duration::from_secs(15), "still there");
        sleep(Duration::from_millis(200));
    }
    let _ = fs::remove_dir_all(&dir);
}
