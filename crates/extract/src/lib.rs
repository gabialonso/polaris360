//! Extracts ZIP and 7z with 7-Zip and RAR with unar or the official 7-Zip, always into a new folder.

mod volumes;

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs::{self, Metadata};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{self, Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail, ensure};
use nix::sys::statvfs::statvfs;
use serde_json::Value;
use volumes::Kind;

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

/// How far past the declared size we allow before aborting: folders and rounding.
const SLACK: u64 = 64 << 20;

struct Entry {
    path: String,
    size: u64,
    encrypted: bool,
    link: bool,
    /// Link target, relative to the archive root. The listing does not always have it.
    target: Option<String>,
}

pub fn is_archive(path: &Path) -> bool {
    volumes::kind(path).is_some()
}

pub fn extract(archive: &Path, dest: &Path, password: Option<&str>) -> Result<(), ExtractError> {
    // An absolute path is never mistaken for an option.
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
        Kind::Rar => list_rar(&archive, password)?,
        Kind::Seven => list_seven(&archive, password)?,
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
    )
    .and_then(|()| {
        check_tree(&tmp)?;
        check_new(&dest)?;
        fs::rename(&tmp, &dest).with_context(|| format!("could not create {}", dest.display()))?;
        Ok(())
    });
    if let Err(error) = result {
        // walk restores write permission on folders that came without it.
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

/// Bytes free where `dir` is.
pub fn free_space(dir: &Path) -> Result<u64> {
    let stat = statvfs(dir)
        .with_context(|| format!("could not read the free space in {}", dir.display()))?;
    Ok(stat.blocks_available() * stat.fragment_size())
}

fn on_path(program: &str) -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).any(|dir| dir.join(program).is_file())
}

/// 7-Zip is `7zz` in the official package, which reads RAR, and `7z` on Fedora, which does not.
fn seven() -> Command {
    Command::new(if on_path("7zz") { "7zz" } else { "7z" })
}

/// unar only takes the password as an argument: it shows in `ps` while running.
fn unar(program: &str, password: Option<&str>) -> Command {
    let mut cmd = Command::new(program);
    cmd.arg("-nr");
    if let Some(p) = password {
        cmd.args(["-p", p]);
    }
    cmd
}

/// With `guard`, kills the process if the folder grows past that size.
fn run(mut cmd: Command, stdin: Option<&str>, guard: Option<(&Path, u64)>) -> Result<Output> {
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
        // If no password was needed, the program may exit before reading it.
        let _ = writeln!(pipe, "{text}");
    }
    let (out, err) = (child.stdout.take(), child.stderr.take());
    // Closed when the program ends its output, that is, when it exits.
    let (running, ended) = mpsc::channel::<()>();
    thread::scope(|s| {
        let out = s.spawn(move || {
            let _running = running;
            read_all(out)
        });
        let err = s.spawn(|| read_all(err));
        while ended.recv_timeout(Duration::from_millis(300)) == Err(RecvTimeoutError::Timeout) {
            if let Some((dir, limit)) = guard {
                // Files can vanish during extraction: the next pass tries again.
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

fn list_seven(archive: &Path, password: Option<&str>) -> Result<Vec<Entry>, ExtractError> {
    let mut cmd = seven();
    cmd.args(["l", "-slt", "-spd", "--"]).arg(archive);
    let out = run(cmd, password, None)?;
    seven_status(archive, &out, password)?;
    Ok(parse_seven(&String::from_utf8_lossy(&out.stdout)))
}

fn parse_seven(listing: &str) -> Vec<Entry> {
    let Some((_, listing)) = listing.split_once("\n----------\n") else {
        return Vec::new();
    };
    listing
        .split("\n\n")
        .filter_map(|block| {
            // First match of each field: the comment comes later and can fake others.
            let field = |name: &str| {
                block
                    .lines()
                    .find_map(|l| l.strip_prefix(name)?.strip_prefix(" = "))
            };
            // For RAR both are listed, one of them empty.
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

/// `target` relative to the root, for a symlink located at `link`.
fn beside(link: &str, target: &str) -> String {
    match link.rsplit_once('/') {
        Some((dir, _)) if !target.starts_with('/') => format!("{dir}/{target}"),
        _ => target.into(),
    }
}

fn seven_status(archive: &Path, out: &Output, password: Option<&str>) -> Result<(), ExtractError> {
    // 1 is only a warning, such as extra data at the end.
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

fn list_rar(archive: &Path, password: Option<&str>) -> Result<Vec<Entry>, ExtractError> {
    let mut cmd = unar("lsar", password);
    cmd.args(["-ja", "--"]).arg(archive);
    let out = run(cmd, None, None)?;
    if password.is_none() && text(&out).contains("This archive requires a password") {
        return Err(ExtractError::NeedsPassword);
    }
    let json: Value = serde_json::from_slice(&out.stdout)
        .map_err(|_| damaged(archive, "", "lsar could not list it"))?;
    match json["lsarError"].as_u64() {
        // XADPasswordError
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
) -> Result<(), ExtractError> {
    if kind == Kind::Seven {
        let mut cmd = seven();
        let mut output = std::ffi::OsString::from("-o");
        output.push(dir);
        cmd.args(["x", "-y", "-bd", "-spd"])
            .arg(output)
            .arg("--")
            .arg(archive);
        let out = run(cmd, password, Some((dir, limit)))?;
        return seven_status(archive, &out, password);
    }
    let mut cmd = unar("unar", password);
    cmd.args(["-D", "-f", "-o"]).arg(dir).arg("--").arg(archive);
    let out = run(cmd, None, Some((dir, limit)))?;
    if out.status.success() {
        return Ok(());
    }
    let text = text(&out);
    // RAR4 has no password check: a wrong one only shows up as a bad checksum.
    let wrong = ["wrong password", "Wrong checksum", "Error on decrunching"];
    if encrypted && wrong.iter().any(|w| text.contains(w)) {
        return Err(ExtractError::WrongPassword);
    }
    let failed: Vec<_> = text.lines().filter(|l| l.contains("ailed")).collect();
    Err(damaged(archive, "", &failed.join(" ")).into())
}

/// Path components; `\` counts as a separator because RAR and some ZIPs use it.
fn parts(path: &str) -> impl Iterator<Item = &str> {
    path.split(['/', '\\'])
        .filter(|p| !p.is_empty() && *p != ".")
}

fn is_absolute(path: &str) -> bool {
    path.starts_with(['/', '\\'])
}

fn check_entries(entries: &[Entry]) -> Result<()> {
    ensure!(!entries.is_empty(), "the archive is empty or damaged");
    // Lowercase, in case the disk is case-insensitive.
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

/// Everything under `root`, without following links. Makes folders accessible to their owner.
fn walk(root: &Path) -> io::Result<Vec<(PathBuf, Metadata)>> {
    let mut found = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let meta = entry.metadata()?;
            if meta.is_dir() {
                let mode = meta.permissions().mode();
                if mode & 0o700 != 0o700 {
                    fs::set_permissions(entry.path(), PermissionsExt::from_mode(mode | 0o700))?;
                }
                dirs.push(entry.path());
            }
            found.push((entry.path(), meta));
        }
    }
    Ok(found)
}

fn check_tree(root: &Path) -> Result<()> {
    let real = root.canonicalize()?;
    let mut hard: HashMap<_, (u64, PathBuf)> = HashMap::new();
    for (path, meta) in walk(root).context("could not check the extracted files")? {
        let shown = path.strip_prefix(root).unwrap_or(&path).display();
        if meta.is_symlink() {
            let inside = !fs::read_link(&path)?.is_absolute()
                && path.canonicalize().is_ok_and(|p| p.starts_with(&real));
            ensure!(inside, "unsafe or broken link in the archive: {shown}");
        } else if meta.is_file() {
            if meta.nlink() > 1 {
                hard.entry((meta.dev(), meta.ino()))
                    .or_insert((meta.nlink(), path))
                    .0 -= 1;
            }
        } else {
            ensure!(
                meta.is_dir(),
                "the archive contains something that is not a file or folder: {shown}"
            );
        }
    }
    if let Some((_, path)) = hard.values().find(|(left, _)| *left > 0) {
        bail!("hard link to outside the folder: {}", path.display());
    }
    Ok(())
}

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
            entry("l", true, Some("a/b"))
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
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "echo 123456 > \"$0/a\"; exec sleep 30"])
            .arg(&dir);
        let start = Instant::now();
        let result = run(cmd, None, Some((&dir, 3)));
        fs::remove_dir_all(&dir).unwrap();
        assert!(result.unwrap_err().to_string().contains("declares"));
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn odd_tree() {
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
