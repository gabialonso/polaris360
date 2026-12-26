//! Turns the queue into the rows of the window: one per download, one per game once it is ready.

use std::collections::BTreeMap;
use std::path::Path;

use polaris_core::{File, Group};

use crate::{State, engine::Live, table::Game};

const GB: f32 = 1e9;
const UNKNOWN: &str = "Algo falló";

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
        // A link may carry a user and a password.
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
            _ => "DLC",
        },
        step: 6,
        state: if usable { State::Ready } else { State::Failed },
        status: if usable {
            "Listo para copiar"
        } else {
            "Juego incompleto"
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
                format!("{folder} ({} partes)", files.len())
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
            set(State::Paused, "En pausa");
        } else if active().next().is_some() || files.iter().any(|f| f.state == "downloading") {
            set(State::Working, "Descargando");
            if total > 0 {
                row.progress = done as f32 / total as f32;
            }
            if speed > 0 {
                row.speed = format!("{:.1} MB/s", speed as f32 / 1e6);
                row.time_left = duration(total.saturating_sub(done) / speed);
            }
        } else if files.iter().any(|file| file.message.is_some()) {
            set(State::Waiting, "Sin conexión, se reintenta solo");
        } else {
            set(State::Waiting, "En espera");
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
                    "Contraseña incorrecta"
                } else {
                    "Falta la contraseña"
                }
                .into();
            }
            "error" => {
                let status = match friendly(&message) {
                    unknown if unknown == UNKNOWN && group.step == "extract" => {
                        "No se pudo extraer: el archivo está dañado".into()
                    }
                    status => status,
                };
                set(State::Failed, &status);
                row.message = message;
            }
            "done" => {
                row.step = 3;
                row.state = State::Failed;
                row.status = "No se encontró ningún juego".into();
            }
            "working" => {
                let status = match group.step.as_str() {
                    "extract" => "Extrayendo",
                    "detect" => "Identificando el juego",
                    _ => "Convirtiendo",
                };
                set(State::Working, status);
            }
            _ if paused => set(State::Paused, "En pausa"),
            _ => set(State::Waiting, "En espera"),
        }
    } else if paused {
        set(State::Paused, "En pausa");
    } else {
        set(State::Waiting, "En espera");
    }
    row
}

fn duration(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{} min", seconds / 60),
        _ => format!("{} h {} min", seconds / 3600, seconds % 3600 / 60),
    }
}

/// What to do about an engine error, in plain words. The original is shown in the details.
pub fn friendly(message: &str) -> String {
    // What follows names files, which could contain anything.
    let message = message.split(". To start over").next().unwrap_or_default();
    let known = [
        ("not enough space", "No hay espacio suficiente"),
        ("web page", "El enlace es una página, no un archivo"),
        ("must be http", "Eso no es un enlace válido"),
        ("not a valid URL", "Eso no es un enlace válido"),
        ("spaces or control", "Eso no es un enlace válido"),
        (
            "is not a MediaFire",
            "Ese enlace de MediaFire no es de un archivo",
        ),
        (
            "is not a Pixeldrain",
            "Ese enlace de Pixeldrain no es de un archivo",
        ),
        ("Internet Archive", "Internet Archive no tiene ese archivo"),
        ("responded 404", "El archivo ya no está en el servidor"),
        ("responded 410", "El archivo ya no está en el servidor"),
        ("responded 403", "El servidor no deja bajar el archivo"),
        ("could not connect", "No se pudo conectar con el servidor"),
        ("no connection", "Sin conexión a internet"),
        (
            "changed on the server",
            "El archivo cambió: tocá Reintentar para bajarlo de nuevo",
        ),
        ("truncated ISO", "El ISO está dañado o incompleto"),
        ("invalid ISO", "El ISO está dañado o incompleto"),
        ("corrupt ISO", "El ISO está dañado o incompleto"),
        (
            "support resuming",
            "El servidor no permite seguir una descarga cortada: tocá Reintentar",
        ),
        (
            "expected ",
            "Lo que se bajó no es el archivo: tocá Reintentar",
        ),
        ("another Polaris", "Polaris ya está abierto en otra ventana"),
        (
            "could not run",
            "Falta instalar un programa (aria2, 7zip o unar)",
        ),
        ("missing part", "Falta una parte del archivo"),
        ("default.x", "El juego está dañado o incompleto"),
        (
            "disconnected",
            "El USB se desconectó. Volvé a conectarlo y copiá otra vez: sigue donde quedó",
        ),
        ("no longer connected", "El USB ya no está conectado"),
        (
            "already exists and is different",
            "En el USB ya hay algo distinto con ese nombre; no se tocó",
        ),
        (
            "4 GiB or larger",
            "Tiene un archivo demasiado grande para FAT32. En Ajustes, elegí convertir a GOD",
        ),
        ("read-only", "El USB está protegido contra escritura"),
        (
            "does not match the source",
            "El USB guardó mal los datos: puede estar fallando",
        ),
        ("copy cancelled", "Copia cancelada"),
    ];
    let found = known.iter().find(|(text, _)| message.contains(text));
    found.map_or(UNKNOWN, |(_, plain)| plain).into()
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
        assert_eq!((&*row.name, &*row.status), ("a (2 partes)", "Descargando"));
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
                "No hay espacio suficiente",
            ),
            (
                &[("pending", "no connection")],
                None,
                "Sin conexión, se reintenta solo",
            ),
            (
                &done,
                Some(("extract", "password needed")),
                "Falta la contraseña",
            ),
            (
                &done,
                Some(("detect", "done")),
                "No se encontró ningún juego",
            ),
            (&done, Some(("convert", "working")), "Convirtiendo"),
            (&done, None, "En espera"),
        ] {
            assert_eq!(row(files, group, false).status, status);
        }
        assert_eq!(row(&[("pending", "")], None, true).status, "En pausa");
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
        std::fs::remove_dir_all(dir).unwrap();
    }
}
