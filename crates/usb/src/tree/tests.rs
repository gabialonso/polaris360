/* =============================================================================================
 * Verified copy, on a folder that stands for the drive
 * ---------------------------------------------------------------------------------------------
 * Each test folder has `src/` and `usb/` and deletes itself. A failure at any step names the
 * file, keeps what was finished and leaves no temporary files; a drive that goes away never
 * makes the copy write to what replaces it. A file with other contents and the same size is
 * only caught by `copy`, before it writes the rest. Windows does not let a test move an open
 * folder or create bad names: there `tests/virtual_drive.rs` disconnects a drive.
 * =========================================================================================== */

use super::*;
#[cfg(unix)]
use std::os::unix::fs::symlink;

struct Dir(PathBuf);

#[cfg(unix)]
fn open(path: &Path) -> Root {
    Root::new(File::open(path).unwrap())
}

#[cfg(windows)]
fn open(path: &Path) -> Root {
    Root::open(path).unwrap()
}

impl Dir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("polaris-usb-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src/sub/empty")).unwrap();
        fs::create_dir(dir.join("usb")).unwrap();
        let dir = Self(dir);
        dir.write("src/a.bin", &vec![7; BLOCK as usize + 5]);
        dir.write("src/sub/b.bin", b"data");
        dir.write("src/sub/zero", b"");
        dir
    }

    fn path(&self, path: &str) -> PathBuf {
        self.0.join(path)
    }

    fn write(&self, path: &str, data: &[u8]) {
        fs::write(self.path(path), data).unwrap();
    }

    fn items(&self) -> Vec<Item> {
        let (items, problems) = scan(&self.path("src"), Path::new("Content/game")).unwrap();
        assert_eq!(problems, [""; 0]);
        items
    }

    fn problems(&self) -> String {
        let (items, mut problems) = scan(&self.path("src"), Path::new("Content/game")).unwrap();
        problems.extend(check_with(&items, &self.path("usb"), 1 << 40, 4096).unwrap());
        problems.join("\n").replace('\\', "/")
    }

    fn copy(&self, progress: &mut dyn FnMut(Progress) -> bool) -> Result<()> {
        copy(&self.items(), &open(&self.path("usb")), progress)
    }

    fn assert_copied(&self) {
        for file in ["a.bin", "sub/b.bin", "sub/zero"] {
            let copied = fs::read(self.path("usb/Content/game").join(file)).unwrap();
            assert!(
                copied == fs::read(self.path("src").join(file)).unwrap(),
                "{file}"
            );
        }
        assert!(self.path("usb/Content/game/sub/empty").is_dir());
        assert_eq!(self.parts(), 0);
    }

    fn parts(&self) -> usize {
        let (items, _) = scan(&self.path("usb"), Path::new("")).unwrap();
        items
            .iter()
            .filter(|i| i.to.extension().is_some_and(|e| e == "part"))
            .count()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn copies_and_reports_progress() {
    let dir = Dir::new("copy");
    let mut seen = Vec::new();
    dir.copy(&mut |p| {
        seen.push(p);
        true
    })
    .unwrap();
    dir.assert_copied();
    assert!(seen.is_sorted_by_key(|p| p.done));
    let last = seen.last().unwrap();
    assert_eq!((last.done, last.total), (BLOCK + 9, BLOCK + 9));
    assert!(last.verifying && !seen[0].verifying && seen[0].speed > 0);
}

#[test]
fn single_file() {
    let dir = Dir::new("file");
    let (items, problems) = scan(&dir.path("src/a.bin"), Path::new("x/b.bin")).unwrap();
    assert_eq!(problems, [""; 0]);
    let usb = open(&dir.path("usb"));
    copy(&items, &usb, &mut |_| true).unwrap();
    assert_eq!(
        fs::metadata(dir.path("usb/x/b.bin")).unwrap().len(),
        BLOCK + 5
    );
    let (_, problems) = scan(&dir.path("src/a.bin"), Path::new("")).unwrap();
    assert_eq!(problems.len(), 1);
}

#[test]
fn copying_twice_skips_what_is_there() {
    let dir = Dir::new("twice");
    dir.copy(&mut |_| true).unwrap();
    let file = dir.path("usb/Content/game/a.bin");
    let before = fs::metadata(&file).unwrap().modified().unwrap();
    assert_eq!(dir.problems(), "");
    let mut wrote = false;
    dir.copy(&mut |p| {
        wrote |= !p.verifying;
        true
    })
    .unwrap();
    assert!(!wrote);
    assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), before);
}

#[test]
fn never_overwrites() {
    let dir = Dir::new("different");
    fs::create_dir_all(dir.path("usb/Content/game/sub")).unwrap();
    dir.write("usb/Content/game/sub/b.bin", b"DATA");
    assert_eq!(dir.problems(), "");
    let error = dir.copy(&mut |_| true).unwrap_err().to_string();
    assert!(error.contains("already exists and is different"), "{error}");
    assert_eq!(
        fs::read(dir.path("usb/Content/game/sub/b.bin")).unwrap(),
        b"DATA"
    );
    assert!(!dir.path("usb/Content/game/a.bin").exists());

    dir.write("usb/Content/game/sub/b.bin", b"else");
    dir.write("usb/Content/game/a.bin", b"short");
    assert!(
        dir.problems()
            .contains("already exists and is different: Content/game/a.bin")
    );
}

#[test]
fn a_file_that_appears_meanwhile_is_kept() {
    let dir = Dir::new("appears");
    let error = dir.copy(&mut |p| {
        if p.verifying {
            dir.write("usb/Content/game/a.bin", b"foreign");
        }
        true
    });
    assert!(error.is_err());
    assert_eq!(
        fs::read(dir.path("usb/Content/game/a.bin")).unwrap(),
        b"foreign"
    );
}

#[test]
fn cancel_and_resume() {
    let dir = Dir::new("cancel");
    let error = dir.copy(&mut |_| false).unwrap_err();
    assert!(format!("{error:#}").contains("cancelled"));
    assert!(!dir.path("usb/Content/game/a.bin").exists());
    assert_eq!(dir.parts(), 0);
    dir.copy(&mut |_| true).unwrap();
    dir.assert_copied();
}

#[test]
fn leftover_of_a_cut_copy_is_redone_and_others_are_kept() {
    let dir = Dir::new("interrupted");
    let items = dir.items();
    let a = items.iter().find(|i| i.from.ends_with("a.bin")).unwrap();
    fs::create_dir_all(dir.path("usb/Content/game")).unwrap();
    let left = dir.path("usb").join(part(a));
    fs::write(&left, "half done").unwrap();
    let foreign = dir.path("usb/Content/game/.polaris-0000000000000000.part");
    fs::write(&foreign, "foreign").unwrap();
    dir.copy(&mut |_| true).unwrap();
    assert!(!left.exists());
    assert_eq!(fs::read_to_string(&foreign).unwrap(), "foreign");
    fs::remove_file(foreign).unwrap();
    dir.assert_copied();
}

#[cfg(unix)]
#[test]
fn drive_gone_midway_never_writes_to_what_replaces_it() {
    let dir = Dir::new("disconnect");
    let (usb, away) = (dir.path("usb"), dir.path("usb-away"));
    let mut swapped = false;
    let result = dir.copy(&mut |p| {
        if p.verifying && !swapped {
            fs::rename(&usb, &away).unwrap();
            fs::create_dir(&usb).unwrap();
            fs::rename(away.join("Content"), dir.path("Content")).unwrap();
            swapped = true;
        }
        true
    });
    assert!(result.is_err());
    assert_eq!(fs::read_dir(&usb).unwrap().count(), 0);

    fs::rename(dir.path("Content"), away.join("Content")).unwrap();
    fs::remove_dir(&usb).unwrap();
    fs::rename(&away, &usb).unwrap();
    dir.copy(&mut |_| true).unwrap();
    dir.assert_copied();
}

#[test]
fn corruption_is_detected() {
    let dir = Dir::new("corrupt");
    let items = dir.items();
    let a = items.iter().find(|i| i.from.ends_with("a.bin")).unwrap();
    let left = dir.path("usb").join(part(a));
    let error = dir
        .copy(&mut |p| {
            if !p.verifying && p.done == (BLOCK + 5) / 2 {
                let mut data = fs::read(&left).unwrap();
                data[0] ^= 1;
                fs::write(&left, data).unwrap();
            }
            true
        })
        .unwrap_err();
    assert!(format!("{error:#}").contains("does not match"), "{error:#}");
    assert!(!dir.path("usb/Content/game/a.bin").exists());
}

#[cfg(unix)]
#[test]
fn rejects_bad_names() {
    let dir = Dir::new("names");
    let long = "x".repeat(43);
    for name in ["a:b", "end.", "end ", "A.BIN", &long] {
        dir.write(&format!("src/{name}"), b"");
    }
    dir.write(&format!("src/{}", "é".repeat(42)), b"");
    symlink("a.bin", dir.path("src/link")).unwrap();
    let problems = dir.problems();
    for expected in [
        "invalid name on FAT32: Content/game/a:b",
        "invalid name on FAT32: Content/game/end.",
        "invalid name on FAT32: Content/game/end ",
        "only by case",
        "longer than 42 characters: Content/game/x",
        "is a link",
    ] {
        assert!(problems.contains(expected), "{expected}\n{problems}");
    }
    assert_eq!(problems.lines().count(), 6, "{problems}");
}

#[test]
fn rejects_paths_outside_the_drive() {
    let dir = Dir::new("paths");
    for dest in ["../x", "a/../../x", "/etc", "a/.."] {
        let (items, problems) = scan(&dir.path("src"), Path::new(dest)).unwrap();
        assert!(items.is_empty() && problems.len() == 1, "{dest}");
    }
}

#[test]
fn four_gib_limit() {
    let dir = Dir::new("4g");
    let file = File::create(dir.path("src/sparse")).unwrap();
    file.set_len((4 << 30) - 1).unwrap();
    assert_eq!(dir.problems(), "");
    file.set_len(4 << 30).unwrap();
    assert!(dir.problems().contains("4 GiB or larger"));
}

#[test]
fn space_counts_whole_clusters() {
    let dir = Dir::new("space");
    let items = dir.items();
    let usb = dir.path("usb");
    let cluster = 32 << 10;
    let needed = BLOCK + 6 * cluster;
    let check = |free| check_with(&items, &usb, free, cluster).unwrap();
    assert_eq!(check(needed), [""; 0]);
    assert!(check(needed - 1)[0].contains("not enough space"));

    dir.copy(&mut |_| true).unwrap();
    assert_eq!(check(0), [""; 0]);
}

#[test]
fn many_small_files_are_copied_in_batches() {
    let dir = Dir::new("many");
    let count = BATCH_FILES * 2 + 3;
    for i in 0..count {
        dir.write(&format!("src/sub/{i}"), i.to_string().as_bytes());
    }
    for mut left in [1, 3, 5].map(|half| BATCH_FILES * half / 2) {
        let error = dir.copy(&mut |_| {
            left -= 1;
            left > 0
        });
        assert!(error.unwrap_err().to_string().contains("could not copy"));
        assert_eq!(dir.parts(), 0);
    }
    dir.copy(&mut |_| true).unwrap();
    dir.assert_copied();
    for i in 0..count {
        let copied = fs::read_to_string(dir.path(&format!("usb/Content/game/sub/{i}")));
        assert_eq!(copied.unwrap(), i.to_string());
    }
}
