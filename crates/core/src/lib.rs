use std::{
    collections::{BTreeMap, HashMap, HashSet},
    env, fs, mem,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use polaris_download::{Aria2, State, Status};
use polaris_resolvers::RemoteFile;
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};

mod copy;
mod groups;
pub use copy::{cover_destination, destinations, is_on};
pub use groups::{Game, Group, detect};
pub use polaris_extract::{ExtractError, extract, free_space};

/// Simultaneous downloads unless the `downloads` setting says otherwise.
const DOWNLOADS: usize = 2;
const TICK: Duration = Duration::from_millis(500);
/// Failed status requests in a row before giving up on a live aria2.
const MAX_SILENCE: u32 = 5;
/// Waits, in ticks, between attempts while there is no connection: 5 s to 1 min.
const PAUSES: [u32; 5] = [10, 30, 60, 120, 120];
const SCHEMA_VERSION: i64 = 3;
const CHANGED: &str = "the file changed on the server";
const COLUMNS: &str = "id, link, name, size, sha256, sha1, version, dir, state, message";
/// The fragment holds a link pasted by hand: it does not tell files apart.
const LINK_KEY: &str = "substr(link, 1, instr(link || '#', '#') - 1)";

/// A file in the queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub id: i64,
    pub link: String,
    pub name: String,
    pub size: Option<u64>,
    pub sha256: Option<String>,
    pub sha1: Option<String>,
    /// ETag or Last-Modified of the version being downloaded.
    pub version: Option<String>,
    pub dir: PathBuf,
    /// pending, downloading, done or error.
    pub state: String,
    pub message: Option<String>,
}

impl File {
    fn from_row(row: &Row) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            link: row.get(1)?,
            name: row.get(2)?,
            size: row.get(3)?,
            sha256: row.get(4)?,
            sha1: row.get(5)?,
            version: row.get(6)?,
            dir: row.get::<_, String>(7)?.into(),
            state: row.get(8)?,
            message: row.get(9)?,
        })
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join(&self.name)
    }

    /// The file and its `.aria2`, if they exist.
    fn on_disk(&self) -> Vec<PathBuf> {
        [self.path(), self.dir.join(format!("{}.aria2", self.name))]
            .into_iter()
            .filter(|path| path.exists())
            .collect()
    }

    /// There is a file without its `.aria2`: aria2 neither resumes nor overwrites it.
    fn without_control(&self) -> bool {
        self.on_disk() == [self.path()]
    }

    fn hash(&self) -> Option<&str> {
        self.sha256.as_deref().or(self.sha1.as_deref())
    }

    /// Bytes it will still take up on disk.
    fn missing(&self) -> u64 {
        let on_disk = fs::metadata(self.path()).map_or(0, |meta| allocated(&meta));
        self.size.unwrap_or(0).saturating_sub(on_disk)
    }

    /// The link's host; the whole link if it has none.
    fn host(&self) -> &str {
        self.link.split('/').nth(2).unwrap_or(&self.link)
    }

    /// Takes the details the server gives now. With a partial file on disk they must match the
    /// ones it was started with: resuming would mix two versions.
    // A server that gives neither a hash nor a version can still change the file unnoticed.
    fn update(&mut self, remote: RemoteFile) -> Result<()> {
        if self.on_disk().is_empty() {
            self.size = remote.size;
            self.sha256 = remote.sha256;
            self.sha1 = remote.sha1;
            self.version = remote.version;
            return Ok(());
        }
        fn same<T: PartialEq>(old: &mut Option<T>, new: Option<T>) -> bool {
            let same = old.is_none() || new.is_none() || *old == new;
            *old = old.take().or(new);
            same
        }
        ensure!(
            same(&mut self.size, remote.size)
                & same(&mut self.sha256, remote.sha256)
                & same(&mut self.sha1, remote.sha1)
                & same(&mut self.version, remote.version),
            "{CHANGED} since the download started"
        );
        Ok(())
    }
}

pub struct Active {
    pub file: File,
    pub status: Status,
    gid: String,
    retried: bool,
}

pub enum Event<'a> {
    Started(&'a File),
    Progress(&'a [Active]),
    Done(&'a File),
    Failed(&'a File, &'a str),
    /// No connection: the reason and how long until the next attempt.
    Offline(&'a str, Duration),
    /// A group started a step or finished.
    Group(&'a Group),
    /// A temporary folder left by an extraction that was killed.
    Leftover(&'a Path),
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Added {
    pub new: usize,
    /// Failed, or deleted from disk: they are downloaded again.
    pub requeued: usize,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub done: usize,
    pub failed: usize,
    pub interrupted: bool,
    /// Stopped for lack of connection: the rest is still pending.
    pub offline: bool,
    /// Groups extracted and examined.
    pub ready: usize,
    pub groups_failed: usize,
    pub locked: usize,
}

impl Summary {
    fn count(&mut self, group: &Group) {
        match group.state.as_str() {
            "done" => self.ready += 1,
            "error" => self.groups_failed += 1,
            "password needed" => self.locked += 1,
            _ => {}
        }
    }
}

/// Sets the flag even if the thread panics: the other one waits for it.
struct SetOnDrop<'a>(&'a AtomicBool);

impl Drop for SetOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// Marks an error as a connection problem.
#[derive(Debug)]
struct Offline;

impl std::fmt::Display for Offline {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("no connection")
    }
}

/// What the loop needs from the network; tests replace it.
trait Backend {
    fn direct(&self, link: &str) -> Result<RemoteFile>;
    fn add(&self, url: &str, dir: &Path, name: &str, hash: Option<&str>) -> Result<String>;
    fn status(&self, gid: &str) -> Result<Status>;
    fn remove(&self, gid: &str) -> Result<()>;
    fn alive(&self) -> bool;
}

impl Backend for Aria2 {
    fn direct(&self, link: &str) -> Result<RemoteFile> {
        polaris_resolvers::direct(link).map_err(|err| {
            if polaris_resolvers::is_offline(&err) {
                err.context(Offline)
            } else {
                err
            }
        })
    }
    fn add(&self, url: &str, dir: &Path, name: &str, hash: Option<&str>) -> Result<String> {
        self.add(url, dir, name, hash)
    }
    fn status(&self, gid: &str) -> Result<Status> {
        self.status(gid)
    }
    fn remove(&self, gid: &str) -> Result<()> {
        self.remove(gid)
    }
    fn alive(&self) -> bool {
        self.alive()
    }
}

/// aria2 leaves holes in what it has not downloaded yet.
#[cfg(unix)]
fn allocated(meta: &fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::blocks(meta) * 512
}

/// NTFS sets aside the space before the last byte written, downloaded or not.
#[cfg(windows)]
fn allocated(meta: &fs::Metadata) -> u64 {
    meta.len()
}

/// `$XDG_DATA_HOME/polaris360`, by default `~/.local/share/polaris360` or, on Windows,
/// `%LOCALAPPDATA%\polaris360`.
pub fn data_dir() -> Result<PathBuf> {
    let base = match env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
        Some(dir) if dir.is_absolute() => dir,
        _ if cfg!(windows) => env::var_os("LOCALAPPDATA")
            .context("could not find the folder for application data")?
            .into(),
        _ => env::home_dir()
            .context("could not find the home folder")?
            .join(".local/share"),
    };
    Ok(base.join("polaris360"))
}

/// A name from the network, usable as a single path component.
fn safe_name(name: &str) -> String {
    let name = name.replace(|c: char| matches!(c, '/' | '\\') || c.is_control(), "_");
    match name.trim() {
        "" | "." | ".." => "_".into(),
        _ if cfg!(windows) => windows_name(&name),
        _ => name,
    }
}

/// The closest name that Windows accepts.
fn windows_name(name: &str) -> String {
    let name = name.replace(['<', '>', ':', '"', '|', '?', '*'], "_");
    let name = name.trim_end_matches(['.', ' ']);
    if name.is_empty() || polaris_extract::reserved_on_windows(name) {
        format!("_{name}")
    } else {
        name.into()
    }
}

/// The name shared by the parts of a split archive; the whole name if it is not a part.
fn group_name(name: &str) -> &str {
    let lower = name.to_ascii_lowercase();
    let base = if let Some(stem) = lower.strip_suffix(".rar") {
        match stem.rsplit_once(".part") {
            Some((base, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => base,
            _ => stem,
        }
    } else {
        match lower.rsplit_once('.') {
            Some((base, "zip")) => base,
            // .s00 comes after .r99; .z01 goes with its .zip.
            Some((base, ext))
                if matches!(
                    ext.as_bytes(),
                    [b'0'..=b'9' | b'r' | b's' | b'z', b'0'..=b'9', b'0'..=b'9']
                ) =>
            {
                base
            }
            _ => &lower,
        }
    };
    // ASCII lowercasing does not change the length in bytes.
    if base.is_empty() {
        name
    } else {
        &name[..base.len()]
    }
}

pub struct Queue {
    db: Connection,
    data_dir: PathBuf,
    /// Passwords typed for a group, never written to disk.
    passwords: Arc<Mutex<HashMap<PathBuf, String>>>,
}

/// The queue holds links, which may carry passwords.
#[cfg(unix)]
fn keep_private(dir: &Path) -> std::io::Result<()> {
    fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))
}

/// `%LOCALAPPDATA%` already belongs to the user alone.
#[cfg(windows)]
fn keep_private(_: &Path) -> std::io::Result<()> {
    Ok(())
}

struct Lock(fs::File);

impl Drop for Lock {
    /// Closing is not enough: a program being started may still hold a copy of the file.
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

impl Queue {
    pub fn open(data_dir: &Path) -> Result<Self> {
        fs::create_dir_all(data_dir)
            .and_then(|()| keep_private(data_dir))
            .with_context(|| format!("could not create {}", data_dir.display()))?;
        let path = data_dir.join("queue.db");
        let mut db = Connection::open(&path)
            .with_context(|| format!("could not open {}", path.display()))?;
        create_tables(&mut db).context("could not prepare the queue")?;
        Ok(Self {
            db,
            data_dir: data_dir.to_owned(),
            passwords: Arc::default(),
        })
    }

    /// Another connection to the same queue, for another thread.
    pub fn reopen(&self) -> Result<Self> {
        Ok(Self {
            passwords: self.passwords.clone(),
            ..Self::open(&self.data_dir)?
        })
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        let value = "SELECT value FROM settings WHERE key = ?1";
        Ok(self
            .db
            .query_row(value, [key], |row| row.get(0))
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.db.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
            [key, value],
        )?;
        Ok(())
    }

    /// Where new downloads go: the `folder` setting, or a folder next to the queue.
    pub fn folder(&self) -> Result<PathBuf> {
        let chosen = self.setting("folder")?.map(PathBuf::from);
        Ok(chosen.unwrap_or_else(|| self.data_dir.join("downloads")))
    }

    fn max_downloads(&self) -> Result<usize> {
        let chosen = self.setting("downloads")?.and_then(|n| n.parse().ok());
        Ok(chosen.unwrap_or(DOWNLOADS).clamp(1, 5))
    }

    /// Adds the files of a link.
    pub fn add(&mut self, files: &[RemoteFile], dir: Option<&Path>) -> Result<Added> {
        let dir = match dir {
            Some(dir) => std::path::absolute(dir)?,
            None => self.folder()?,
        };
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut added = Added::default();
        // By lowercase name: the parts of an archive may differ in case.
        let mut groups = BTreeMap::<String, BTreeMap<String, &RemoteFile>>::new();
        for file in files {
            let known = tx
                .query_row(
                    &format!("SELECT {COLUMNS} FROM files WHERE {LINK_KEY} = ?1"),
                    [file.url.split('#').next()],
                    File::from_row,
                )
                .optional()?;
            if let Some(known) = known {
                if file.url.contains('#') {
                    tx.execute(
                        "UPDATE files SET link = ?2 WHERE id = ?1",
                        params![known.id, file.url],
                    )?;
                }
                if known.state == "error" || known.state == "done" && !known.path().try_exists()? {
                    tx.execute(
                        "UPDATE files SET state = 'pending', message = NULL WHERE id = ?1",
                        [known.id],
                    )?;
                    forget_group(&tx, &known.dir.to_string_lossy())?;
                    added.requeued += 1;
                }
                continue;
            }
            let name = safe_name(&file.name);
            let group = safe_name(group_name(&name)).to_lowercase();
            if let Some(other) = groups.entry(group).or_default().insert(name, file) {
                ensure!(
                    other.url == file.url,
                    "two files in the link have the same name: {}",
                    file.name
                );
            }
        }

        for files in groups.into_values() {
            let dir = free_dir(&tx, &dir, &files)?;
            forget_group(&tx, &dir)?;
            for (name, file) in files {
                added.new += tx.execute(
                    "INSERT INTO files (link, name, size, sha256, sha1, version, dir)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        file.url,
                        name,
                        file.size,
                        file.sha256,
                        file.sha1,
                        file.version,
                        dir
                    ],
                )?;
            }
        }
        tx.commit()?;
        Ok(added)
    }

    pub fn list(&self) -> Result<Vec<File>> {
        self.select("")
    }

    fn select(&self, filter: &str) -> Result<Vec<File>> {
        let files = self
            .db
            .prepare(&format!("SELECT {COLUMNS} FROM files {filter} ORDER BY id"))?
            .query_map([], File::from_row)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(files)
    }

    /// Puts the ones that failed back in the queue.
    pub fn retry_failed(&self) -> Result<usize> {
        let mut count = 0;
        for table in ["files", "groups"] {
            count += self.db.execute(
                &format!(
                    "UPDATE {table} SET state = 'pending', message = NULL WHERE state = 'error'"
                ),
                [],
            )?;
        }
        Ok(count)
    }

    /// Forgets a group and its files, which stay on disk. A download in progress is cancelled.
    pub fn remove(&self, dir: &Path) -> Result<()> {
        let dir = dir.to_string_lossy();
        let tx = self.db.unchecked_transaction()?;
        tx.execute("DELETE FROM files WHERE dir = ?1", [&dir])?;
        forget_group(&tx, &dir)?;
        tx.commit()?;
        Ok(())
    }

    /// Deletes failed downloads that cannot be resumed, so that a retry starts them over.
    pub fn discard_broken(&self) -> Result<()> {
        for file in self.select("WHERE state = 'error'")? {
            let hopeless = [CHANGED, "does not support resuming"];
            let message = file.message.as_deref().unwrap_or_default();
            if hopeless.iter().any(|text| message.contains(text)) || file.without_control() {
                for path in file.on_disk() {
                    fs::remove_file(&path)
                        .with_context(|| format!("could not delete {}", path.display()))?;
                }
            }
        }
        Ok(())
    }

    /// Two processes working on the same files would break them.
    fn lock(&self) -> Result<Lock> {
        let lock = fs::File::create(self.data_dir.join("queue.lock"))?;
        match lock.try_lock() {
            Ok(()) => Ok(Lock(lock)),
            Err(fs::TryLockError::WouldBlock) => {
                bail!("another Polaris is already running; what is pending stays in the queue")
            }
            Err(fs::TryLockError::Error(err)) => Err(err.into()),
        }
    }

    /// Downloads and processes what is pending until it is finished or `stop` becomes true.
    pub fn download(&self, stop: &AtomicBool, mut on_event: impl FnMut(Event)) -> Result<Summary> {
        let _lock = self.lock()?;
        self.recover()?;
        self.db.execute(
            "UPDATE groups SET state = 'pending' WHERE state = 'working'",
            [],
        )?;
        for path in self.leftovers()? {
            on_event(Event::Leftover(&path));
        }

        let downloaded = AtomicBool::new(false);
        let (sender, receiver) = mpsc::channel::<Group>();
        let other = self.reopen()?;
        let mut groups = Summary::default();
        let mut summary = thread::scope(|scope| {
            // Extracting takes minutes: it goes on its own thread, with its own connection.
            let downloaded = &downloaded;
            let worker = scope.spawn(move || {
                other.process_groups(downloaded, stop, &mut |group| {
                    let _ = sender.send(group.clone());
                })
            });
            let finish = SetOnDrop(downloaded);
            let mut show = |event: Option<Event>| {
                for group in receiver.try_iter() {
                    groups.count(&group);
                    on_event(Event::Group(&group));
                }
                if let Some(event) = event {
                    on_event(event);
                }
            };
            let mut total = Summary::default();
            let result = loop {
                match self.download_files(stop, |event| show(Some(event))) {
                    Ok(part) => {
                        total.done += part.done;
                        total.failed += part.failed;
                        total.offline = part.offline;
                    }
                    Err(err) => break Err(err),
                }
                let go_on = || !stop.load(Ordering::Relaxed) && !worker.is_finished();
                let pending = || Ok::<_, anyhow::Error>(self.next(&HashSet::new())?.is_some());
                // More files may be added while a game is being extracted.
                while go_on() && !total.offline && !pending()? && self.has_groups_left()? {
                    show(None);
                    thread::sleep(Duration::from_millis(100));
                }
                if !go_on() || total.offline || !pending()? {
                    break Ok(total);
                }
            };
            drop(finish);
            while !worker.is_finished() {
                show(None);
                thread::sleep(Duration::from_millis(50));
            }
            show(None);
            worker
                .join()
                .unwrap_or_else(|_| Err(anyhow!("the extraction thread crashed")))?;
            result
        })?;
        summary.interrupted = stop.load(Ordering::Relaxed);
        Ok(Summary {
            ready: groups.ready,
            groups_failed: groups.groups_failed,
            locked: groups.locked,
            ..summary
        })
    }

    fn download_files(&self, stop: &AtomicBool, on_event: impl FnMut(Event)) -> Result<Summary> {
        if self.next(&HashSet::new())?.is_none() {
            return Ok(Summary::default());
        }
        let aria2 = Aria2::start(self.max_downloads()? as u32)?;
        let result = self.run(&aria2, TICK, stop, on_event);
        // Close aria2 first, so that what is left on disk is final.
        drop(aria2);
        let finished = self.recover()?;
        let mut summary = result?;
        summary.done += finished;
        Ok(summary)
    }

    fn run(
        &self,
        backend: &impl Backend,
        tick: Duration,
        stop: &AtomicBool,
        mut on_event: impl FnMut(Event),
    ) -> Result<Summary> {
        let mut summary = Summary::default();
        let result = self.run_loop(backend, tick, stop, &mut on_event, &mut summary);
        summary.interrupted = stop.load(Ordering::Relaxed);
        // When stopping, aria2 may exit first and no longer respond.
        if !summary.interrupted {
            result.map_err(|err| anyhow!("{err:#}. To resume: polaris resume"))?;
        }
        Ok(summary)
    }

    fn run_loop(
        &self,
        backend: &impl Backend,
        tick: Duration,
        stop: &AtomicBool,
        on_event: &mut impl FnMut(Event),
        summary: &mut Summary,
    ) -> Result<()> {
        let max_downloads = self.max_downloads()?;
        let mut active = Vec::<Active>::new();
        let mut silence = 0;
        // Hosts that did not answer: their files wait until the others are finished.
        let mut unreachable = HashSet::new();
        let mut reason = String::new();
        let mut pauses = PAUSES.iter();
        loop {
            let mut silent = false;
            for mut item in mem::take(&mut active) {
                if !self.is_queued(&item.file)? {
                    let _ = backend.remove(&item.gid);
                    continue;
                }
                item.status = match backend.status(&item.gid) {
                    Ok(status) => status,
                    Err(_) if silence < MAX_SILENCE && backend.alive() => {
                        silent = true;
                        active.push(item);
                        continue;
                    }
                    Err(err) => return Err(err),
                };
                let mut retry = !item.retried;
                let error = match &item.status.state {
                    State::Waiting | State::Active => match item.file.size {
                        // The server is sending something else.
                        Some(size) if item.status.total > 0 && item.status.total != size => {
                            backend.remove(&item.gid)?;
                            retry = false;
                            format!(
                                "expected {size} bytes, the server has {}",
                                item.status.total
                            )
                        }
                        _ => {
                            active.push(item);
                            continue;
                        }
                    },
                    State::Complete => match check_size(&item.file) {
                        Ok(()) => {
                            self.set_state(&item.file, "done", None)?;
                            summary.done += 1;
                            pauses = PAUSES.iter();
                            on_event(Event::Done(&item.file));
                            continue;
                        }
                        Err(err) => format!("{err:#}"),
                    },
                    State::Offline(message) => {
                        self.set_state(&item.file, "pending", Some(message))?;
                        reason.clone_from(message);
                        unreachable.insert(item.file.host().to_owned());
                        continue;
                    }
                    State::Error(message) => message.clone(),
                };
                // The link may have expired: on any failure it is resolved again, only once.
                let error = if !retry || item.file.without_control() {
                    error
                } else {
                    match self.start(backend, &mut item.file, &active) {
                        Ok(gid) => {
                            item.gid = gid;
                            item.retried = true;
                            active.push(item);
                            continue;
                        }
                        Err(err) => format!("{error}; on retry: {err:#}"),
                    }
                };
                // Ctrl+C also interrupts helper processes: that is not the file's fault.
                if stop.load(Ordering::Relaxed) {
                    return Ok(());
                }
                self.fail(&item.file, &error, on_event, summary)?;
            }
            silence = if silent { silence + 1 } else { 0 };

            while !silent && active.len() < max_downloads && !stop.load(Ordering::Relaxed) {
                let Some(mut file) = self.next(&unreachable)? else {
                    break;
                };
                self.set_state(&file, "downloading", None)?;
                on_event(Event::Started(&file));
                match self.start(backend, &mut file, &active) {
                    Ok(gid) => active.push(Active {
                        file,
                        gid,
                        retried: false,
                        status: Status {
                            state: State::Waiting,
                            done: 0,
                            total: 0,
                            speed: 0,
                        },
                    }),
                    Err(_) if stop.load(Ordering::Relaxed) => return Ok(()),
                    Err(err) if err.is::<Offline>() => {
                        reason = format!("{err:#}");
                        self.set_state(&file, "pending", Some(&reason))?;
                        unreachable.insert(file.host().to_owned());
                    }
                    Err(err) if !backend.alive() => return Err(err),
                    Err(err) => self.fail(&file, &format!("{err:#}"), on_event, summary)?,
                }
            }
            if stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            if !active.is_empty() {
                on_event(Event::Progress(&active));
                thread::sleep(tick);
                continue;
            }
            if unreachable.is_empty() {
                return Ok(());
            }
            let Some(&ticks) = pauses.next() else {
                summary.offline = true;
                return Ok(());
            };
            on_event(Event::Offline(&reason, tick * ticks));
            for _ in 0..ticks {
                if stop.load(Ordering::Relaxed) {
                    return Ok(());
                }
                // Nothing is active, but it lets the caller show what the groups are doing.
                on_event(Event::Progress(&active));
                thread::sleep(tick);
            }
            unreachable.clear();
        }
    }

    fn fail(
        &self,
        file: &File,
        message: &str,
        on_event: &mut impl FnMut(Event),
        summary: &mut Summary,
    ) -> Result<()> {
        let files: Vec<_> = file
            .on_disk()
            .iter()
            .map(|path| path.display().to_string())
            .collect();
        let message = if files.is_empty() {
            message.to_owned()
        } else {
            format!(
                "{message}. To start over, delete {} and run `polaris retry`",
                files.join(" and ")
            )
        };
        self.set_state(file, "error", Some(&message))?;
        summary.failed += 1;
        on_event(Event::Failed(file, &message));
        Ok(())
    }

    /// Whether `download` has something to do.
    pub fn has_work(&self) -> Result<bool> {
        let query = "SELECT EXISTS (SELECT 1 FROM files WHERE state IN ('pending', 'downloading'))";
        Ok(self.db.query_row(query, [], |row| row.get(0))? || self.has_groups_left()?)
    }

    /// False once it is removed from the queue.
    fn is_queued(&self, file: &File) -> Result<bool> {
        let query = "SELECT EXISTS (SELECT 1 FROM files WHERE id = ?1)";
        Ok(self.db.query_row(query, [file.id], |row| row.get(0))?)
    }

    /// The first pending file whose host is not in `skip`.
    fn next(&self, skip: &HashSet<String>) -> Result<Option<File>> {
        let files = self.select("WHERE state = 'pending'")?;
        Ok(files.into_iter().find(|file| !skip.contains(file.host())))
    }

    fn set_state(&self, file: &File, state: &str, message: Option<&str>) -> Result<()> {
        self.db.execute(
            "UPDATE files SET state = ?2, message = ?3 WHERE id = ?1",
            params![file.id, state, message],
        )?;
        Ok(())
    }

    /// Puts what was left half done back in the queue, unless it was already complete.
    /// Returns how many were complete.
    fn recover(&self) -> Result<usize> {
        let mut done = 0;
        for file in self.select("WHERE state = 'downloading'")? {
            // Without a hash, aria2 rejects a finished file. With one, it is verified on resume.
            // `missing` rules out files with the final length but with gaps.
            let finished = file.hash().is_none()
                && file.size.is_some()
                && file.without_control()
                && file.missing() == 0
                && check_size(&file).is_ok();
            self.set_state(&file, if finished { "done" } else { "pending" }, None)?;
            done += usize::from(finished);
        }
        Ok(done)
    }

    fn start(&self, backend: &impl Backend, file: &mut File, active: &[Active]) -> Result<String> {
        fs::create_dir_all(&file.dir)
            .with_context(|| format!("could not create {}", file.dir.display()))?;
        let remote = backend.direct(&file.link)?;
        let url = remote.url.clone();
        file.update(remote)?;
        self.db.execute(
            "UPDATE files SET size = ?2, sha256 = ?3, sha1 = ?4, version = ?5 WHERE id = ?1",
            params![file.id, file.size, file.sha256, file.sha1, file.version],
        )?;
        if let Ok(free) = free_space(&file.dir) {
            let reserved: u64 = active.iter().map(|other| other.file.missing()).sum();
            let missing = file.missing();
            ensure!(
                missing.saturating_add(reserved) <= free,
                "not enough space: {missing} bytes left to download and {} free",
                free.saturating_sub(reserved)
            );
        }
        backend.add(&url, &file.dir, &file.name, file.hash())
    }
}

fn create_tables(db: &mut Connection) -> Result<()> {
    let version =
        |db: &Connection| db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0));
    if version(db)? == SCHEMA_VERSION {
        return Ok(());
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Another process may have created them in the meantime.
    let found = version(&tx)?;
    if found == SCHEMA_VERSION {
        return Ok(());
    }
    ensure!(
        found < SCHEMA_VERSION,
        "the queue was made by a newer version of Polaris"
    );
    if found == 2 {
        // The steps a group may be at are part of the table.
        tx.execute_batch("ALTER TABLE groups RENAME TO old_groups")?;
    }
    if found < 1 {
        tx.execute_batch(&format!(
            "CREATE TABLE files (
            id INTEGER PRIMARY KEY,
            link TEXT NOT NULL,
            name TEXT NOT NULL,
            size INTEGER,
            sha256 TEXT,
            sha1 TEXT,
            version TEXT,
            dir TEXT NOT NULL,
            state TEXT NOT NULL DEFAULT 'pending'
                CHECK (state IN ('pending', 'downloading', 'done', 'error')),
            message TEXT,
            UNIQUE (dir, name)
        ) STRICT;
        CREATE UNIQUE INDEX files_link ON files ({LINK_KEY});"
        ))?;
    }
    tx.execute_batch(&format!(
        "CREATE TABLE groups (
            dir TEXT PRIMARY KEY,
            output TEXT NOT NULL,
            step TEXT NOT NULL DEFAULT 'extract' CHECK (step IN ('extract', 'detect', 'convert')),
            state TEXT NOT NULL DEFAULT 'pending'
                CHECK (state IN ('pending', 'working', 'done', 'error', 'password needed')),
            message TEXT
        ) STRICT;
        CREATE TABLE IF NOT EXISTS games (
            dir TEXT NOT NULL,
            path BLOB NOT NULL,
            kind TEXT NOT NULL,
            name TEXT,
            title_id INTEGER NOT NULL,
            media_id INTEGER NOT NULL
        ) STRICT;
        CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;
        PRAGMA user_version = {SCHEMA_VERSION};"
    ))?;
    if found == 2 {
        tx.execute_batch(
            "INSERT INTO groups (dir, output, step, state, message)
                 SELECT dir, output, step, state, message FROM old_groups ORDER BY rowid;
             DROP TABLE old_groups",
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// Its files changed: it has to be extracted and examined again.
fn forget_group(db: &Connection, dir: &str) -> Result<()> {
    db.execute("DELETE FROM games WHERE dir = ?1", [dir])?;
    db.execute("DELETE FROM groups WHERE dir = ?1", [dir])?;
    Ok(())
}

/// Subfolder for a group: it joins the parts already in the queue, without touching files of the
/// same name or folders that Polaris did not create.
fn free_dir(
    db: &Connection,
    parent: &Path,
    files: &BTreeMap<String, &RemoteFile>,
) -> Result<String> {
    let queued: Vec<(String, String)> = db
        .prepare("SELECT dir, name FROM files")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let group = files.keys().next().context("empty group")?;
    let group = safe_name(group_name(group));
    for n in 1.. {
        let path = parent.join(match n {
            1 => group.clone(),
            n => format!("{group} ({n})"),
        });
        let dir = path.to_str().context("the download folder must be UTF-8")?;
        let used: Vec<_> = queued
            .iter()
            .filter(|(used, _)| {
                // Only the folder's own name ignores case.
                let used = Path::new(used);
                let lower = |path: &Path| path.file_name().map(|name| name.to_ascii_lowercase());
                used.parent() == path.parent() && lower(used) == lower(&path)
            })
            .collect();
        let Some((existing, _)) = used.first() else {
            if path.try_exists()? {
                continue;
            }
            return Ok(dir.to_owned());
        };
        let taken = used.iter().any(|(_, name)| {
            files
                .keys()
                .any(|new| new.to_lowercase() == name.to_lowercase())
        });
        if !taken {
            return Ok(existing.clone());
        }
    }
    unreachable!()
}

/// An expired link may answer with a web page instead of the file.
fn check_size(file: &File) -> Result<()> {
    let real = fs::metadata(file.path())
        .context("aria2 finished but the file is missing")?
        .len();
    if let Some(size) = file.size {
        ensure!(real == size, "expected {size} bytes and got {real}");
    }
    Ok(())
}

#[cfg(test)]
mod tests;
