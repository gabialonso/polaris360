use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use polaris_xbox::{Detected, Kind, detect, iso_to_god, iso_to_xex};
use sha1::{Digest, Sha1};

const SECTOR: u64 = 0x800;
const BLOCK: usize = 0x1000;
const PART_DATA: u64 = 0xa1c4 * BLOCK as u64;
const XGD3: u64 = 0x2080000;
const TITLE_ID: u32 = 0xFFED_0001;
const MEDIA_ID: u32 = 0x1234_ABCD;

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Dir(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/* =============================================================================================
 * Building an ISO
 * ---------------------------------------------------------------------------------------------
 * Sparse: the descriptor at sector 0x20, the root table at 33 and the executable at 40, with a
 * distinct mark every 64 KiB to catch blocks out of order. In a table each entry is the right
 * child of the previous one.
 * =========================================================================================== */

fn write_at(mut file: &File, data: &[u8], offset: u64) {
    file.seek(SeekFrom::Start(offset)).unwrap();
    file.write_all(data).unwrap();
}

fn entry(sector: u32, size: u32, attributes: u8, name: &str) -> Vec<u8> {
    let mut e = vec![0; 4];
    e.extend(sector.to_le_bytes());
    e.extend(size.to_le_bytes());
    e.extend([attributes, name.len() as u8]);
    e.extend(name.as_bytes());
    e.resize(e.len().next_multiple_of(4), 0xff);
    e
}

fn table(entries: &[Vec<u8>]) -> Vec<u8> {
    let mut table = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        let start = table.len();
        table.extend(entry);
        if i + 1 < entries.len() {
            let next = (table.len() / 4) as u16;
            table[start + 2..start + 4].copy_from_slice(&next.to_le_bytes());
        }
    }
    table
}

fn build_iso(path: &Path, root: u64, len: u64, table: &[u8], exe: &[u8]) {
    let iso = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(path)
        .unwrap();
    iso.set_len(root + len).unwrap();
    for offset in (0x20000..len - 8).step_by(0x10000) {
        write_at(&iso, &offset.to_le_bytes(), root + offset);
    }

    let mut table = table.to_vec();
    table.resize(table.len().next_multiple_of(SECTOR as usize), 0xff);
    write_at(&iso, &table, root + 33 * SECTOR);

    let mut descriptor = b"MICROSOFT*XBOX*MEDIA".to_vec();
    descriptor.extend(33u32.to_le_bytes());
    descriptor.extend((table.len() as u32).to_le_bytes());
    write_at(&iso, &descriptor, root + 0x20 * SECTOR);
    write_at(&iso, exe, root + 40 * SECTOR);
}

fn xex() -> Vec<u8> {
    let mut xex = b"XEX2".to_vec();
    for word in [1, 0, 0, 0, 1, 0x0004_0006, 0x40] {
        xex.extend(u32::to_be_bytes(word));
    }
    xex.resize(0x40, 0);
    for word in [MEDIA_ID, 0, 0, TITLE_ID, 0x0200_0101] {
        xex.extend(u32::to_be_bytes(word));
    }
    xex
}

fn build_game(path: &Path, root: u64, len: u64, xex_size: u32) {
    build_iso(
        path,
        root,
        len,
        &entry(40, xex_size, 0x20, "default.xex"),
        &xex(),
    );
}

fn sha1(data: &[u8]) -> [u8; 20] {
    Sha1::digest(data).into()
}

fn be32(data: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes(data[offset..offset + 4].try_into().unwrap())
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/* =============================================================================================
 * Checking a GOD
 * ---------------------------------------------------------------------------------------------
 * Recomputes every hash without `iso2god` and compares the data with the ISO.
 * =========================================================================================== */

fn verify(iso: &Path, root: u64, out: &Path, header: &Path, used: u64, part_count: usize) {
    let kind = out.join("FFED0001/00007000");
    assert_eq!(header, kind.join("1234ABCD"));
    assert_eq!(names(out), ["FFED0001"]);
    assert_eq!(names(&out.join("FFED0001")), ["00007000"]);
    assert_eq!(names(&kind), ["1234ABCD", "1234ABCD.data"]);
    let data_dir = kind.join("1234ABCD.data");
    let expected: Vec<_> = (0..part_count).map(|i| format!("Data{i:04}")).collect();
    assert_eq!(names(&data_dir), expected);

    let mut iso = File::open(iso).unwrap();
    let mut position = root;
    let mut total = 0;
    let mut next_master = None;
    let mut first_master = [0; 20];
    for name in &expected {
        let part = fs::read(data_dir.join(name)).unwrap();
        total += part.len() as u64;
        let (master, rest) = part.split_at(BLOCK);
        if let Some(hash) = next_master {
            assert_eq!(sha1(master), hash, "broken MHT chain in {name}");
        } else {
            first_master = sha1(master);
        }

        let mut hashes = master.chunks(20);
        for subpart in rest.chunks(0xcd * BLOCK) {
            let (list, data) = subpart.split_at(BLOCK);
            assert_eq!(hashes.next().unwrap(), sha1(list));
            let mut block_hashes = list.chunks(20);
            for block in data.chunks(BLOCK) {
                assert_eq!(block_hashes.next().unwrap(), sha1(block));
            }
            assert!(block_hashes.flatten().all(|b| *b == 0));

            let mut original = vec![0; data.len()];
            iso.seek(SeekFrom::Start(position)).unwrap();
            iso.read_exact(&mut original).unwrap();
            assert!(original == data, "data differs in {name}");
            position += data.len() as u64;
        }
        next_master = Some(hashes.next().unwrap().try_into().unwrap());
        assert!(hashes.flatten().all(|b| *b == 0));
    }
    assert_eq!(next_master, Some([0; 20]), "the last part must not chain");
    assert_eq!(position, root + used);

    let con = fs::read(header).unwrap();
    assert_eq!(con[0x37d..0x391], first_master);
    assert_eq!(con[0x32c..0x340], sha1(&con[0x344..0xb000]));
    assert_eq!(be32(&con, 0x344), 0x7000);
    assert_eq!(be32(&con, 0x354), MEDIA_ID);
    assert_eq!(be32(&con, 0x360), TITLE_ID);
    assert_eq!(be32(&con, 0x391) as u64, used.div_ceil(BLOCK as u64));
    assert_eq!(con[0x3a0..0x3a4], (part_count as u32).to_le_bytes());
    assert_eq!(be32(&con, 0x3a4) as u64, total / 0x100);
}

#[test]
fn one_part_with_partition_offset() {
    let dir = Dir::new("one");
    let (iso, out) = (dir.0.join("game.iso"), dir.0.join("god"));
    build_game(&iso, XGD3, 3 << 20, 0x20_0000);
    let header = iso_to_god(&iso, &out).unwrap();
    verify(&iso, XGD3, &out, &header, 3 << 20, 1);
}

#[test]
fn file_after_empty_entry_is_kept_and_parts_are_chained() {
    let dir = Dir::new("two");
    let (iso, out) = (dir.0.join("game.iso"), dir.0.join("god"));
    let len = PART_DATA + (1 << 20);
    let table = table(&[
        entry(40, 0x1000, 0x20, "default.xex"),
        entry(0, 0, 0x20, "empty"),
        entry((PART_DATA / SECTOR) as u32 + 8, 0x1000, 0x20, "z"),
    ]);
    build_iso(&iso, 0, len, &table, &xex());
    let header = iso_to_god(&iso, &out).unwrap();
    verify(&iso, 0, &out, &header, len, 2);
}

#[test]
fn existing_destination_is_never_touched() {
    let dir = Dir::new("existing");
    let (iso, out) = (dir.0.join("game.iso"), dir.0.join("god"));
    build_game(&iso, 0, 1 << 20, 0x1000);
    let old = out.join("FFED0001/00007000/1234ABCD.data/Data0000");
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    fs::write(&old, "previous").unwrap();

    assert!(iso_to_god(&iso, &out).is_err());
    assert_eq!(fs::read(&old).unwrap(), b"previous");
    assert_eq!(names(&out.join("FFED0001/00007000")), ["1234ABCD.data"]);

    let empty = dir.0.join("empty");
    fs::create_dir(&empty).unwrap();
    assert!(iso_to_god(&iso, &empty).is_err());
    assert!(names(&empty).is_empty());
}

/* =============================================================================================
 * Corrupt images
 * ---------------------------------------------------------------------------------------------
 * They include what makes iso2god overflow or recurse forever: a certificate before the base
 * address, a folder that points at the root table, loops and folders that double at each level.
 * =========================================================================================== */

#[test]
fn invalid_iso_is_an_error_and_writes_nothing() {
    let dir = Dir::new("invalid");
    let out = dir.0.join("god");
    let path = |name: &str| dir.0.join(name);

    fs::write(path("empty"), "").unwrap();
    fs::write(path("garbage"), vec![0xa5; 1 << 20]).unwrap();
    build_iso(&path("no-exe"), 0, 1 << 20, &entry(40, 100, 0x20, "a"), &[]);
    build_iso(
        &path("broken-xex"),
        0,
        1 << 20,
        &entry(40, 100, 0x20, "default.xex"),
        b"JUNK",
    );
    build_game(&path("truncated"), 0, 1 << 20, 2 << 20);
    let mut xbe = b"XBEH".to_vec();
    xbe.resize(0x200, 0);
    xbe[0x104] = 1;
    build_iso(
        &path("broken-xbe"),
        0,
        1 << 20,
        &entry(40, 0x200, 0x20, "default.xbe"),
        &xbe,
    );
    build_iso(
        &path("cycle"),
        0,
        1 << 20,
        &entry(33, 0x800, 0x10, "a"),
        &[],
    );

    let after_empty = table(&[
        entry(40, 0x1000, 0x20, "default.xex"),
        entry(0, 0, 0x20, "empty"),
        entry(512, 0x1000, 0x20, "z"),
    ]);
    let cut = path("truncated-after-empty");
    build_iso(&cut, 0, 1 << 20, &after_empty, &xex());

    for name in [
        "missing",
        "empty",
        "garbage",
        "no-exe",
        "broken-xex",
        "truncated",
        "truncated-after-empty",
        "broken-xbe",
        "cycle",
    ] {
        let error = iso_to_god(&path(name), &out).expect_err(name);
        println!("{name}: {error:#}");
        assert!(iso_to_xex(&path(name), &out).is_err(), "{name}");
        assert!(!out.exists(), "{name} left files behind");
    }
}

fn assert_rejected(iso: &Path, out: &Path, reason: &str) {
    let error = format!("{:#}", iso_to_god(iso, out).unwrap_err());
    println!("{error}");
    assert!(error.contains(reason), "{error}");
    assert!(!out.exists());
}

#[test]
fn deeply_nested_directories_are_rejected() {
    let dir = Dir::new("deep");
    let iso = dir.0.join("game.iso");
    let count = 6000;
    build_iso(&iso, 0, 14 << 20, &entry(34, 0x800, 0x10, "a"), &[]);
    let file = File::options().write(true).open(&iso).unwrap();
    for sector in 34..34 + count {
        let mut table = entry(sector + 1, 0x800, 0x10, "a");
        table.resize(SECTOR as usize, 0xff);
        write_at(&file, &table, sector as u64 * SECTOR);
    }
    assert_rejected(&iso, &dir.0.join("god"), "nested too deeply");
}

#[test]
fn looping_entries_are_rejected() {
    let dir = Dir::new("loop");
    let iso = dir.0.join("game.iso");
    let mut table = table(&[entry(40, 1, 0x20, "a"), entry(40, 1, 0x20, "b")]);
    table[16..18].copy_from_slice(&4u16.to_le_bytes());
    build_iso(&iso, 0, 1 << 20, &table, &[]);
    assert_rejected(&iso, &dir.0.join("god"), "loop");
}

#[test]
fn too_many_entries_are_rejected() {
    let dir = Dir::new("many");
    let iso = dir.0.join("game.iso");
    let table = table(&[entry(33, 0x800, 0x10, "a"), entry(33, 0x800, 0x10, "b")]);
    build_iso(&iso, 0, 1 << 20, &table, &[]);
    assert_rejected(&iso, &dir.0.join("god"), "too many");
}

/* =============================================================================================
 * Extracting to a folder
 * ---------------------------------------------------------------------------------------------
 * A failure midway is forced with a path that barely fits in PATH_MAX, which Windows does not
 * have.
 * =========================================================================================== */

#[test]
fn executable_listed_after_an_empty_file_is_found() {
    let dir = Dir::new("after-empty");
    let (iso, out) = (dir.0.join("game.iso"), dir.0.join("god"));
    let table = table(&[
        entry(0, 0, 0x20, "a"),
        entry(40, 0x1000, 0x20, "default.xex"),
    ]);
    build_iso(&iso, 0, 1 << 20, &table, &xex());
    let found = detect(&dir.0).unwrap();
    assert_eq!((found.len(), found[0].kind), (1, Kind::Iso));
    let header = iso_to_god(&iso, &out).unwrap();
    verify(&iso, 0, &out, &header, 1 << 20, 1);
}

#[test]
fn extracts_every_file_and_folder() {
    let dir = Dir::new("extract");
    let (iso, out) = (dir.0.join("game.iso"), dir.0.join("game"));
    let exe = xex();
    let mut root = [
        entry(50, 0x800, 0x10, "media"),
        entry(40, exe.len() as u32, 0x20, "Default.xex"),
        entry(0, 0, 0x10, "nothing"),
        entry(51, 0x800, 0x10, "padded"),
    ]
    .concat();
    let offsets = [0, 20, 48, 72];
    root[0..2].copy_from_slice(&(offsets[1] as u16 / 4).to_le_bytes());
    root[2..4].copy_from_slice(&(offsets[3] as u16 / 4).to_le_bytes());
    root[72..74].copy_from_slice(&(offsets[2] as u16 / 4).to_le_bytes());
    build_iso(&iso, XGD3, 1 << 20, &root, &exe);

    let file = File::options().write(true).open(&iso).unwrap();
    let write_sector = |sector: u64, data: &[u8]| {
        write_at(&file, data, XGD3 + sector * SECTOR);
    };
    let media = table(&[
        entry(0, 0, 0x20, "empty.bin"),
        entry(60, 5000, 0x20, "movie.bik"),
        entry(52, 0x800, 0x10, "sub"),
    ]);
    write_sector(50, &media);
    write_sector(51, &[0xff; SECTOR as usize]);
    write_sector(52, &entry(70, 3, 0x20, "x"));
    let movie: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
    write_sector(60, &movie);
    write_sector(70, b"abc");

    assert_eq!(iso_to_xex(&iso, &out).unwrap(), out);
    assert_eq!(names(&out), ["Default.xex", "media", "nothing", "padded"]);
    assert_eq!(names(&out.join("media")), ["empty.bin", "movie.bik", "sub"]);
    assert_eq!(names(&out.join("media/sub")), ["x"]);
    assert!(names(&out.join("nothing")).is_empty());
    assert!(names(&out.join("padded")).is_empty());
    assert_eq!(fs::read(out.join("Default.xex")).unwrap(), exe);
    assert_eq!(fs::read(out.join("media/empty.bin")).unwrap(), b"");
    assert_eq!(fs::read(out.join("media/movie.bik")).unwrap(), movie);
    assert_eq!(fs::read(out.join("media/sub/x")).unwrap(), b"abc");
    assert_eq!(detect(&out).unwrap()[0].kind, Kind::XexFolder);

    fs::write(out.join("media/sub/x"), "mine").unwrap();
    assert!(iso_to_xex(&iso, &out).is_err());
    assert_eq!(fs::read(out.join("media/sub/x")).unwrap(), b"mine");
}

#[test]
fn unsafe_names_are_rejected() {
    let dir = Dir::new("names");
    let out = dir.0.join("game");
    let bad = [
        "",
        ".",
        "..",
        "a/b",
        "/a",
        "a\\b",
        "a:b",
        "a*",
        "a?",
        "a|b",
        "a<b",
        "a>b",
        "a\"b",
        "a\nb",
        "a\0b",
        "\u{7f}",
        "é",
        "a.",
        "a ",
        "DEFAULT.XEX",
    ];
    for (i, name) in bad.iter().enumerate() {
        let iso = dir.0.join(format!("{i}.iso"));
        let exe = entry(40, 0x54, 0x20, "default.xex");
        let table = table(&[exe, entry(41, 1, 0x20, name)]);
        build_iso(&iso, 0, 1 << 20, &table, &xex());
        let error = format!("{:#}", iso_to_xex(&iso, &out).expect_err(name));
        let reason = ["unsupported name", "repeated name"][(*name == "DEFAULT.XEX") as usize];
        assert!(error.contains(reason), "{name:?}: {error}");
        assert!(!out.exists(), "{name:?}");
    }
}

#[test]
fn files_larger_than_the_iso_in_total_are_rejected() {
    let dir = Dir::new("total");
    let (iso, out) = (dir.0.join("game.iso"), dir.0.join("game"));
    let table = table(&[
        entry(40, 600 << 10, 0x20, "default.xex"),
        entry(40, 600 << 10, 0x20, "z"),
    ]);
    build_iso(&iso, 0, 1 << 20, &table, &xex());
    let error = format!("{:#}", iso_to_xex(&iso, &out).unwrap_err());
    assert!(error.contains("larger than the ISO"), "{error}");
    assert!(!out.exists());
}

#[cfg(unix)]
#[test]
fn failure_midway_reports_the_incomplete_folder() {
    let dir = Dir::new("midway");
    let iso = dir.0.join("game.iso");
    build_game(&iso, 0, 1 << 20, 0x1000);
    let padding = "/.".repeat((4082 - dir.0.as_os_str().len()) / 2);
    let out = PathBuf::from(format!("{}{padding}/god", dir.0.display()));

    for convert in [iso_to_god, iso_to_xex] {
        let error = convert(&iso, &out).unwrap_err().to_string();
        assert!(error.contains(out.to_str().unwrap()), "{error}");
        assert!(error.contains("incomplete"), "{error}");
        assert!(error.contains("deleted by hand"), "{error}");
        fs::remove_dir(dir.0.join("god")).unwrap();
    }
}

/* =============================================================================================
 * Detection
 * ---------------------------------------------------------------------------------------------
 * Minimal STFS headers, with offsets from Free60. Paths are compared with `/` on every system.
 * =========================================================================================== */

fn container(magic: &[u8; 4], content_type: u32, display: &str, title: &str) -> Vec<u8> {
    let mut header = vec![0; 0xb000];
    let mut put = |at: usize, bytes: &[u8]| header[at..at + bytes.len()].copy_from_slice(bytes);
    put(0, magic);
    put(0x344, &content_type.to_be_bytes());
    put(0x348, &2u32.to_be_bytes());
    put(0x354, &MEDIA_ID.to_be_bytes());
    put(0x360, &TITLE_ID.to_be_bytes());
    for (at, text) in [(0x411, display), (0x1691, title)] {
        let text: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
        put(at, &text);
    }
    header
}

fn xbe() -> Vec<u8> {
    let mut xbe = b"XBEH".to_vec();
    xbe.resize(0x400, 0);
    xbe[0x104..0x108].copy_from_slice(&0x10000u32.to_le_bytes());
    xbe[0x118..0x11c].copy_from_slice(&0x10178u32.to_le_bytes());
    xbe[0x180..0x184].copy_from_slice(&TITLE_ID.to_le_bytes());
    xbe
}

fn write(path: PathBuf, data: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

fn found(dir: &Path) -> Vec<(String, Detected)> {
    let mut found: Vec<_> = detect(dir)
        .unwrap()
        .into_iter()
        .map(|d| {
            (
                d.path
                    .strip_prefix(dir)
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .replace('\\', "/"),
                d,
            )
        })
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

#[test]
fn detects_every_kind_by_content() {
    let dir = Dir::new("detect");
    let path = |name: &str| dir.0.join(name);
    build_game(&path("image.bin"), XGD3, 1 << 20, 0x1000);
    let xbe_entry = entry(40, 0x400, 0x20, "default.xbe");
    build_iso(&path("original.iso"), 0, 1 << 20, &xbe_entry, &xbe());
    iso_to_god(&path("image.bin"), &path("god")).unwrap();
    write(path("xex/Default.XEX"), &xex());
    write(
        path("xex/dlc/package"),
        &container(b"LIVE", 2, "hidden", ""),
    );
    write(path("xbe/default.xbe"), &xbe());
    write(
        path("dlc/live"),
        &container(b"LIVE", 2, "Map\u{7} Ωmega", "Game"),
    );
    write(path("dlc/pirs"), &container(b"PIRS", 0xb0000, "", "Game"));
    write(path("dlc/con"), &container(b"CON ", 1, "", ""));
    write(path("dlc/stray"), &container(b"LIVE", 0x7000, "", ""));

    let god = "god/FFED0001/00007000/1234ABCD";
    let expected = [
        ("dlc/con", Kind::Stfs, MEDIA_ID, None, Some(1)),
        ("dlc/live", Kind::Stfs, MEDIA_ID, Some("Map Ωmega"), Some(2)),
        (
            "dlc/pirs",
            Kind::Stfs,
            MEDIA_ID,
            Some("Game"),
            Some(0xb0000),
        ),
        ("dlc/stray", Kind::Stfs, MEDIA_ID, None, Some(0x7000)),
        (god, Kind::God, MEDIA_ID, None, Some(0x7000)),
        ("image.bin", Kind::Iso, MEDIA_ID, None, None),
        ("original.iso", Kind::Iso, 0, None, None),
        ("xbe", Kind::XbeFolder, 0, None, None),
        ("xex", Kind::XexFolder, MEDIA_ID, None, None),
    ];
    let found = found(&dir.0);
    let actual: Vec<_> = found
        .iter()
        .map(|(p, d)| {
            (
                p.as_str(),
                d.kind,
                d.media_id,
                d.name.as_deref(),
                d.content_type,
            )
        })
        .collect();
    assert_eq!(actual, expected);
    assert!(found.iter().all(|(_, d)| d.title_id == TITLE_ID));
}

#[test]
fn title_updates_have_metadata_version_zero() {
    let dir = Dir::new("update");
    for (name, content_type) in [("update", 0xb0000), ("dlc", 2)] {
        let mut header = container(b"LIVE", content_type, "", "Game");
        header[0x348..0x34c].fill(0);
        write(dir.0.join(name), &header);
    }
    let paths: Vec<_> = found(&dir.0).into_iter().map(|(p, _)| p).collect();
    assert_eq!(paths, ["update"]);
}

#[test]
fn executable_in_the_root_is_the_folder_itself() {
    let dir = Dir::new("root");
    write(dir.0.join("default.xex"), &xex());
    let found = detect(&dir.0).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].kind, &found[0].path), (Kind::XexFolder, &dir.0));
}

#[test]
fn bad_files_do_not_stop_detection() {
    let dir = Dir::new("bad");
    let path = |name: &str| dir.0.join(name);
    let good = container(b"LIVE", 0xd0000, "Good", "");
    write(path("z/good"), &good);
    write(path("a/empty"), b"");
    write(path("a/truncated"), &good[..0x1000]);
    write(path("a/text"), "LIVE on air ".repeat(1000).as_bytes());
    write(path("b/default.xex"), b"JUNK");
    write(path("b/child/dlc"), &good);
    let mut fields = xex();
    fields[0x14..0x18].copy_from_slice(&u32::MAX.to_be_bytes());
    write(path("c/default.xex"), &fields);
    let mut broken = xbe();
    broken[0x118..0x11c].fill(0);
    write(path("d/default.xbe"), &broken);
    let cycle = entry(33, 0x800, 0x10, "a");
    build_iso(&path("cycle.iso"), 0, 1 << 20, &cycle, &[]);

    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};
        write(path("no-permission"), &good);
        fs::set_permissions(path("no-permission"), fs::Permissions::from_mode(0o000)).unwrap();
        symlink(path("z"), path("link")).unwrap();
        symlink(path("z/good"), path("file-link")).unwrap();
        symlink(&dir.0, path("z/cycle")).unwrap();
    }
    write(path(&"n/".repeat(40)).join("deep"), &good);

    let paths: Vec<_> = found(&dir.0).into_iter().map(|(p, _)| p).collect();
    assert_eq!(paths, ["b/child/dlc", "z/good"]);
    assert!(detect(&path("missing")).is_err());
}

/* =============================================================================================
 * With real files, by hand
 * ---------------------------------------------------------------------------------------------
 * Read-only: POLARIS_DIR=<folder> cargo test -p polaris-xbox -- --ignored --nocapture
 * With an executable: POLARIS_XEX=<default.xex>, and POLARIS_ISO2GOD=<original binary> to
 * compare the output byte by byte.
 * =========================================================================================== */

#[test]
#[ignore = "needs a real folder"]
fn real_dir() {
    let dir = std::env::var("POLARIS_DIR").unwrap();
    println!("{:#?}", detect(Path::new(&dir)).unwrap());
}

#[test]
#[ignore = "needs a real XEX"]
fn real_xex() {
    let exe = fs::read(std::env::var("POLARIS_XEX").unwrap()).unwrap();
    let dir = Dir::new("real");
    let folder = dir.0.join("folder");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("default.xex"), &exe).unwrap();
    println!("{:#?}", detect(&folder).unwrap());
    for (name, root, len, size) in [
        ("xgd3", XGD3, 4 << 20, exe.len() as u32),
        ("two-parts", 0, PART_DATA + (1 << 20), PART_DATA as u32),
    ] {
        let iso = dir.0.join(format!("{name}.iso"));
        let (ours, theirs) = (dir.0.join(name), dir.0.join(format!("{name}-original")));
        build_iso(&iso, root, len, &entry(40, size, 0x20, "default.xex"), &exe);
        let header = iso_to_god(&iso, &ours).unwrap();
        println!("{name}: {}", header.strip_prefix(&ours).unwrap().display());
        println!("{:#?}", detect(&ours).unwrap());

        let extracted = dir.0.join(format!("{name}-xex"));
        iso_to_xex(&iso, &extracted).unwrap();
        let copy = fs::read(extracted.join("default.xex")).unwrap();
        assert!(copy.starts_with(&exe) && copy.len() == size as usize);
        println!("{:#?}", detect(&extracted).unwrap());

        let Ok(original) = std::env::var("POLARIS_ISO2GOD") else {
            println!("{name}: not compared with the original");
            continue;
        };
        let run = std::process::Command::new(original)
            .arg("--trim=none")
            .arg(&iso)
            .arg(&theirs)
            .status()
            .unwrap();
        assert!(run.success());
        let diff = std::process::Command::new("diff")
            .arg("-rs")
            .args([&ours, &theirs])
            .status()
            .unwrap();
        assert!(diff.success(), "{name}: output differs from the original");
    }
}
