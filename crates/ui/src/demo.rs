/* =============================================================================================
 * Demo
 * ---------------------------------------------------------------------------------------------
 * Games without a name of their own and one plain cover for all, shown only with `--demo`. Extra rows
 * try long lists.
 * =========================================================================================== */

use crate::i18n::t;
use crate::{Drive, State, table::Game};
use slint::Image;

fn art(game: Game) -> Game {
    let image = |bytes: &[u8]| Image::load_from_data(bytes, None).expect("bundled image");
    Game {
        thumb: image(include_bytes!("../../../assets/ui/demo/thumb.png")),
        case: image(include_bytes!("../../../assets/ui/demo/case.webp")),
        ..game
    }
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
        art(Game {
            title_id: "FFED07A1".into(),
            speed: "148 MB/s".into(),
            time_left: "20 s".into(),
            ..queued("Game 01", 6.8, "ISO", 4, 0.62, t("Converting"))
        }),
        Game {
            speed: "96 MB/s".into(),
            time_left: "40 s".into(),
            ..queued("game-02.rar", 5.9, "RAR", 2, 0.35, t("Extracting"))
        },
        Game {
            speed: "11.4 MB/s".into(),
            time_left: "3 min".into(),
            ..queued("game-03.part1.rar", 7.3, "RAR", 1, 0.71, t("Downloading"))
        },
        Game {
            speed: "8.2 MB/s".into(),
            time_left: "7 min".into(),
            ..queued("game-04.7z", 4.4, "7Z", 1, 0.18, t("Downloading"))
        },
        art(Game {
            title_id: "FFED0E15".into(),
            time_left: "1 min".into(),
            ..queued("Game 05", 4.9, "GOD", 3, 0.8, t("Identifying"))
        }),
        art(failed(Game {
            title_id: "FFED0977".into(),
            ..queued("Game 06", 7.6, "ISO", 4, 0.0, t("Missing 3.2 GB"))
        })),
        failed(Game {
            locked: true,
            ..queued("game-07.rar", 3.7, "RAR", 2, 0.0, t("Password needed"))
        }),
        Game {
            state: State::Waiting,
            progress: -1.0,
            ..queued("game-08.zip", 5.1, "ZIP", 1, 0.0, t("Waiting"))
        },
        art(ready("Game 09", "FFED07F4", 5.4, "GOD")),
        art(ready("Game 10", "FFED0419", 7.1, "GOD")),
        art(ready("Game 11", "FFED0B31", 3.9, "XEX")),
        art(ready("Game 12", "FFED0C52", 6.2, "GOD")),
        art(copied("Game 13", "FFED0221", 6.6, "GOD")),
        art(copied("Game 14", "FFED0D08", 4.7, "GOD")),
        art(copied("Game 15", "FFED0A90", 6.9, "GOD")),
        art(owned("Game 16", "FFED0127", 2.8, "XEX")),
        art(owned("Game 17", "FFED03B7", 5.8, "GOD")),
        art(owned("Game 18", "FFED0665", 4.1, "GOD")),
        art(owned("Game 19", "FFED0982", 6.0, "GOD")),
        owned("Game 20", "FFED0E6A", 7.4, "GOD"),
        owned("Game 21", "FFED0F13", 7.0, "GOD"),
        owned("Game 22", "FFED0844", 3.2, "XEX"),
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
