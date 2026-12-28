/* =============================================================================================
 * Extraction, with the real programs
 * ---------------------------------------------------------------------------------------------
 * `fixtures.py` builds the archives that no program would create.
 * =========================================================================================== */

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use polaris_extract::{ExtractError, is_archive};

fn extract(archive: &Path, dest: &Path, password: Option<&str>) -> Result<(), ExtractError> {
    polaris_extract::extract(archive, dest, password, &AtomicBool::new(false))
}

/* =============================================================================================
 * Test folder
 * ---------------------------------------------------------------------------------------------
 * Deletes itself. A failed extraction must leave no destination, no temporary folder and
 * nothing written outside.
 * =========================================================================================== */

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("extract-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("in")).unwrap();
        Self(dir)
    }

    fn fixture(case: &str) -> Self {
        let dir = Self::new(case);
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures.py");
        ok(Command::new("python3")
            .arg("-I")
            .arg(script)
            .arg(case)
            .arg(dir.input("")));
        dir
    }

    fn seven(test: &str, archive: &str, options: &[&str]) -> Self {
        let dir = Self::new(test);
        fs::create_dir(dir.0.join("src")).unwrap();
        fs::write(dir.0.join("src/a.bin"), noise()).unwrap();
        fs::write(dir.0.join("src/ü.txt"), "hello").unwrap();
        ok(Command::new("7z")
            .args(["a", "-bso0"])
            .args(options)
            .arg("--")
            .arg(dir.input(archive))
            .arg(dir.0.join("src")));
        dir
    }

    fn input(&self, name: &str) -> PathBuf {
        self.0.join("in").join(name)
    }

    fn extract(&self, name: &str, password: Option<&str>) -> Result<PathBuf, ExtractError> {
        let dest = self.0.join("out");
        extract(&self.input(name), &dest, password).map(|()| dest)
    }

    fn fails(&self, name: &str, password: Option<&str>) -> ExtractError {
        let list = || {
            let mut names: Vec<_> = fs::read_dir(&self.0)
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect();
            names.sort();
            names
        };
        let before = list();
        let error = self.extract(name, password).unwrap_err();
        assert_eq!(list(), before);
        assert!(!Path::new("/tmp/polaris-outside.txt").exists());
        error
    }

    fn fails_with(&self, name: &str, password: Option<&str>, text: &str) {
        let error = self.fails(name, password);
        assert!(matches!(error, ExtractError::Other(_)), "{error}");
        assert!(error.to_string().contains(text), "{error}");
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn ok(cmd: &mut Command) {
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{cmd:?}\n{out:?}");
}

fn noise() -> Vec<u8> {
    let mut x = 1u32;
    (0..300_000)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        })
        .collect()
}

fn check_seven(out: &Path) {
    assert_eq!(fs::read(out.join("src/a.bin")).unwrap(), noise());
    assert_eq!(fs::read(out.join("src/ü.txt")).unwrap(), b"hello");
}

fn rar_data() -> Vec<u8> {
    (0..=255).cycle().take(256 * 400).collect()
}

/* =============================================================================================
 * ZIP and 7z
 * ---------------------------------------------------------------------------------------------
 * 7-Zip does not create ZIPs with non-ASCII passwords, and Windows does not allow `*` in a
 * name.
 * =========================================================================================== */

#[test]
fn zip_and_7z() {
    for name in ["-a b.zip", "-a b.7z"] {
        let dir = Dir::seven(&format!("simple{}", name.len()), name, &[]);
        assert!(is_archive(&dir.input(name)));
        check_seven(&dir.extract(name, None).unwrap());
        extract(&dir.input(name), &dir.0.join("other"), Some("x")).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn wildcard_name() {
    let dir = Dir::seven("wildcard", "x.7z", &[]);
    fs::copy(dir.input("x.7z"), dir.input("*.7z")).unwrap();
    fs::write(dir.input("broken.7z"), "no").unwrap();
    check_seven(&dir.extract("*.7z", None).unwrap());
}

#[test]
fn multipart() {
    for ext in ["7z", "zip"] {
        let dir = Dir::seven(&format!("parts-{ext}"), &format!("a.{ext}"), &["-v100k"]);
        let part = |n| format!("a.{ext}.00{n}");
        assert!(is_archive(&dir.input(&part(1))));
        assert!(!is_archive(&dir.input(&part(2))));
        check_seven(&dir.extract(&part(1), None).unwrap());
        fs::remove_dir_all(dir.0.join("out")).unwrap();
        for missing in [3, 2] {
            fs::remove_file(dir.input(&part(missing))).unwrap();
            dir.fails_with(
                &part(1),
                None,
                &format!("a part is missing ({}", part(missing)),
            );
        }
    }
}

#[test]
fn with_password() {
    let cases: [(&str, &str, &[&str]); 4] = [
        ("a.zip", "-a password", &["-p-a password"]),
        ("aes.zip", "-a password", &["-p-a password", "-mem=AES256"]),
        ("a.7z", "ü password", &["-pü password"]),
        ("hidden.7z", "ü password", &["-pü password", "-mhe=on"]),
    ];
    for (name, password, options) in cases {
        let dir = Dir::seven(&format!("password-{name}"), name, options);
        assert!(matches!(dir.fails(name, None), ExtractError::NeedsPassword));
        let wrong = dir.fails(name, Some("wrong"));
        assert!(matches!(wrong, ExtractError::WrongPassword), "{wrong}");
        check_seven(&dir.extract(name, Some(password)).unwrap());
    }
}

#[test]
fn damaged() {
    for name in ["a.zip", "a.7z"] {
        let dir = Dir::seven(&format!("broken-{name}"), name, &[]);
        let mut raw = fs::read(dir.input(name)).unwrap();
        raw[150_000] ^= 0xff;
        fs::write(dir.input(name), &raw).unwrap();
        dir.fails_with(name, None, "damaged");
        fs::write(dir.input(name), &raw[..150_000]).unwrap();
        dir.fails_with(name, None, "damaged");
    }
}

#[test]
fn existing_destination() {
    let dir = Dir::seven("exists", "a.zip", &[]);
    fs::create_dir(dir.0.join("out")).unwrap();
    dir.fails_with("a.zip", None, "already exists");
    fs::remove_dir(dir.0.join("out")).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("nothing", dir.0.join("out")).unwrap();
        dir.fails_with("a.zip", None, "already exists");
    }
}

#[test]
fn not_an_archive() {
    let dir = Dir::new("other");
    fs::write(dir.input("a.zip"), "hello").unwrap();
    fs::write(dir.input("a.txt"), "PK\x03\x04").unwrap();
    assert!(!is_archive(&dir.input("a.zip")));
    assert!(!is_archive(&dir.input("a.txt")));
    assert!(!is_archive(&dir.input("missing.zip")));
    dir.fails_with("a.zip", None, "is not a ZIP");
}

/* =============================================================================================
 * Malicious and odd ZIPs
 * ---------------------------------------------------------------------------------------------
 * Windows refuses every link, also the ones that stay inside, before looking at where it leads:
 * there the error only has to be about a link.
 * =========================================================================================== */

fn reason(text: &str) -> &str {
    if cfg!(windows) && text.contains("link") {
        "link"
    } else {
        text
    }
}

#[test]
fn malicious_zip() {
    for (case, text) in [
        ("zip-dotdot", "unsafe path"),
        ("zip-backslash", "unsafe path"),
        ("zip-abs", "unsafe path"),
        ("zip-link", "Dangerous link path"),
        ("zip-through", "through a link"),
        ("zip-twice", "through a link"),
        ("zip-bomb", "damaged"),
    ] {
        Dir::fixture(case).fails_with("a.zip", None, reason(text));
    }
}

#[cfg(unix)]
#[test]
fn inner_link() {
    let out = Dir::fixture("zip-inner-link");
    let dest = out.extract("a.zip", None).unwrap();
    assert_eq!(fs::read(dest.join("l")).unwrap(), b"hello");
}

#[cfg(unix)]
#[test]
fn folder_without_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Dir::fixture("zip-closed");
    let dest = dir.extract("a.zip", None).unwrap();
    assert_eq!(fs::read(dest.join("d/a.txt")).unwrap(), b"hello");
    let mode = fs::metadata(dest.join("d")).unwrap().permissions().mode();
    assert_eq!(mode & 0o700, 0o700);
}

#[test]
fn rar() {
    for (case, file) in [("rar5", "d/ü.bin"), ("rar4", "d/a.bin")] {
        let dir = Dir::fixture(case);
        assert!(is_archive(&dir.input("a.rar")));
        let out = dir.extract("a.rar", None).unwrap();
        assert_eq!(fs::read(out.join(file)).unwrap(), rar_data());
    }
    let out = Dir::fixture("rar-nested");
    assert!(
        out.extract("a.rar", None)
            .unwrap()
            .join("inner.rar")
            .is_file()
    );
}

#[test]
fn rar_parts() {
    for (case, first, second) in [
        ("rar5-parts", "a.part1.rar", "a.part2.rar"),
        ("rar4-parts", "a.rar", "a.r00"),
    ] {
        let dir = Dir::fixture(case);
        assert!(is_archive(&dir.input(first)));
        assert!(!is_archive(&dir.input(second)));
        let out = dir.extract(first, None).unwrap();
        assert_eq!(fs::read(out.join("a.bin")).unwrap(), rar_data());
        fs::remove_dir_all(out).unwrap();
        fs::remove_file(dir.input(second)).unwrap();
        dir.fails_with(first, None, &format!("missing part: {second}"));
    }
}

#[test]
fn rar_with_password() {
    for case in ["rar-crypt", "rar-hidden"] {
        let dir = Dir::fixture(case);
        assert!(matches!(
            dir.fails("a.rar", None),
            ExtractError::NeedsPassword
        ));
        let wrong = dir.fails("a.rar", Some("wrong"));
        assert!(matches!(wrong, ExtractError::WrongPassword), "{wrong}");
        let out = dir.extract("a.rar", Some("-password")).unwrap();
        assert_eq!(fs::read(out.join("a.bin")).unwrap(), rar_data());
    }
}

#[test]
fn bad_rar() {
    for (case, text) in [
        ("rar-crc", "damaged"),
        ("rar-cut", "damaged"),
        ("rar-garbage", "damaged"),
        ("rar-dotdot", "unsafe path"),
        ("rar-abs", "unsafe path"),
        ("rar-link", "unsafe link"),
        ("rar-hard", "unsafe link"),
        ("rar4-link", "link"),
        ("rar-through", "link"),
        ("rar-lying", ""),
    ] {
        Dir::fixture(case).fails_with("a.rar", None, reason(text));
    }
}
