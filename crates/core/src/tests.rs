use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    sync::atomic::AtomicUsize,
};

use super::*;

pub(crate) struct TempDir(pub(crate) PathBuf);

impl TempDir {
    pub(crate) fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("polaris-core-{}-{n}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub(crate) fn queue(&self) -> Queue {
        Queue::open(&self.0).unwrap()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn remote(link: &str, name: &str) -> RemoteFile {
    RemoteFile {
        name: name.into(),
        size: Some(4),
        url: link.into(),
        ..Default::default()
    }
}

/// Instant downloads. What each link does depends on its text:
/// "broken" does not resolve, "bad" always fails, "expired" fails the first time, "page" gets a web
/// page instead of the file, "endless" never finishes, "other" announces another size, "drop" loses
/// the connection halfway and "far" has no connection at all.
#[derive(Default)]
struct Fake {
    resolved: RefCell<HashMap<String, usize>>,
    saved: RefCell<HashMap<String, PathBuf>>,
    removed: RefCell<Vec<String>>,
    /// What `direct` returns for a link, if it is not the usual.
    remote: RefCell<HashMap<String, RemoteFile>>,
    running: Cell<usize>,
    max_running: Cell<usize>,
    /// Status requests that will fail from now on.
    silent: Cell<u32>,
    dead: Cell<bool>,
    /// "far" links work.
    online: Cell<bool>,
}

impl Fake {
    fn times_resolved(&self, link: &str) -> usize {
        self.resolved.borrow().get(link).copied().unwrap_or(0)
    }
}

impl Backend for Fake {
    fn direct(&self, link: &str) -> Result<RemoteFile> {
        *self.resolved.borrow_mut().entry(link.into()).or_default() += 1;
        ensure!(!link.contains("broken"), "does not resolve");
        if link.contains("far") && !self.online.get() {
            return Err(anyhow!("could not connect").context(Offline));
        }
        let changed = self.remote.borrow().get(link).cloned();
        Ok(changed.unwrap_or_else(|| remote(link, "x")))
    }

    fn add(&self, url: &str, dir: &Path, name: &str, _: Option<&str>) -> Result<String> {
        ensure!(!self.dead.get(), "aria2c is not responding");
        // Like aria2: it does not overwrite a file it cannot resume.
        ensure!(
            !dir.join(name).exists() || dir.join(format!("{name}.aria2")).exists(),
            "already exists"
        );
        if !url.contains("endless") {
            let page = url.contains("page");
            fs::write(dir.join(name), if page { "<html>" } else { "good" })?;
        }
        self.running.update(|n| n + 1);
        self.max_running
            .set(self.max_running.get().max(self.running.get()));
        self.saved.borrow_mut().insert(url.into(), dir.join(name));
        Ok(url.into())
    }

    fn status(&self, gid: &str) -> Result<Status> {
        if self.silent.get() > 0 {
            self.silent.update(|n| n - 1);
            bail!("aria2c is not responding");
        }
        let mut total = 4;
        let state =
            if gid.contains("bad") || gid.contains("expired") && self.times_resolved(gid) == 1 {
                fs::remove_file(&self.saved.borrow()[gid])?;
                State::Error("403".into())
            } else if gid.contains("drop") && self.times_resolved(gid) == 1 {
                fs::remove_file(&self.saved.borrow()[gid])?;
                State::Offline("the connection failed".into())
            } else if gid.contains("other") {
                total = 9;
                State::Active
            } else if gid.contains("endless") {
                State::Active
            } else {
                State::Complete
            };
        if state != State::Active {
            self.running.update(|n| n - 1);
        }
        Ok(Status {
            state,
            done: 0,
            total,
            speed: 0,
        })
    }

    fn remove(&self, gid: &str) -> Result<()> {
        self.running.update(|n| n - 1);
        self.removed.borrow_mut().push(gid.into());
        Ok(())
    }

    fn alive(&self) -> bool {
        !self.dead.get()
    }
}

fn run(queue: &Queue, fake: &Fake) -> Summary {
    run_until(queue, fake, &AtomicBool::new(false), |_| {})
}

fn run_until(
    queue: &Queue,
    fake: &Fake,
    stop: &AtomicBool,
    on_event: impl FnMut(Event),
) -> Summary {
    let summary = queue.run(fake, Duration::ZERO, stop, on_event).unwrap();
    queue.recover().unwrap();
    summary
}

fn states(queue: &Queue) -> Vec<String> {
    let files = queue.list().unwrap();
    files.into_iter().map(|file| file.state).collect()
}

fn added(new: usize, requeued: usize) -> Added {
    Added { new, requeued }
}

#[test]
fn groups_parts() {
    for (name, group) in [
        ("Game.part1.rar", "Game"),
        ("Game.PART01.RAR", "Game"),
        ("Game.rar", "Game"),
        ("Game.r00", "Game"),
        ("Game.s00", "Game"),
        ("Game.zip", "Game"),
        ("Game.z01", "Game"),
        ("Game.7z.001", "Game.7z"),
        ("Game.002", "Game"),
        ("Ñandú v1.5.part10.rar", "Ñandú v1.5"),
        ("Game.partA.rar", "Game.partA"),
        ("Game.iso", "Game.iso"),
        ("Game.0001", "Game.0001"),
        ("Game.rñ", "Game.rñ"),
        ("no extension", "no extension"),
        (".rar", ".rar"),
        (".part1.rar", ".part1.rar"),
        ("", ""),
    ] {
        assert_eq!(group_name(name), group, "{name}");
    }
}

#[test]
fn dangerous_names_stay_in_the_folder() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    let names = [
        "../../outside.rar",
        "/etc/passwd",
        "..",
        "...rar",
        "",
        "a\\b\0c\x1b[2J",
        ". .rar",
    ];
    for (i, name) in names.iter().enumerate() {
        queue.add(&[remote(&format!("l{i}"), name)], None).unwrap();
    }
    let files = queue.list().unwrap();
    assert_eq!(files.len(), names.len());
    for file in files {
        assert!(!file.name.contains(char::is_control), "{file:?}");
        let path = file.path();
        let relative = path.strip_prefix(tmp.0.join("downloads")).unwrap();
        assert_eq!(relative.components().count(), 2, "{path:?}");
        assert!(
            relative
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_))),
            "{path:?}"
        );
    }
}

#[test]
fn names_fit_windows() {
    for (name, valid) in [
        ("Game: The \"Return\"?.iso", "Game_ The _Return__.iso"),
        ("nul.rar", "_nul.rar"),
        ("Game. ", "Game"),
        ("...", "_"),
        ("Ñandú v1.5", "Ñandú v1.5"),
    ] {
        assert_eq!(windows_name(name), valid);
    }
}

#[test]
fn adding_twice_does_not_duplicate() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    let files = [remote("a", "G.part1.rar"), remote("b", "G.part2.rar")];
    assert_eq!(queue.add(&files, None).unwrap(), added(2, 0));
    assert_eq!(queue.add(&files, None).unwrap(), added(0, 0));
    let elsewhere = Some(Path::new("/elsewhere"));
    assert_eq!(queue.add(&files, elsewhere).unwrap(), added(0, 0));
    let repeated = [remote("c", "x.iso"), remote("c", "x.iso")];
    assert_eq!(queue.add(&repeated, None).unwrap(), added(1, 0));
    assert_eq!(queue.list().unwrap().len(), 3);
}

#[test]
fn adding_again_what_failed_or_was_deleted_requeues_it() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    let files = ["bad", "deleted", "kept"].map(|link| remote(link, link));
    queue.add(&files, None).unwrap();
    run(&queue, &Fake::default());
    assert_eq!(states(&queue), ["error", "done", "done"]);
    fs::remove_file(queue.list().unwrap()[1].path()).unwrap();
    assert_eq!(queue.add(&files, None).unwrap(), added(0, 2));
    assert_eq!(states(&queue), ["pending", "pending", "done"]);
}

#[test]
fn every_group_has_its_folder() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    let dir = tmp.0.join("here");
    // A folder of the user's, not created by Polaris.
    fs::create_dir_all(dir.join("theirs.iso")).unwrap();
    for (link, name) in [
        ("a1", "G.part1.rar"),
        ("a2", "g.PART2.rar"),
        ("b1", "G.part1.rar"),
        ("c", "theirs.iso"),
    ] {
        queue.add(&[remote(link, name)], Some(&dir)).unwrap();
    }
    let same_link = [remote("d1", "H.part1.rar"), remote("d2", "h.part2.RAR")];
    queue.add(&same_link, Some(&dir)).unwrap();
    let dirs: Vec<_> = queue
        .list()
        .unwrap()
        .into_iter()
        .map(|file| file.dir.strip_prefix(&dir).unwrap().to_owned())
        .collect();
    assert_eq!(
        dirs,
        ["G", "G", "G (2)", "theirs.iso (2)", "H", "H"].map(PathBuf::from)
    );
}

#[test]
fn one_failure_does_not_stop_the_others() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    let links = ["bad", "broken", "expired", "good", "good2", "huge", "page"];
    queue
        .add(&links.map(|link| remote(link, link)), None)
        .unwrap();
    let fake = Fake::default();
    let huge = RemoteFile {
        size: Some(i64::MAX as u64),
        ..remote("huge", "huge")
    };
    fake.remote.borrow_mut().insert("huge".into(), huge);
    let summary = run(&queue, &fake);
    assert_eq!((summary.done, summary.failed), (3, 4));
    assert!(!summary.interrupted && !summary.offline);
    assert_eq!(
        states(&queue),
        ["error", "error", "done", "done", "done", "error", "error"]
    );
    assert_eq!(fake.times_resolved("bad"), 2);
    assert_eq!(fake.times_resolved("expired"), 2);
    assert_eq!(fake.max_running.get(), 2);
    let files = queue.list().unwrap();
    assert!(files[5].message.as_ref().unwrap().contains("space"));
    // The wrong file is not deleted: the message says where it is and what to do.
    let message = files[6].message.as_ref().unwrap();
    assert!(message.contains(files[6].path().to_str().unwrap()));
    assert!(message.contains("polaris retry"));
    assert_eq!(fs::read(files[6].path()).unwrap(), b"<html>");
    assert_eq!(fake.times_resolved("page"), 1);
    assert_eq!(fs::read(files[2].path()).unwrap(), b"good");

    assert_eq!(queue.retry_failed().unwrap(), 4);
    let next = queue.next(&HashSet::new()).unwrap().unwrap();
    assert_eq!(next.link, "bad");
}

#[test]
fn resumes_after_an_interruption() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    let files = ["endless1", "endless2", "good"].map(|name| remote(name, name));
    queue.add(&files, None).unwrap();

    // Ctrl+C with two downloads in progress.
    let stop = AtomicBool::new(false);
    let summary = run_until(&queue, &Fake::default(), &stop, |event| {
        if let Event::Progress(active) = event {
            assert_eq!(active.len(), 2);
            stop.store(true, Ordering::Relaxed);
        }
    });
    assert!(summary.interrupted);
    assert_eq!(states(&queue), ["pending"; 3]);

    // Power cut while "downloading": 1 finished without being recorded, 2 was halfway.
    let files = queue.list().unwrap();
    for file in &files {
        queue.set_state(file, "downloading", None).unwrap();
    }
    fs::write(files[0].path(), "good").unwrap();
    fs::write(files[1].path(), "good").unwrap();
    fs::write(files[1].dir.join("endless2.aria2"), "").unwrap();
    drop(queue);
    let queue = tmp.queue();
    assert_eq!(queue.recover().unwrap(), 1);
    assert_eq!(states(&queue), ["done", "pending", "pending"]);
}

#[test]
fn only_one_polaris_downloads_at_a_time() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    queue.add(&[remote("a", "a")], None).unwrap();
    let lock = fs::File::create(tmp.0.join("queue.lock")).unwrap();
    lock.lock().unwrap();
    let error = queue.download(&AtomicBool::new(false), |_| {}).unwrap_err();
    assert!(error.to_string().contains("another Polaris"));
    assert_eq!(states(&queue), ["pending"]);
}

/// A program started at that moment holds a copy of the lock until it runs.
#[test]
fn the_lock_ends_even_if_another_program_inherited_it() {
    let tmp = TempDir::new();
    let queue = tmp.queue();
    let lock = queue.lock().unwrap();
    let _inherited = lock.0.try_clone().unwrap();
    drop(lock);
    queue.lock().unwrap();
}

#[test]
fn pasted_link_is_updated_without_duplicating() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    for (link, new, saved) in [
        ("https://m/file/k/#old", 1, "https://m/file/k/#old"),
        ("https://m/file/k/#new", 0, "https://m/file/k/#new"),
        ("https://m/file/k/", 0, "https://m/file/k/#new"),
    ] {
        let result = queue.add(&[remote(link, "a")], None).unwrap();
        assert_eq!(result, added(new, 0));
        assert_eq!(queue.list().unwrap()[0].link, saved);
    }
}

/// A file replaced on the server after being queued.
fn replaced() -> RemoteFile {
    RemoteFile {
        size: Some(4),
        sha1: Some("a".repeat(40)),
        version: Some("v2".into()),
        ..remote("a", "other name")
    }
}

#[test]
fn uses_the_details_of_the_moment_it_starts() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    let old = RemoteFile {
        size: Some(9),
        version: Some("v1".into()),
        ..remote("a", "a")
    };
    queue.add(&[old], None).unwrap();
    let fake = Fake::default();
    fake.remote.borrow_mut().insert("a".into(), replaced());
    assert_eq!(run(&queue, &fake).done, 1);
    let file = queue.list().unwrap().remove(0);
    assert_eq!(file.name, "a");
    assert_eq!(file.size, Some(4));
    assert_eq!(file.hash(), Some("a".repeat(40).as_str()));
    assert_eq!(file.version.as_deref(), Some("v2"));
}

#[test]
fn does_not_resume_a_file_that_changed_on_the_server() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    let old = RemoteFile {
        version: Some("v1".into()),
        ..remote("a", "a")
    };
    queue.add(&[old], None).unwrap();
    let file = queue.list().unwrap().remove(0);
    let control = file.dir.join("a.aria2");
    fs::create_dir_all(&file.dir).unwrap();
    fs::write(file.path(), "go").unwrap();
    fs::write(&control, "x").unwrap();
    let fake = Fake::default();
    fake.remote.borrow_mut().insert("a".into(), replaced());
    assert_eq!(run(&queue, &fake).failed, 1);
    assert_eq!(fs::read(file.path()).unwrap(), b"go");
    let message = queue.list().unwrap().remove(0).message.unwrap();
    assert!(message.contains("changed on the server"), "{message}");
    for path in [&file.path(), &control] {
        assert!(message.contains(path.to_str().unwrap()), "{message}");
    }

    // With the same version it does resume.
    queue.retry_failed().unwrap();
    let same = RemoteFile {
        version: Some("v1".into()),
        ..remote("a", "a")
    };
    fake.remote.borrow_mut().insert("a".into(), same);
    assert_eq!(run(&queue, &fake).done, 1);
}

#[test]
fn stops_when_the_server_sends_another_size() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    queue.add(&[remote("other", "a")], None).unwrap();
    let fake = Fake::default();
    assert_eq!(run(&queue, &fake).failed, 1);
    assert_eq!(*fake.removed.borrow(), ["other"]);
    let message = queue.list().unwrap().remove(0).message.unwrap();
    assert!(message.contains("expected 4 bytes"), "{message}");
}

#[test]
fn tolerates_some_status_failures_while_aria2_lives() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    let files = ["a", "b", "c"].map(|name| remote(name, name));
    queue.add(&files, None).unwrap();
    let fake = Fake::default();
    // Two downloads per round.
    fake.silent.set(2 * MAX_SILENCE);
    assert_eq!(run(&queue, &fake).done, 3);

    for (silent, dead) in [(u32::MAX, false), (u32::MAX, true)] {
        let tmp = TempDir::new();
        let mut queue = tmp.queue();
        queue.add(&files, None).unwrap();
        let fake = Fake::default();
        fake.silent.set(silent);
        let stop = AtomicBool::new(false);
        let error = queue
            .run(&fake, Duration::ZERO, &stop, |_| fake.dead.set(dead))
            .unwrap_err()
            .to_string();
        assert!(error.contains("not responding"), "{error}");
        assert!(error.contains("To resume: polaris resume"), "{error}");
        queue.recover().unwrap();
        assert!(!states(&queue).contains(&"error".into()));
    }
}

#[test]
fn a_network_failure_leaves_the_queue_pending() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    let files = ["http://far/1", "http://far/2", "http://near/3"].map(|link| remote(link, link));
    queue.add(&files, None).unwrap();
    let fake = Fake::default();
    let mut pauses = 0;
    let stop = AtomicBool::new(false);
    let summary = run_until(&queue, &fake, &stop, |event| {
        pauses += usize::from(matches!(event, Event::Offline(..)));
    });
    // The reachable server goes on; the other one is tried once per round.
    assert_eq!(states(&queue), ["pending", "pending", "done"]);
    assert_eq!(pauses, PAUSES.len());
    assert_eq!(fake.times_resolved("http://far/1"), PAUSES.len() + 1);
    assert!(summary.offline);
    assert_eq!((summary.done, summary.failed), (1, 0));
    let message = queue.list().unwrap().remove(0).message.unwrap();
    assert!(message.contains("no connection"), "{message}");

    // The network comes back during the pause.
    let summary = run_until(&queue, &fake, &stop, |event| {
        if let Event::Offline(..) = event {
            fake.online.set(true);
        }
    });
    assert_eq!((summary.done, summary.offline), (2, false));
}

#[test]
fn a_dropped_connection_is_retried() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    queue.add(&[remote("drop", "a")], None).unwrap();
    let summary = run(&queue, &Fake::default());
    assert_eq!((summary.done, summary.failed), (1, 0));
}

#[test]
fn data_folder_is_private_and_unknown_schemas_are_rejected() {
    let tmp = TempDir::new();
    let queue = tmp.queue();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&tmp.0).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }
    queue.db.execute_batch("PRAGMA user_version = 99").unwrap();
    assert!(Queue::open(&tmp.0).is_err());
}

#[test]
fn a_removed_download_is_cancelled() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    queue
        .add(
            &[remote("endless", "endless"), remote("good", "good")],
            None,
        )
        .unwrap();
    let dir = queue.list().unwrap()[0].dir.clone();
    let fake = Fake::default();
    let summary = run_until(&queue, &fake, &AtomicBool::new(false), |event| {
        if let Event::Progress(_) = event {
            queue.remove(&dir).unwrap();
        }
    });
    assert_eq!((summary.done, summary.failed), (1, 0));
    assert_eq!(*fake.removed.borrow(), ["endless"]);
    assert_eq!(states(&queue), ["done"]);
}

#[test]
fn a_retry_starts_over_what_cannot_be_resumed() {
    let tmp = TempDir::new();
    let mut queue = tmp.queue();
    queue
        .add(
            &[remote("page", "page"), remote("partial", "partial")],
            None,
        )
        .unwrap();
    let files = queue.list().unwrap();
    for file in &files {
        fs::create_dir_all(&file.dir).unwrap();
        fs::write(file.path(), "x").unwrap();
        queue.set_state(file, "error", Some("failed")).unwrap();
    }
    fs::write(files[1].dir.join("partial.aria2"), "").unwrap();
    queue.discard_broken().unwrap();
    assert!(!files[0].path().exists());
    assert!(files[1].path().exists(), "it can be resumed");
}
