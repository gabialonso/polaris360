//! What happens after a group of files is downloaded: extract it and see which games it holds.

use std::{
    ffi::OsString,
    fs,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail};
use polaris_extract::{ExtractError, is_archive};
use polaris_xbox::{Detected, Kind, iso_to_god, iso_to_xex};
use rusqlite::params;

use crate::{Event, Queue, Summary};

const NEEDS_PASSWORD: &str = "password needed";
/// Folder of a conversion in progress.
const CONVERTING: &str = ".polaris-convert";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Game {
    pub path: PathBuf,
    pub kind: String,
    pub name: Option<String>,
    pub title_id: u32,
    pub media_id: u32,
}

impl From<Detected> for Game {
    fn from(found: Detected) -> Self {
        let kind = match (found.kind, found.content_type) {
            (Kind::Iso, _) => "ISO".into(),
            (Kind::XexFolder, _) => "XEX folder".into(),
            (Kind::XbeFolder, _) => "XBE folder (original Xbox)".into(),
            (Kind::God, _) => "GOD".into(),
            // Its header without the .data folder.
            (Kind::Stfs, Some(0x7000)) => "incomplete GOD".into(),
            (Kind::Stfs, content) => format!("STFS, content type {:08X}", content.unwrap_or(0)),
        };
        Self {
            path: found.path,
            kind,
            name: found.name,
            title_id: found.title_id,
            media_id: found.media_id,
        }
    }
}

/// The files of a folder of the queue, once downloaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub dir: PathBuf,
    /// Name, inside `dir`, of the folder it is extracted to.
    output: String,
    /// extract, detect or convert.
    pub step: String,
    /// pending, working, done, error or password needed.
    pub state: String,
    pub message: Option<String>,
    pub games: Vec<Game>,
}

impl Group {
    /// A group that is not in any queue, to try out what shows it.
    pub fn sample(dir: &str, step: &str, state: &str) -> Self {
        Self {
            dir: dir.into(),
            output: String::new(),
            step: step.into(),
            state: state.into(),
            message: None,
            games: Vec::new(),
        }
    }

    pub fn name(&self) -> String {
        let name = self.dir.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }
}

/// Whether `path` is inside one of the folders `convert` makes.
fn converted(group: &Group, path: &Path) -> bool {
    let inside = path.strip_prefix(&group.dir).ok();
    let folder = inside.and_then(|path| path.iter().next()?.to_str());
    folder.is_some_and(|name| {
        name == CONVERTING
            || ["god", "xex"]
                .iter()
                .any(|kind| name.starts_with(&format!("{}-{kind}-", group.output)))
    })
}

/// The games in a folder.
pub fn detect(dir: &Path) -> Result<Vec<Game>> {
    Ok(polaris_xbox::detect(dir)?
        .into_iter()
        .map(Game::from)
        .collect())
}

/// Extracts to a new folder; if `stop` becomes true it is cut short and leaves nothing behind.
pub fn extract(
    archive: &Path,
    dest: &Path,
    password: Option<&str>,
    stop: &AtomicBool,
) -> Result<(), ExtractError> {
    thread::scope(|scope| {
        let (sender, receiver) = mpsc::channel();
        let work = scope.spawn(move || {
            // /proc/thread-self only makes sense read from the thread itself.
            let _ = sender.send(fs::canonicalize("/proc/thread-self"));
            polaris_extract::extract(archive, dest, password)
        });
        let task = receiver.recv();
        // The other end closes when the extraction is over.
        while let Err(RecvTimeoutError::Timeout) = receiver.recv_timeout(Duration::from_millis(50))
        {
            if let (true, Ok(Ok(task))) = (stop.load(Ordering::Relaxed), &task) {
                // Without its 7-Zip or unar, `extract` fails and deletes its temporary folder.
                let children = fs::read_to_string(task.join("children")).unwrap_or_default();
                if !children.trim().is_empty() {
                    let _ = Command::new("kill")
                        .arg("-KILL")
                        .args(children.split_whitespace())
                        .status();
                }
            }
        }
        work.join()
            .unwrap_or_else(|_| Err(anyhow!("the extraction crashed").into()))
    })
}

/// Extracts every archive to its own folder: `base`, `base-2`... The ones that exist are already
/// complete, because `extract` only creates them at the end.
fn extract_all(
    archives: &[PathBuf],
    base: &Path,
    password: Option<&str>,
    stop: &AtomicBool,
) -> Result<Vec<PathBuf>, ExtractError> {
    let mut folders = Vec::new();
    for (i, archive) in archives.iter().enumerate() {
        let mut folder = base.as_os_str().to_owned();
        if i > 0 {
            folder.push(format!("-{}", i + 1));
        }
        let folder = PathBuf::from(folder);
        if !folder.exists() {
            if stop.load(Ordering::Relaxed) {
                return Err(anyhow!("interrupted").into());
            }
            extract(archive, &folder, password, stop)?;
        }
        folders.push(folder);
    }
    Ok(folders)
}

/// Archives inside `dir`, except in the folders of already extracted games: there they are theirs.
fn inner_archives(dir: &Path) -> Result<Vec<PathBuf>> {
    let games: Vec<_> = polaris_xbox::detect(dir)?
        .into_iter()
        .filter(|game| matches!(game.kind, Kind::XexFolder | Kind::XbeFolder))
        .map(|game| game.path)
        .collect();
    let mut found = Vec::new();
    let mut dirs = vec![dir.to_owned()];
    while let Some(dir) = dirs.pop() {
        if games.contains(&dir) {
            continue;
        }
        for entry in
            fs::read_dir(&dir).with_context(|| format!("could not read {}", dir.display()))?
        {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                dirs.push(entry.path());
            } else if kind.is_file() && is_archive(&entry.path()) {
                found.push(entry.path());
            }
        }
    }
    found.sort();
    Ok(found)
}

impl Queue {
    pub fn groups(&self) -> Result<Vec<Group>> {
        let mut groups: Vec<Group> = self
            .db
            .prepare("SELECT dir, output, step, state, message FROM groups ORDER BY rowid")?
            .query_map([], |row| {
                Ok(Group {
                    dir: row.get::<_, String>(0)?.into(),
                    output: row.get(1)?,
                    step: row.get(2)?,
                    state: row.get(3)?,
                    message: row.get(4)?,
                    games: Vec::new(),
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut games = self.db.prepare(
            "SELECT path, kind, name, title_id, media_id FROM games WHERE dir = ?1 ORDER BY path",
        )?;
        for group in &mut groups {
            group.games = games
                .query_map([group.dir.to_str()], |row| {
                    Ok(Game {
                        path: OsString::from_vec(row.get(0)?).into(),
                        kind: row.get(1)?,
                        name: row.get(2)?,
                        title_id: row.get(3)?,
                        media_id: row.get(4)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
        }
        Ok(groups)
    }

    /// The group waiting for a password with that name or path.
    pub fn locked(&self, name: &str) -> Result<Group> {
        let mut found: Vec<_> = self
            .groups()?
            .into_iter()
            .filter(|group| group.state == NEEDS_PASSWORD)
            .filter(|group| group.name() == name || group.dir == Path::new(name))
            .collect();
        match found.len() {
            0 => bail!("no group called {name:?} is waiting for a password; see `polaris queue`"),
            1 => Ok(found.remove(0)),
            _ => bail!(
                "several groups are called {name:?}; use the path: {}",
                found
                    .iter()
                    .map(|group| group.dir.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }

    /// Tries again a group that needs a password, which is not stored anywhere.
    pub fn unlock(
        &self,
        group: Group,
        password: &str,
        stop: &AtomicBool,
        mut on_event: impl FnMut(Event),
    ) -> Result<Summary> {
        let _lock = self.lock()?;
        let mut summary = Summary::default();
        self.process(group, Some(password), stop, &mut |group| {
            summary.count(group);
            on_event(Event::Group(group));
        })?;
        summary.interrupted = stop.load(Ordering::Relaxed);
        Ok(summary)
    }

    /// Processes the groups as they finish downloading, one at a time.
    pub(crate) fn process_groups(
        &self,
        downloaded: &AtomicBool,
        stop: &AtomicBool,
        on_change: &mut impl FnMut(&Group),
    ) -> Result<()> {
        while !stop.load(Ordering::Relaxed) {
            // Read before looking, so as not to miss the last one.
            let last = downloaded.load(Ordering::Acquire);
            self.create_groups()?;
            let next = self
                .groups()?
                .into_iter()
                .find(|group| group.state == "pending");
            match next {
                Some(group) => {
                    let password = self
                        .passwords
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .remove(&group.dir);
                    self.process(group, password.as_deref(), stop, on_change)?;
                }
                None if last => return Ok(()),
                None => thread::sleep(Duration::from_millis(200)),
            }
        }
        Ok(())
    }

    /// A row for every folder whose files are all downloaded.
    fn create_groups(&self) -> Result<()> {
        let dirs: Vec<String> = self
            .db
            .prepare(
                "SELECT dir FROM files WHERE dir NOT IN (SELECT dir FROM groups)
                 GROUP BY dir HAVING min(state = 'done') ORDER BY min(id)",
            )?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for dir in dirs {
            // What an earlier download of the same group extracted is not reused or touched.
            let output = (1..)
                .map(|n| match n {
                    1 => "extracted".to_owned(),
                    n => format!("extracted ({n})"),
                })
                .find(|name| !Path::new(&dir).join(name).exists())
                .context("no free name")?;
            self.db.execute(
                "INSERT INTO groups (dir, output) VALUES (?1, ?2)",
                [&dir, &output],
            )?;
        }
        Ok(())
    }

    fn process(
        &self,
        mut group: Group,
        password: Option<&str>,
        stop: &AtomicBool,
        on_change: &mut impl FnMut(&Group),
    ) -> Result<()> {
        group.state = "working".into();
        group.message = None;
        let result = self.steps(&mut group, password, stop, on_change);
        let (state, message) = match result {
            Ok(games) => {
                group.games = games;
                let message = format!("no game recognized in {}", group.dir.display());
                ("done", group.games.is_empty().then_some(message))
            }
            // Ctrl+C is not the group's fault.
            Err(_) if stop.load(Ordering::Relaxed) => ("pending", None),
            Err(err @ (ExtractError::NeedsPassword | ExtractError::WrongPassword)) => {
                (NEEDS_PASSWORD, Some(err.to_string()))
            }
            Err(ExtractError::Other(err)) => ("error", Some(format!("{err:#}"))),
        };
        group.state = state.into();
        group.message = message;
        self.save(&group)?;
        on_change(&group);
        Ok(())
    }

    fn steps(
        &self,
        group: &mut Group,
        password: Option<&str>,
        stop: &AtomicBool,
        on_change: &mut impl FnMut(&Group),
    ) -> Result<Vec<Game>, ExtractError> {
        let files = self.select("WHERE state = 'done'")?;
        let mut archives: Vec<_> = files
            .iter()
            .filter(|file| file.dir == group.dir)
            .map(|file| file.path())
            .filter(|path| is_archive(path))
            .collect();
        archives.sort();
        let mut folders = vec![group.dir.clone()];
        if !archives.is_empty() {
            group.step = "extract".into();
            self.save(group)?;
            on_change(group);
            folders = extract_all(&archives, &group.dir.join(&group.output), password, stop)?;
            // Only one more level.
            let mut inner = Vec::new();
            for folder in &folders {
                inner.extend(inner_archives(folder)?);
            }
            let base = group.dir.join(format!("{}-inner", group.output));
            folders.extend(extract_all(&inner, &base, password, stop)?);
        }
        group.step = "detect".into();
        self.save(group)?;
        let mut games = Vec::new();
        for folder in folders {
            games.extend(detect(&folder)?);
        }
        // What an earlier attempt converted is found again below.
        games.retain(|game| !converted(group, &game.path));
        self.convert(group, games, stop, on_change)
    }

    /// Replaces the ISO images, which the console cannot run, with what it can.
    ///
    /// A folder that exists is already complete, because it only gets its name at the end.
    fn convert(
        &self,
        group: &mut Group,
        games: Vec<Game>,
        stop: &AtomicBool,
        on_change: &mut impl FnMut(&Group),
    ) -> Result<Vec<Game>, ExtractError> {
        let (isos, mut ready): (Vec<_>, Vec<_>) =
            games.into_iter().partition(|game| game.kind == "ISO");
        if isos.is_empty() {
            return Ok(ready);
        }
        group.step = "convert".into();
        self.save(group)?;
        on_change(group);
        let to_xex = self.setting("iso")?.as_deref() == Some("xex");
        let kind = if to_xex { "xex" } else { "god" };
        for (i, iso) in isos.iter().enumerate() {
            let folder = group.dir.join(format!("{}-{kind}-{}", group.output, i + 1));
            if !folder.exists() {
                if stop.load(Ordering::Relaxed) {
                    return Err(anyhow!("interrupted").into());
                }
                let size = fs::metadata(&iso.path).map_err(anyhow::Error::from)?.len();
                if crate::free_space(&group.dir).is_ok_and(|free| free < size) {
                    return Err(anyhow!("not enough space: converting needs {size} bytes").into());
                }
                let partial = group.dir.join(CONVERTING);
                if partial.exists() {
                    fs::remove_dir_all(&partial).context("could not clean up")?;
                }
                if to_xex {
                    iso_to_xex(&iso.path, &partial)?;
                } else {
                    iso_to_god(&iso.path, &partial)?;
                }
                fs::rename(&partial, &folder).context("could not rename the converted game")?;
            }
            ready.extend(detect(&folder)?);
        }
        Ok(ready)
    }

    /// Whether there are downloaded groups still to be processed.
    pub(crate) fn has_groups_left(&self) -> Result<bool> {
        // In this order: a group may be created between the two queries, never undone.
        let new = "SELECT EXISTS (SELECT 1 FROM files WHERE dir NOT IN (SELECT dir FROM groups)
                   GROUP BY dir HAVING min(state = 'done'))";
        let known = "SELECT EXISTS (SELECT 1 FROM groups WHERE state IN ('pending', 'working'))";
        let ask = |query| self.db.query_row(query, [], |row| row.get::<_, bool>(0));
        Ok(ask(new)? || ask(known)?)
    }

    /// Queues again a group that needs a password. It is kept only in memory, until it is used.
    pub fn set_password(&self, dir: &Path, password: &str) -> Result<()> {
        let mut passwords = self
            .passwords
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        passwords.insert(dir.to_owned(), password.to_owned());
        self.db.execute(
            "UPDATE groups SET state = 'pending', message = NULL WHERE dir = ?1 AND state = ?2",
            params![dir.to_str(), NEEDS_PASSWORD],
        )?;
        Ok(())
    }

    fn save(&self, group: &Group) -> Result<()> {
        let dir = group.dir.to_str();
        let tx = self.db.unchecked_transaction()?;
        let saved = tx.execute(
            "UPDATE groups SET step = ?2, state = ?3, message = ?4 WHERE dir = ?1",
            params![dir, group.step, group.state, group.message],
        )?;
        tx.execute("DELETE FROM games WHERE dir = ?1", [dir])?;
        // The group is gone if files were added to it in the meantime.
        if saved == 1 {
            for game in &group.games {
                tx.execute(
                    "INSERT INTO games (dir, path, kind, name, title_id, media_id)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        dir,
                        game.path.as_os_str().as_bytes(),
                        game.kind,
                        game.name,
                        game.title_id,
                        game.media_id
                    ],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Temporary folders left by an extraction that was killed.
    pub(crate) fn leftovers(&self) -> Result<Vec<PathBuf>> {
        let mut found = Vec::new();
        for group in self.groups()? {
            for entry in fs::read_dir(&group.dir).into_iter().flatten().flatten() {
                if entry
                    .file_name()
                    .as_bytes()
                    .starts_with(b".polaris-extract-")
                {
                    found.push(entry.path());
                }
            }
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests;
