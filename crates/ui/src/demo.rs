/* =============================================================================================
 * Demo
 * ---------------------------------------------------------------------------------------------
 * Invented games with invented art, shown only with `--demo`. Extra rows try long lists.
 * =========================================================================================== */

use crate::i18n::t;
use crate::{Drive, State, table::Game};
use slint::Image;

macro_rules! art {
    ($game:expr, $file:literal) => {
        Game {
            thumb: Image::load_from_data(
                include_bytes!(concat!("../../../assets/ui/demo/", $file, ".jpg")),
                Some("jpg"),
            )
            .expect("bundled image"),
            case: Image::load_from_data(
                include_bytes!(concat!("../../../assets/ui/demo/", $file, ".webp")),
                None,
            )
            .expect("bundled image"),
            ..$game
        }
    };
}

pub fn games(extra: usize) -> Vec<Game> {
    let queued = |name: &str, size, format, step, progress, status: &str| Game {
        name: name.into(),
        dir: name.into(),
        size,
        format,
        step,
        progress,
        status: status.into(),
        source: "mediafire.com".into(),
        in_queue: true,
        ..Game::default()
    };
    let owned = |name: &str, id: &str, size, format| Game {
        name: name.into(),
        dir: name.into(),
        title_id: id.into(),
        size,
        format,
        progress: -1.0,
        step: 6,
        state: State::Ready,
        status: t("Ready to copy").into(),
        in_library: true,
        ..Game::default()
    };
    let ready = |name, id, size, format| Game {
        in_queue: true,
        ..owned(name, id, size, format)
    };
    let copied = |name, id, size, format| Game {
        on_usb: true,
        ..owned(name, id, size, format)
    };
    let failed = |game| Game {
        state: State::Failed,
        progress: -1.0,
        ..game
    };

    let mut games = vec![
        art!(
            Game {
                title_id: "FFED07A1".into(),
                speed: "148 MB/s".into(),
                time_left: "20 s".into(),
                ..queued("Gravel 40", 6.8, "ISO", 4, 0.62, t("Converting"))
            },
            "gravel-40"
        ),
        Game {
            speed: "96 MB/s".into(),
            time_left: "40 s".into(),
            ..queued("Green_Delta.rar", 5.9, "RAR", 2, 0.35, t("Extracting"))
        },
        Game {
            speed: "11.4 MB/s".into(),
            time_left: "3 min".into(),
            ..queued(
                "North_Harbor.part1.rar",
                7.3,
                "RAR",
                1,
                0.71,
                t("Downloading"),
            )
        },
        Game {
            speed: "8.2 MB/s".into(),
            time_left: "7 min".into(),
            ..queued("Dry_Valley.7z", 4.4, "7Z", 1, 0.18, t("Downloading"))
        },
        art!(
            Game {
                title_id: "FFED0E15".into(),
                time_left: "1 min".into(),
                ..queued("Sunken Light", 4.9, "GOD", 3, 0.8, t("Identifying"))
            },
            "sunken-light"
        ),
        art!(
            failed(Game {
                title_id: "FFED0977".into(),
                ..queued("Orbit Nine", 7.6, "ISO", 4, 0.0, t("Missing 3.2 GB"))
            }),
            "orbit-nine"
        ),
        failed(Game {
            locked: true,
            ..queued("Quiet_Island.rar", 3.7, "RAR", 2, 0.0, t("Password needed"))
        }),
        Game {
            state: State::Waiting,
            progress: -1.0,
            ..queued("Moon_Track.zip", 5.1, "ZIP", 1, 0.0, t("Waiting"))
        },
        art!(
            ready("Night Workshop", "FFED07F4", 5.4, "GOD"),
            "night-workshop"
        ),
        art!(ready("Red Condor", "FFED0419", 7.1, "GOD"), "red-condor"),
        art!(
            ready("Eastern Mist", "FFED0B31", 3.9, "XEX"),
            "eastern-mist"
        ),
        art!(
            ready("Cobalt South", "FFED0C52", 6.2, "GOD"),
            "cobalt-south"
        ),
        art!(
            copied("Southern Sky", "FFED0221", 6.6, "GOD"),
            "southern-sky"
        ),
        art!(copied("Blue Deep", "FFED0D08", 4.7, "GOD"), "blue-deep"),
        art!(
            copied("Endless Salt Flat", "FFED0A90", 6.9, "GOD"),
            "endless-salt-flat"
        ),
        art!(owned("Old Fog", "FFED0127", 2.8, "XEX"), "old-fog"),
        art!(
            owned("Southern Railway", "FFED03B7", 5.8, "GOD"),
            "southern-railway"
        ),
        art!(owned("White Wind", "FFED0665", 4.1, "GOD"), "white-wind"),
        art!(owned("Grey Fox", "FFED0982", 6.0, "GOD"), "grey-fox"),
        owned("The Deep Mine", "FFED0E6A", 7.4, "GOD"),
        owned("Last Beacon", "FFED0F13", 7.0, "GOD"),
        owned("Free Zone", "FFED0844", 3.2, "XEX"),
    ];
    for i in 0..extra {
        let game = Game {
            in_queue: true,
            in_library: true,
            ..games[i % 22].clone()
        };
        games.push(Game {
            name: format!("{} {}", game.name, i + 1),
            ..game
        });
    }
    games
}

pub fn drives() -> Vec<Drive> {
    vec![
        Drive {
            name: "GAMES".into(),
            capacity: 64.0,
            free: 41.0,
            mounted: true,
            ..Drive::default()
        },
        Drive {
            name: "BACKUP".into(),
            problem: t("Must be FAT32").into(),
            ..Drive::default()
        },
    ]
}
