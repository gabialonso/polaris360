/* =============================================================================================
 * Rows of the window
 * ---------------------------------------------------------------------------------------------
 * Turns the queue into one row per download, and one per game once it is ready. A link is shown
 * without its user and password.
 * =========================================================================================== */

use crate::i18n::{fill, t};
use std::collections::BTreeMap;
use std::path::Path;

use polaris_core::{File, Group};

use crate::{State, engine::Live, table::Game};

const GB: f32 = 1e9;

pub fn games(files: Vec<File>, groups: Vec<Group>, live: &Live, paused: bool) -> Vec<Game> {
    let mut groups: BTreeMap<_, _> = groups.into_iter().map(|g| (g.dir.clone(), g)).collect();
    let mut order = Vec::new();
    let mut by_dir = BTreeMap::<_, Vec<File>>::new();
    for file in files {
        let parts = by_dir.entry(file.dir.clone()).or_default();
        if parts.is_empty() {
            order.push(file.dir.clone());
        }
        parts.push(file);
    }
    let mut games = Vec::new();
    for dir in order {
        let files = &by_dir[&dir];
        match groups.remove(&dir) {
            Some(group) if group.state == "done" && !group.games.is_empty() => {
                games.extend(
                    group
                        .games
                        .iter()
                        .map(|game| ready(game, &group, files, live)),
                );
            }
            group => games.push(pending(files, group.as_ref(), live, paused)),
        }
    }
    games
}

fn base(files: &[File]) -> Game {
    let host = files[0].link.split('/').nth(2).unwrap_or_default();
    Game {
        dir: files[0].dir.clone(),
        source: host.rsplit('@').next().unwrap_or_default().into(),
        progress: -1.0,
        in_queue: true,
        ..Game::default()
    }
}

fn ready(game: &polaris_core::Game, group: &Group, files: &[File], live: &Live) -> Game {
    let found = live.found.get(&game.path);
    let usable = found.is_none_or(|found| found.usable);
    Game {
        key: game.path.to_string_lossy().into(),
        path: game.path.clone(),
        name: game.name.clone().unwrap_or_else(|| group.name()),
        title_id: format!("{:08X}", game.title_id),
        size: found.map_or(0.0, |found| found.size as f32 / GB),
        format: match game.kind.as_str() {
            "XEX folder" => "XEX",
            "XBE folder (original Xbox)" => "XBE",
            "GOD" | "incomplete GOD" => "GOD",
            "ISO" => "ISO",
            "STFS, content type 000B0000" => "TU",
            _ => "DLC",
        },
        step: 6,
        state: if usable { State::Ready } else { State::Failed },
        status: if usable {
            t("Ready to copy")
        } else {
            t("Incomplete game")
        }
        .into(),
        in_library: usable,
        on_usb: live.on_usb.contains(&game.path),
        ..base(files)
    }
}

fn pending(files: &[File], group: Option<&Group>, live: &Live, paused: bool) -> Game {
    let total: u64 = files.iter().filter_map(|file| file.size).sum();
    let active = || files.iter().filter_map(|file| live.active.get(&file.id));
    let mut row = Game {
        key: files[0].dir.to_string_lossy().into(),
        name: match files {
            [file] => file.name.clone(),
            [file, ..] => {
                let folder = file.dir.file_name().unwrap_or_default().to_string_lossy();
                format!("{folder} {}", fill("({} parts)", &[&files.len()]))
            }
            [] => String::new(),
        },
        size: total as f32 / GB,
        format: match Path::new(&files[0].name)
            .extension()
            .and_then(|e| e.to_str())
        {
            Some(e) if e.eq_ignore_ascii_case("iso") => "ISO",
            Some(e) if e.eq_ignore_ascii_case("zip") => "ZIP",
            Some(e) if e.eq_ignore_ascii_case("7z") => "7Z",
            Some(e) if e.eq_ignore_ascii_case("rar") => "RAR",
            _ => "",
        },
        step: 1,
        ..base(files)
    };
    let mut set = |state, status: &str| {
        row.state = state;
        row.status = status.into();
    };

    if let Some(file) = files.iter().find(|file| file.state == "error") {
        let message = file.message.clone().unwrap_or_default();
        set(State::Failed, &friendly(&message));
        row.message = message;
    } else if files.iter().any(|file| file.state != "done") {
        let speed: u64 = active().map(|&(_, speed)| speed).sum();
        let finished = files.iter().filter(|file| file.state == "done");
        let done = finished.filter_map(|file| file.size).sum::<u64>()
            + active().map(|&(done, _)| done).sum::<u64>();
        if paused {
            set(State::Paused, t("Paused"));
        } else if active().next().is_some() || files.iter().any(|f| f.state == "downloading") {
            set(State::Working, t("Downloading"));
            if total > 0 {
                row.progress = done as f32 / total as f32;
            }
            if speed > 0 {
                row.speed = format!("{:.1} MB/s", speed as f32 / 1e6);
                row.time_left = duration(total.saturating_sub(done) / speed);
            }
        } else if files.iter().any(|file| file.message.is_some()) {
            set(State::Waiting, t("No connection, it retries on its own"));
        } else {
            set(State::Waiting, t("Waiting"));
        }
    } else if let Some(group) = group {
        row.step = match group.step.as_str() {
            "extract" => 2,
            "detect" => 3,
            _ => 4,
        };
        let message = group.message.clone().unwrap_or_default();
        match group.state.as_str() {
            "password needed" => {
                row.locked = true;
                row.state = State::Failed;
                row.status = if message.starts_with("wrong") {
                    t("Wrong password")
                } else {
                    t("Password needed")
                }
                .into();
            }
            "error" => {
                let status = match friendly(&message) {
                    unknown if unknown == t("Something failed") && group.step == "extract" => {
                        t("Could not extract: the file is damaged").into()
                    }
                    status => status,
                };
                set(State::Failed, &status);
                row.message = message;
            }
            "done" => {
                row.step = 3;
                row.state = State::Failed;
                row.status = t("No game was found").into();
            }
            "working" => {
                let status = match group.step.as_str() {
                    "extract" => t("Extracting"),
                    "detect" => t("Identifying the game"),
                    _ => t("Converting"),
                };
                set(State::Working, status);
            }
            _ if paused => set(State::Paused, t("Paused")),
            _ => set(State::Waiting, t("Waiting")),
        }
    } else if paused {
        set(State::Paused, t("Paused"));
    } else {
        set(State::Waiting, t("Waiting"));
    }
    row
}

/* =============================================================================================
 * Times and errors in plain words
 * ---------------------------------------------------------------------------------------------
 * Each engine error becomes what to do about it; the original stays in the details. What
 * follows its colon names files and could contain anything, so it is not looked at.
 * =========================================================================================== */

fn duration(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{} min", seconds / 60),
        _ => format!("{} h {} min", seconds / 3600, seconds % 3600 / 60),
    }
}

pub fn friendly(message: &str) -> String {
    let message = message.split(". To start over").next().unwrap_or_default();
    let known = [
        ("not enough space", t("Not enough space")),
        ("web page", t("The link is a web page, not a file")),
        ("must be http", t("That is not a valid link")),
        ("not a valid URL", t("That is not a valid link")),
        ("spaces or control", t("That is not a valid link")),
        (
            "is not a MediaFire",
            t("That MediaFire link is not for a file"),
        ),
        (
            "is not a Pixeldrain",
            t("That Pixeldrain link is not for a file"),
        ),
        (
            "Internet Archive",
            t("Internet Archive does not have that file"),
        ),
        ("responded 404", t("The file is no longer on the server")),
        ("responded 410", t("The file is no longer on the server")),
        (
            "responded 403",
            t("The server does not let the file be downloaded"),
        ),
        ("could not connect", t("Could not connect to the server")),
        ("no connection", t("No internet connection")),
        (
            "changed on the server",
            t("The file changed: tap Retry to download it again"),
        ),
        ("truncated ISO", t("The ISO is damaged or incomplete")),
        ("invalid ISO", t("The ISO is damaged or incomplete")),
        ("corrupt ISO", t("The ISO is damaged or incomplete")),
        (
            "support resuming",
            t("The server does not allow resuming a cut download: tap Retry"),
        ),
        (
            "expected ",
            t("What was downloaded is not the file: tap Retry"),
        ),
        (
            "another Polaris",
            t("Polaris is already open in another window"),
        ),
        (
            "could not run",
            t("A program is missing: install aria2, 7zip or unar"),
        ),
        ("missing part", t("A part of the file is missing")),
        ("default.x", t("The game is damaged or incomplete")),
        (
            "disconnected",
            t(
                "The USB was disconnected. Connect it again and copy once more: it continues where it stopped",
            ),
        ),
        ("no longer connected", t("The USB is no longer connected")),
        (
            "already exists and is different",
            t("The USB already has something different with that name; it was not touched"),
        ),
        (
            "4 GiB or larger",
            t("A file is too big for FAT32. In Settings, choose to convert to GOD"),
        ),
        ("read-only", t("The USB is write-protected")),
        (
            "does not match the source",
            t("The USB saved the data wrongly: it may be failing"),
        ),
        ("copy cancelled", t("Copy cancelled")),
    ];
    let found = known.iter().find(|(text, _)| message.contains(text));
    found
        .map_or(t("Something failed"), |(_, plain)| plain)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use polaris_core::Queue;

    fn row(files: &[(&str, &str)], group: Option<(&str, &str)>, paused: bool) -> Game {
        let file = |(i, &(state, message)): (usize, &(&str, &str))| File {
            id: i as i64,
            link: "https://user:secret@host.com/a".into(),
            name: format!("a.part{i}.rar"),
            size: Some(100),
            sha256: None,
            sha1: None,
            version: None,
            dir: "/x/a".into(),
            state: state.into(),
            message: (!message.is_empty()).then(|| message.into()),
        };
        let files = files.iter().enumerate().map(file).collect();
        let live = Live {
            active: [(1, (50, 10))].into(),
            ..Live::default()
        };
        let group = group.map(|(step, state)| Group::sample("/x/a", step, state));
        games(files, group.into_iter().collect(), &live, paused).remove(0)
    }

    #[test]
    fn a_download_in_parts_is_one_row() {
        let row = row(&[("done", ""), ("downloading", "")], None, false);
        assert_eq!(
            (&*row.name, &*row.status),
            ("a (2 partes)", t("Downloading"))
        );
        assert_eq!((row.progress, &*row.time_left), (0.75, "5 s"));
        assert_eq!(row.source, "host.com");
    }

    #[test]
    fn every_problem_says_what_happened() {
        let done = [("done", "")];
        for (files, group, status) in [
            (
                &[("error", "not enough space: 1 bytes left")][..],
                None,
                t("Not enough space"),
            ),
            (
                &[("pending", "no connection")],
                None,
                t("No connection, it retries on its own"),
            ),
            (
                &done,
                Some(("extract", "password needed")),
                t("Password needed"),
            ),
            (&done, Some(("detect", "done")), t("No game was found")),
            (&done, Some(("convert", "working")), t("Converting")),
            (&done, None, t("Waiting")),
        ] {
            assert_eq!(row(files, group, false).status, status);
        }
        assert_eq!(row(&[("pending", "")], None, true).status, t("Paused"));
    }

    #[test]
    fn an_empty_queue_has_no_rows() {
        let dir = std::env::temp_dir().join(format!("polaris-ui-{}", std::process::id()));
        let queue = Queue::open(&dir).unwrap();
        let rows = games(
            queue.list().unwrap(),
            queue.groups().unwrap(),
            &Live::default(),
            false,
        );
        assert!(rows.is_empty());
        drop(queue);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
