/* =============================================================================================
 * Groups, with the real 7-Zip
 * ---------------------------------------------------------------------------------------------
 * Packages, archives and ISO images are built here; none comes from a real game.
 * =========================================================================================== */

use std::process::Command;

use super::*;
use crate::tests::{TempDir, remote};

fn package(name: &str) -> Vec<u8> {
    let mut data = vec![0; 0x1800];
    data[..4].copy_from_slice(b"LIVE");
    for (at, word) in [
        (0x344, 2u32),
        (0x348, 2),
        (0x354, 0x1234),
        (0x360, 0xFFED_0001),
    ] {
        data[at..at + 4].copy_from_slice(&word.to_be_bytes());
    }
    for (i, unit) in name.encode_utf16().enumerate() {
        data[0x411 + 2 * i..][..2].copy_from_slice(&unit.to_be_bytes());
    }
    data
}

fn pack(archive: &Path, options: &[&str], files: &[(&str, &[u8])]) {
    let source = archive.with_extension("source");
    fs::create_dir_all(&source).unwrap();
    for (name, data) in files {
        fs::write(source.join(name), data).unwrap();
    }
    let out = Command::new("7z")
        .args(["a", "-bso0"])
        .args(options)
        .arg("--")
        .arg(archive)
        .arg(source.join("*"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    fs::remove_dir_all(source).unwrap();
}

fn downloaded(queue: &mut Queue, name: &str) -> PathBuf {
    queue.add(&[remote(name, name)], None).unwrap();
    let file = queue.list().unwrap().pop().unwrap();
    fs::create_dir_all(&file.dir).unwrap();
    queue.set_state(&file, "done", None).unwrap();
    file.path()
}

fn process(queue: &Queue) -> Vec<Group> {
    let done = AtomicBool::new(true);
    queue
        .process_groups(&done, &AtomicBool::new(false), &mut |_| {})
        .unwrap();
    queue.groups().unwrap()
}

#[test]
fn extracts_two_levels_and_detects() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    let archive = downloaded(&mut queue, "Game.zip");
    let (third, second) = (tmp.0.join("third.zip"), tmp.0.join("second.7z"));
    pack(&third, &[], &[("too deep", &package("Third"))]);
    let third = fs::read(third).unwrap();
    pack(
        &second,
        &[],
        &[("b", &package("Second")), ("third.zip", &third)],
    );
    let second = fs::read(second).unwrap();
    pack(
        &archive,
        &[],
        &[("a", &package("First")), ("second.7z", &second)],
    );

    let group = process(&queue).remove(0);
    assert_eq!(group.state, "done", "{group:?}");
    assert_eq!(group.step, "detect");
    let dir = archive.parent().unwrap();
    let game = |path: &str, name: &str| Game {
        path: dir.join(path),
        kind: "STFS, content type 00000002".into(),
        name: Some(name.into()),
        title_id: 0xFFED_0001,
        media_id: 0x1234,
    };
    assert_eq!(
        group.games,
        [
            game("extracted-inner/b", "Second"),
            game("extracted/a", "First")
        ]
    );
    assert!(archive.exists());
    assert_eq!(process(&queue), [group]);
}

#[test]
fn loose_files_are_examined_without_extracting() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    let file = downloaded(&mut queue, "package");
    fs::write(&file, package("Loose")).unwrap();
    let other = downloaded(&mut queue, "readme.txt");
    fs::write(&other, "hello").unwrap();
    let groups = process(&queue);
    assert_eq!(groups[0].games[0].path, file);
    assert_eq!(groups[1].state, "done");
    let message = groups[1].message.as_ref().unwrap();
    assert!(message.contains("no game recognized"), "{message}");
    assert!(message.contains(other.parent().unwrap().to_str().unwrap()));
}

#[test]
fn a_password_is_asked_for_without_stopping_the_others() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    let secret = downloaded(&mut queue, "Secret.7z");
    pack(&secret, &["-psesame", "-mhe=on"], &[("a", &package("A"))]);
    let open = downloaded(&mut queue, "Open.zip");
    pack(&open, &[], &[("b", &package("B"))]);

    let groups = process(&queue);
    assert_eq!(groups[0].state, "password needed");
    assert_eq!(groups[1].state, "done");
    assert!(queue.locked("Open").is_err());

    let stop = AtomicBool::new(false);
    let unlock = |password| {
        let group = queue.locked("Secret.7z").unwrap();
        queue.unlock(group, password, &stop, |_| {}).unwrap()
    };
    assert_eq!(unlock("wrong").locked, 1);
    assert_eq!(unlock("sesame").ready, 1);
    assert_eq!(queue.groups().unwrap()[0].games.len(), 1);
    drop(queue);
    let stored = fs::read(tmp.0.join("queue.db")).unwrap();
    assert!(!stored.windows(6).any(|bytes| bytes == b"sesame"));
}

#[test]
fn only_the_step_that_failed_is_repeated() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    let archive = downloaded(&mut queue, "Game.zip");
    let inner = tmp.0.join("inner.7z");
    pack(&inner, &[], &[("a", &package("A"))]);
    let good = fs::read(&inner).unwrap();
    pack(&archive, &[], &[("inner.7z", &good[..good.len() - 20])]);
    let group = process(&queue).remove(0);
    assert_eq!((&*group.state, &*group.step), ("error", "extract"));

    let extracted = archive.with_file_name("extracted");
    fs::write(extracted.join("mark"), "x").unwrap();
    fs::write(extracted.join("inner.7z"), good).unwrap();
    assert_eq!(queue.retry_failed().unwrap(), 1);
    let group = process(&queue).remove(0);
    assert_eq!(group.state, "done", "{group:?}");
    assert!(extracted.join("mark").exists());
}

#[test]
fn a_new_part_makes_the_group_start_over() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    let archive = downloaded(&mut queue, "Game.zip");
    pack(&archive, &[], &[("a", &package("A"))]);
    assert_eq!(process(&queue)[0].state, "done");
    queue.add(&[remote("new", "Game.z01")], None).unwrap();
    assert!(process(&queue).is_empty());
    let part = queue.list().unwrap().pop().unwrap();
    queue.set_state(&part, "done", None).unwrap();
    assert_eq!(process(&queue)[0].output, "extracted (2)");
}

#[test]
fn reports_leftovers_without_deleting_them() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    let file = downloaded(&mut queue, "a.txt");
    fs::write(&file, "x").unwrap();
    process(&queue);
    let leftover = file.with_file_name(".polaris-extract-0123");
    fs::create_dir(&leftover).unwrap();
    let mut seen = Vec::new();
    queue
        .download(&AtomicBool::new(false), |event| {
            if let Event::Leftover(path) = event {
                seen.push(path.to_owned());
            }
        })
        .unwrap();
    assert_eq!(seen, std::slice::from_ref(&leftover));
    assert!(leftover.exists());
}

#[test]
fn a_queue_from_the_first_version_keeps_its_files() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    queue.add(&[remote("a", "a")], None).unwrap();
    queue
        .db
        .execute_batch("DROP TABLE groups; DROP TABLE games; PRAGMA user_version = 1")
        .unwrap();
    drop(queue);
    let queue = tmp.queue();
    assert_eq!(queue.list().unwrap().len(), 1);
    assert!(queue.groups().unwrap().is_empty());
}

#[test]
fn archives_inside_a_game_folder_are_left_alone() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    let archive = downloaded(&mut queue, "Game.zip");
    let asset = tmp.0.join("asset.zip");
    pack(&asset, &[], &[("x", b"x")]);
    let mut xbe = b"XBEH".to_vec();
    xbe.resize(0x400, 0);
    xbe[0x104..0x108].copy_from_slice(&0x10000u32.to_le_bytes());
    xbe[0x118..0x11c].copy_from_slice(&0x10178u32.to_le_bytes());
    xbe[0x180..0x184].copy_from_slice(&0xFFED_0001u32.to_le_bytes());
    let asset = fs::read(asset).unwrap();
    pack(
        &archive,
        &[],
        &[("default.xbe", &xbe), ("asset.zip", &asset)],
    );
    let group = process(&queue).remove(0);
    assert_eq!(group.games[0].kind, "XBE folder (original Xbox)");
    assert!(!archive.with_file_name("extracted-inner").exists());
}

/* =============================================================================================
 * Conversion
 * ---------------------------------------------------------------------------------------------
 * The smallest image `polaris_xbox` accepts: a volume with only a default.xex.
 * =========================================================================================== */

fn iso() -> Vec<u8> {
    const SECTOR: usize = 0x800;
    let mut xex = b"XEX2".to_vec();
    for word in [1, 0, 0, 0, 1, 0x0004_0006, 0x40] {
        xex.extend(u32::to_be_bytes(word));
    }
    xex.resize(0x40, 0);
    for word in [0x1234_ABCD, 0, 0, 0xFFED_0001, 0x0200_0101] {
        xex.extend(u32::to_be_bytes(word));
    }
    let mut entry = vec![0; 4];
    entry.extend(40u32.to_le_bytes());
    entry.extend((xex.len() as u32).to_le_bytes());
    entry.extend([0x20, 11]);
    entry.extend(b"default.xex");
    entry.resize(SECTOR, 0xff);
    let mut volume = b"MICROSOFT*XBOX*MEDIA".to_vec();
    volume.extend(33u32.to_le_bytes());
    volume.extend((SECTOR as u32).to_le_bytes());
    let mut iso = vec![0; 64 * SECTOR];
    for (sector, data) in [(0x20, volume), (33, entry), (40, xex)] {
        iso[sector * SECTOR..][..data.len()].copy_from_slice(&data);
    }
    iso
}

#[test]
fn an_iso_becomes_something_the_console_runs() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    let archive = downloaded(&mut queue, "Game.zip");
    pack(&archive, &[], &[("game.iso", &iso())]);
    let loose = downloaded(&mut queue, "loose.iso");
    fs::write(&loose, iso()).unwrap();
    let partial = loose.with_file_name(CONVERTING);
    fs::create_dir_all(partial.join("FFED0001")).unwrap();

    for _ in 0..2 {
        for group in process(&queue) {
            assert_eq!((&*group.state, &*group.step), ("done", "convert"));
            assert_eq!(group.games.len(), 1, "{group:?}");
            assert_eq!(group.games[0].kind, "GOD");
            assert!(crate::destinations(&group.games[0], "x").is_ok());
        }
        queue
            .db
            .execute("UPDATE groups SET state = 'pending'", [])
            .unwrap();
    }
    assert!(!partial.exists());
    assert!(loose.exists());

    queue.set_setting("iso", "xex").unwrap();
    for group in process(&queue) {
        assert_eq!(group.games[0].kind, "XEX folder");
        assert!(group.games[0].path.join("default.xex").exists());
    }
}

#[test]
fn a_broken_iso_is_reported() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    let loose = downloaded(&mut queue, "loose.iso");
    fs::write(&loose, iso()).unwrap();
    fs::write(loose.with_file_name("extracted-god-1"), "x").unwrap();
    let group = process(&queue).remove(0);
    assert_eq!(group.state, "error", "{group:?}");
}

#[test]
fn a_typed_password_reaches_the_thread_that_extracts() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    let secret = downloaded(&mut queue, "Secret.7z");
    pack(&secret, &["-psesame", "-mhe=on"], &[("a", &package("A"))]);
    let worker = queue.reopen().unwrap();
    let group = process(&worker).remove(0);
    assert_eq!(group.state, "password needed");
    queue.set_password(&group.dir, "wrong").unwrap();
    assert_eq!(process(&worker)[0].state, "password needed");
    queue.set_password(&group.dir, "sesame").unwrap();
    assert_eq!(process(&worker)[0].state, "done");
}

#[test]
fn a_queue_from_the_second_version_keeps_its_groups() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    let file = downloaded(&mut queue, "package");
    fs::write(&file, package("Loose")).unwrap();
    let groups = process(&queue);
    queue
        .db
        .execute_batch(
            "DROP TABLE settings;
             CREATE TABLE old (dir TEXT PRIMARY KEY, output TEXT NOT NULL,
                 step TEXT NOT NULL DEFAULT 'extract' CHECK (step IN ('extract', 'detect')),
                 state TEXT NOT NULL DEFAULT 'pending', message TEXT) STRICT;
             INSERT INTO old SELECT * FROM groups;
             DROP TABLE groups;
             ALTER TABLE old RENAME TO groups;
             PRAGMA user_version = 2",
        )
        .unwrap();
    drop(queue);
    let queue = tmp.queue();
    assert_eq!(queue.groups().unwrap(), groups);
    queue.set_setting("iso", "xex").unwrap();
    assert_eq!(queue.setting("iso").unwrap().unwrap(), "xex");
}
