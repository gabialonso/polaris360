/* =============================================================================================
 * Extraction
 * ---------------------------------------------------------------------------------------------
 * ZIP and 7z with 7-Zip, RAR with unar or the official 7-Zip. Always into a new folder, which
 * gets its name only once everything in it has been checked.
 * =========================================================================================== */

mod system;
mod volumes;

use std::collections::HashSet;
use std::fmt;
use std::fs::{self, Metadata};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read, Write};
use std::path::{self, Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde_json::Value;
pub use system::free_space;
use volumes::Kind;

/* =============================================================================================
 * Errors and listed entries
 * ---------------------------------------------------------------------------------------------
 * The target of a link is relative to the root of the archive, and the listing does not always
 * have it. An extraction may write a little more than the archive declares, for folders and
 * rounding.
 * =========================================================================================== */

#[derive(Debug)]
pub enum ExtractError {
    NeedsPassword,
    WrongPassword,
    Other(anyhow::Error),
}

impl fmt::Display for ExtractError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::NeedsPassword => f.write_str("the archive needs a password"),
            Self::WrongPassword => f.write_str("wrong password, or the archive is damaged"),
            Self::Other(e) => write!(f, "{e:#}"),
        }
    }
}

impl std::error::Error for ExtractError {}

impl From<anyhow::Error> for ExtractError {
    fn from(e: anyhow::Error) -> Self {
        Self::Other(e)
    }
}

const SLACK: u64 = 64 << 20;

struct Entry {
    path: String,
    size: u64,
    encrypted: bool,
    link: bool,
    target: Option<String>,
}

/* =============================================================================================
 * Extracting
 * ---------------------------------------------------------------------------------------------
 * List, check, extract to a temporary folder, check again and rename. If `stop` becomes true it
 * is cut short. Either way a failure leaves nothing behind.
 * =========================================================================================== */

pub fn is_archive(path: &Path) -> bool {
    volumes::kind(path).is_some()
}

pub fn extract(
    archive: &Path,
    dest: &Path,
    password: Option<&str>,
    stop: &AtomicBool,
) -> Result<(), ExtractError> {
    let archive = path::absolute(archive).context("invalid archive path")?;
    let dest = path::absolute(dest).context("invalid destination path")?;
    let mut kind = volumes::kind(&archive).with_context(|| {
        format!(
            "{} is not a ZIP, 7z or RAR, or is not the first part",
            archive.display()
        )
    })?;
    check_new(&dest)?;
    let parent = dest
        .parent()
        .context("the destination has no parent folder")?;

    if kind == Kind::Rar {
        volumes::check_rar(&archive)?;
        if !on_path("lsar") {
            kind = Kind::Seven;
        }
    }
    let entries = match kind {
        Kind::Rar => list_rar(&archive, password, stop)?,
        Kind::Seven => list_seven(&archive, password, stop)?,
    };
    check_entries(&entries)?;
    let encrypted = entries.iter().any(|e| e.encrypted);
    if encrypted && password.is_none() {
        return Err(ExtractError::NeedsPassword);
    }
    let declared = entries.iter().fold(0, |n: u64, e| n.saturating_add(e.size));
    check_space(declared, free_space(parent)?)?;

    let tmp = parent.join(format!(
        ".polaris-extract-{:016x}",
        RandomState::new().hash_one(0)
    ));
    fs::create_dir(&tmp).with_context(|| format!("could not create {}", tmp.display()))?;
    let result = unpack(
        kind,
        &archive,
        &tmp,
        password,
        encrypted,
        declared.saturating_add(SLACK),
        stop,
    )
    .and_then(|()| {
        system::check_tree(&tmp)?;
        check_new(&dest)?;
        fs::rename(&tmp, &dest).with_context(|| format!("could not create {}", dest.display()))?;
        Ok(())
    });
    if let Err(error) = result {
        let _ = walk(&tmp);
        fs::remove_dir_all(&tmp)
            .with_context(|| format!("{error}; also, could not delete {}", tmp.display()))?;
        return Err(error);
    }
    Ok(())
}

fn check_new(dest: &Path) -> Result<()> {
    ensure!(
        dest.symlink_metadata().is_err(),
        "{} already exists",
        dest.display()
    );
    Ok(())
}

fn check_space(needed: u64, free: u64) -> Result<()> {
    ensure!(
        needed <= free,
        "not enough space: {:.1} MB short (needs {:.1} MB, {:.1} MB free)",
        (needed - free) as f64 / 1e6,
        needed as f64 / 1e6,
        free as f64 / 1e6
    );
    Ok(())
}

/* =============================================================================================
 * Programs
 * ---------------------------------------------------------------------------------------------
 * 7-Zip is `7zz` in the official package, which reads RAR, and `7z` in Fedora, which does not.
 * On Windows it is asked for UTF-8 instead of the code page of the console. unar only takes the
 * password as an argument, visible in `ps` while it runs. A program is killed when told to stop
 * or when its folder grows past the limit.
 * =========================================================================================== */

fn on_path(program: &str) -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let program = format!("{program}{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&path).any(|dir| dir.join(&program).is_file())
}

fn seven() -> Command {
    let mut cmd = Command::new(if on_path("7zz") { "7zz" } else { "7z" });
    if cfg!(windows) {
        cmd.arg("-sccUTF-8");
    }
    cmd
}

fn unar(program: &str, password: Option<&str>) -> Command {
    let mut cmd = Command::new(program);
    cmd.arg("-nr");
    if let Some(p) = password {
        cmd.args(["-p", p]);
    }
    cmd
}

fn run(
    mut cmd: Command,
    stdin: Option<&str>,
    guard: Option<(&Path, u64)>,
    stop: &AtomicBool,
) -> Result<Output> {
    system::hide_console(&mut cmd);
    let name = cmd.get_program().to_string_lossy().into_owned();
    let mut child = cmd
        .env("LC_ALL", "C.UTF-8")
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("could not run {name}; is it installed?"))?;
    if let (Some(mut pipe), Some(text)) = (child.stdin.take(), stdin) {
        let _ = writeln!(pipe, "{text}");
    }
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let (running, ended) = mpsc::channel::<()>();
    thread::scope(|s| {
        let out = s.spawn(move || {
            let _running = running;
            read_all(out)
        });
        let err = s.spawn(|| read_all(err));
        while ended.recv_timeout(Duration::from_millis(300)) == Err(RecvTimeoutError::Timeout) {
            if stop.load(Ordering::Relaxed) {
                child.kill()?;
                child.wait()?;
                bail!("interrupted");
            }
            if let Some((dir, limit)) = guard {
                let written: u64 = walk(dir)
                    .unwrap_or_default()
                    .iter()
                    .map(|(_, m)| m.len())
                    .sum();
                if written > limit {
                    child.kill()?;
                    child.wait()?;
                    bail!("extraction aborted: it writes more than the archive declares");
                }
            }
        }
        Ok(Output {
            status: child.wait()?,
            stdout: out.join().unwrap_or_default(),
            stderr: err.join().unwrap_or_default(),
        })
    })
}

fn read_all(pipe: Option<impl Read>) -> Vec<u8> {
    let mut buf = Vec::new();
    if let Some(mut pipe) = pipe {
        let _ = pipe.read_to_end(&mut buf);
    }
    buf
}

/* =============================================================================================
 * 7-Zip
 * ---------------------------------------------------------------------------------------------
 * In a listing the first match of each field counts: the comment comes later and can fake
 * others. Lines end in `\r\n` on Windows. Exit code 1 is only a warning, and for RAR both kinds
 * of link are listed, one of them empty.
 * =========================================================================================== */

fn list_seven(
    archive: &Path,
    password: Option<&str>,
    stop: &AtomicBool,
) -> Result<Vec<Entry>, ExtractError> {
    let mut cmd = seven();
    cmd.args(["l", "-slt", "-spd", "--"]).arg(archive);
    let out = run(cmd, password, None, stop)?;
    seven_status(archive, &out, password)?;
    let listing = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    Ok(parse_seven(&listing))
}

fn parse_seven(listing: &str) -> Vec<Entry> {
    let Some((_, listing)) = listing.split_once("\n----------\n") else {
        return Vec::new();
    };
    listing
        .split("\n\n")
        .filter_map(|block| {
            let field = |name: &str| {
                block
                    .lines()
                    .find_map(|l| l.strip_prefix(name)?.strip_prefix(" = "))
            };
            let link = |name| field(name).filter(|t| !t.is_empty());
            let target = link("Symbolic Link").or(link("Hard Link"));
            let path = field("Path")?;
            let mode = field("Attributes").and_then(|a| a.split(' ').next_back());
            Some(Entry {
                path: path.into(),
                size: field("Size").and_then(|s| s.parse().ok()).unwrap_or(0),
                encrypted: field("Encrypted") == Some("+"),
                link: target.is_some() || mode.is_some_and(|m| m.starts_with('l')),
                target: target.map(|t| match link("Hard Link") {
                    Some(h) => h.into(),
                    None => beside(path, t),
                }),
            })
        })
        .collect()
}

fn beside(link: &str, target: &str) -> String {
    let separators: &[char] = if cfg!(windows) { &['/', '\\'] } else { &['/'] };
    match link.rsplit_once(separators) {
        Some((dir, _)) if !target.starts_with('/') => format!("{dir}/{target}"),
        _ => target.into(),
    }
}

fn seven_status(archive: &Path, out: &Output, password: Option<&str>) -> Result<(), ExtractError> {
    if matches!(out.status.code(), Some(0 | 1)) {
        return Ok(());
    }
    let text = text(out);
    if password.is_none() && text.lines().any(|l| l.starts_with("Enter password")) {
        return Err(ExtractError::NeedsPassword);
    }
    if text.contains("Wrong password") {
        return Err(ExtractError::WrongPassword);
    }
    let missing = match volumes::last(archive).1 {
        Some(next) if text.contains("Unexpected end of archive") => {
            format!(" or a part is missing ({})", volumes::name(&next))
        }
        _ => String::new(),
    };
    Err(damaged(archive, &missing, &String::from_utf8_lossy(&out.stderr)).into())
}

fn damaged(archive: &Path, missing: &str, detail: &str) -> anyhow::Error {
    let detail: Vec<_> = detail.split_whitespace().take(40).collect();
    anyhow!(
        "{} is damaged or incomplete{missing}: {}",
        volumes::name(archive),
        detail.join(" ")
    )
}

fn text(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
}

/* =============================================================================================
 * unar and unpacking
 * ---------------------------------------------------------------------------------------------
 * Error 15 of unar is a wrong password. RAR4 has no password check, so there it only shows up
 * as a bad checksum.
 * =========================================================================================== */

fn list_rar(
    archive: &Path,
    password: Option<&str>,
    stop: &AtomicBool,
) -> Result<Vec<Entry>, ExtractError> {
    let mut cmd = unar("lsar", password);
    cmd.args(["-ja", "--"]).arg(archive);
    let out = run(cmd, None, None, stop)?;
    if password.is_none() && text(&out).contains("This archive requires a password") {
        return Err(ExtractError::NeedsPassword);
    }
    let json: Value = serde_json::from_slice(&out.stdout)
        .map_err(|_| damaged(archive, "", "lsar could not list it"))?;
    match json["lsarError"].as_u64() {
        Some(15) => return Err(ExtractError::WrongPassword),
        Some(n) => return Err(damaged(archive, "", &format!("lsar error {n}")).into()),
        None if !out.status.success() => {
            return Err(damaged(archive, "", "lsar could not list it").into());
        }
        None => {}
    }
    let entries = json["lsarContents"].as_array().into_iter().flatten();
    Ok(entries
        .map(|e| {
            let path = e["XADFileName"].as_str().unwrap_or_default().to_string();
            let hard = e["XADIsHardLink"].as_u64() == Some(1);
            Entry {
                size: e["XADFileSize"].as_u64().unwrap_or(0),
                encrypted: e["XADIsEncrypted"].as_u64() == Some(1),
                link: hard || e["XADIsLink"].as_u64() == Some(1),
                target: e["XADLinkDestination"]
                    .as_str()
                    .map(|t| if hard { t.into() } else { beside(&path, t) }),
                path,
            }
        })
        .collect())
}

fn unpack(
    kind: Kind,
    archive: &Path,
    dir: &Path,
    password: Option<&str>,
    encrypted: bool,
    limit: u64,
    stop: &AtomicBool,
) -> Result<(), ExtractError> {
    if kind == Kind::Seven {
        let mut cmd = seven();
        let mut output = std::ffi::OsString::from("-o");
        output.push(dir);
        cmd.args(["x", "-y", "-bd", "-spd"])
            .arg(output)
            .arg("--")
            .arg(archive);
        let out = run(cmd, password, Some((dir, limit)), stop)?;
        return seven_status(archive, &out, password);
    }
    let mut cmd = unar("unar", password);
    cmd.args(["-D", "-f", "-o"]).arg(dir).arg("--").arg(archive);
    let out = run(cmd, None, Some((dir, limit)), stop)?;
    if out.status.success() {
        return Ok(());
    }
    let text = text(&out);
    let wrong = ["wrong password", "Wrong checksum", "Error on decrunching"];
    if encrypted && wrong.iter().any(|w| text.contains(w)) {
        return Err(ExtractError::WrongPassword);
    }
    let failed: Vec<_> = text.lines().filter(|l| l.contains("ailed")).collect();
    Err(damaged(archive, "", &failed.join(" ")).into())
}

/* =============================================================================================
 * Safety of the entries
 * ---------------------------------------------------------------------------------------------
 * Nothing may be written outside the new folder: no absolute paths, no `..`, no links that lead
 * out and nothing written through a link. `\` counts as a separator because RAR and some ZIPs
 * use it, and names are compared in lowercase. Windows also refuses every link and the names it
 * takes for devices, streams or another name.
 * =========================================================================================== */

fn parts(path: &str) -> impl Iterator<Item = &str> {
    path.split(['/', '\\'])
        .filter(|p| !p.is_empty() && *p != ".")
}

pub fn reserved_on_windows(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let stem = stem.to_ascii_uppercase();
    let numbered = ["COM", "LPT"].iter().any(|device| {
        let number = stem.strip_prefix(device).unwrap_or_default();
        matches!(number, "\u{b9}" | "\u{b2}" | "\u{b3}")
            || matches!(number.as_bytes(), [b'0'..=b'9'])
    });
    numbered
        || matches!(&*stem, "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || name.contains(':')
        || name.ends_with(['.', ' '])
}

fn is_absolute(path: &str) -> bool {
    path.starts_with(['/', '\\'])
}

fn check_entries(entries: &[Entry]) -> Result<()> {
    ensure!(!entries.is_empty(), "the archive is empty or damaged");
    let clean = |p: &str| parts(p).collect::<Vec<_>>().join("/").to_lowercase();
    let links: HashSet<_> = entries
        .iter()
        .filter(|e| e.link)
        .map(|e| clean(&e.path))
        .collect();
    let mut seen = HashSet::new();
    for e in entries {
        ensure!(
            !is_absolute(&e.path) && parts(&e.path).all(|p| p != ".."),
            "unsafe path in the archive: {:?}",
            e.path
        );
        if cfg!(windows) {
            ensure!(
                !parts(&e.path).any(reserved_on_windows),
                "name not allowed on Windows in the archive: {:?}",
                e.path
            );
            ensure!(
                !e.link,
                "the archive has a link, which is not supported on Windows: {:?}",
                e.path
            );
        }
        if let Some(target) = &e.target {
            let mut depth = 0;
            let inside = parts(target).all(|p| {
                depth += if p == ".." { -1 } else { 1 };
                depth >= 0
            });
            ensure!(
                inside && !is_absolute(target),
                "unsafe link in the archive: {:?} -> {target:?}",
                e.path
            );
        }
        let path = clean(&e.path);
        let through = path
            .match_indices('/')
            .any(|(i, _)| links.contains(&path[..i]));
        ensure!(
            !through && (seen.insert(path.clone()) || !links.contains(&path)),
            "the archive writes through a link: {:?}",
            e.path
        );
    }
    Ok(())
}

/* =============================================================================================
 * Extracted files
 * ---------------------------------------------------------------------------------------------
 * Listed without following links. Folders that came without permissions are made accessible to
 * their owner.
 * =========================================================================================== */

fn walk(root: &Path) -> io::Result<Vec<(PathBuf, Metadata)>> {
    let mut found = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let meta = entry.metadata()?;
            if meta.is_dir() {
                system::open_up(&entry.path(), &meta)?;
                dirs.push(entry.path());
            }
            found.push((entry.path(), meta));
        }
    }
    Ok(found)
}

/* =============================================================================================
 * Tests
 * ---------------------------------------------------------------------------------------------
 * A program that writes a few bytes and then waits for a minute stands for a long extraction.
 * =========================================================================================== */

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn entry(path: &str, link: bool, target: Option<&str>) -> Entry {
        Entry {
            path: path.into(),
            size: 0,
            encrypted: false,
            link,
            target: target.map(Into::into),
        }
    }

    #[test]
    fn unsafe_listing() {
        let ok = |list: &[Entry]| check_entries(list).is_ok();
        assert!(ok(&[
            entry("a/b", false, None),
            entry("l", cfg!(unix), Some("a/b"))
        ]));
        assert!(ok(&[entry("a..b/..c", false, None)]));
        assert!(!ok(&[entry("a/../../b", false, None)]));
        assert!(!ok(&[entry("..\\b", false, None)]));
        assert!(!ok(&[entry("/b", false, None)]));
        assert!(!ok(&[entry("l", true, Some("a/../../b"))]));
        assert!(!ok(&[entry("l", true, Some("/etc"))]));
        assert!(!ok(&[entry("l", true, None), entry("L/x", false, None)]));
        assert!(!ok(&[entry("l", true, None), entry("./l", false, None)]));
        assert_eq!(beside("d/l", "../x"), "d/../x");
    }

    #[test]
    fn space() {
        assert!(check_space(10, 10).is_ok());
        let e = check_space(3_500_000, 1_000_000).unwrap_err().to_string();
        assert!(e.contains("2.5 MB short"), "{e}");
    }

    #[test]
    fn aborts_when_writing_too_much() {
        let dir = std::env::temp_dir().join(format!("polaris-bomb-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let start = Instant::now();
        let going = AtomicBool::new(false);
        let result = run(slow_writer(&dir.join("a")), None, Some((&dir, 3)), &going);
        fs::remove_dir_all(&dir).unwrap();
        assert!(result.unwrap_err().to_string().contains("declares"));
        assert!(start.elapsed() < Duration::from_secs(20));
    }

    fn slow_writer(file: &Path) -> Command {
        let mut cmd;
        if cfg!(windows) {
            cmd = Command::new("powershell");
            let script = "Set-Content $env:TARGET 123456; Start-Sleep 60";
            cmd.args(["-NoProfile", "-Command", script]);
        } else {
            cmd = Command::new("sh");
            cmd.args(["-c", "echo 123456 > \"$TARGET\"; exec sleep 60"]);
        }
        cmd.env("TARGET", file);
        cmd
    }

    #[test]
    fn stops_when_told_to() {
        let file = std::env::temp_dir().join(format!("polaris-stop-{}", std::process::id()));
        let stop = AtomicBool::new(false);
        let start = Instant::now();
        let result = thread::scope(|s| {
            let work = s.spawn(|| run(slow_writer(&file), None, None, &stop));
            while !file.exists() && start.elapsed() < Duration::from_secs(20) {
                thread::sleep(Duration::from_millis(20));
            }
            stop.store(true, Ordering::Relaxed);
            work.join().unwrap()
        });
        assert!(result.unwrap_err().to_string().contains("interrupted"));
        assert!(start.elapsed() < Duration::from_secs(30));
        fs::remove_file(&file).unwrap();
    }

    #[test]
    fn names_windows_does_not_accept() {
        for name in [
            "CON", "nul.txt", "Com1", "lpt9.iso", "aux .x", "a:b", "C:", "a.", "a ", "com¹",
        ] {
            assert!(reserved_on_windows(name), "{name:?}");
        }
        for name in ["console", "COM", "com10", "a.con", "nulo", ".a", "Ñ 1.iso"] {
            assert!(!reserved_on_windows(name), "{name:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn odd_tree() {
        use system::check_tree;
        let base = std::env::temp_dir().join(format!("polaris-tree-{}", std::process::id()));
        let root = base.join("r");
        fs::create_dir_all(&root).unwrap();
        fs::write(base.join("secret"), "x").unwrap();
        fs::write(root.join("a"), "x").unwrap();
        fs::hard_link(root.join("a"), root.join("b")).unwrap();
        let inner = check_tree(&root);
        fs::hard_link(base.join("secret"), root.join("c")).unwrap();
        let hard = check_tree(&root);
        fs::remove_file(root.join("c")).unwrap();
        std::os::unix::fs::symlink("../secret", root.join("s")).unwrap();
        let sym = check_tree(&root);
        fs::remove_file(root.join("s")).unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(root.join("k")).unwrap();
        let special = check_tree(&root);
        fs::remove_dir_all(&base).unwrap();
        assert!(inner.is_ok());
        assert!(hard.is_err() && sym.is_err() && special.is_err());
    }
}
