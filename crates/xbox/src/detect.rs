/* =============================================================================================
 * Detection
 * ---------------------------------------------------------------------------------------------
 * Finds games and containers by content, without following links. Files that cannot be read or
 * are corrupt are skipped.
 * =========================================================================================== */

use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use anyhow::{Context, ensure};
use iso2god::executable::TitleExecutionInfo;
use iso2god::game_list::find_title_by_id;
use iso2god::god::ContentType;

use crate::xdvdfs::Volume;

const MAX_DEPTH: u32 = 32;

/* =============================================================================================
 * What was found
 * ---------------------------------------------------------------------------------------------
 * The path is the ISO, the folder of the executable or the header of the container. Original
 * Xbox games have no MediaID.
 * =========================================================================================== */

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Iso,
    XexFolder,
    XbeFolder,
    God,
    Stfs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detected {
    pub kind: Kind,
    pub path: PathBuf,
    pub title_id: u32,
    pub media_id: u32,
    pub name: Option<String>,
    pub content_type: Option<u32>,
}

pub fn detect(dir: &Path) -> anyhow::Result<Vec<Detected>> {
    fs::read_dir(dir).with_context(|| format!("could not read {}", dir.display()))?;
    let mut found = Vec::new();
    let mut pending = vec![(dir.to_path_buf(), 0)];
    while let Some((dir, depth)) = pending.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let (mut files, mut dirs) = (Vec::new(), Vec::new());
        for entry in entries.flatten() {
            match entry.file_type() {
                Ok(kind) if kind.is_file() => files.push(entry.path()),
                Ok(kind) if kind.is_dir() => dirs.push(entry.path()),
                _ => {}
            }
        }

        if let Some(game) = executable_folder(&dir, &files) {
            found.push(game);
            continue;
        }
        for file in files {
            if let Ok(item) = read_container(&file).or_else(|_| read_iso(&file)) {
                if item.kind == Kind::God {
                    let data = data_dir(&file);
                    dirs.retain(|dir| *dir != data);
                }
                found.push(item);
            }
        }
        if depth < MAX_DEPTH {
            pending.extend(dirs.into_iter().map(|dir| (dir, depth + 1)));
        }
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(found)
}

fn executable_folder(dir: &Path, files: &[PathBuf]) -> Option<Detected> {
    type ReadInfo = fn(&mut BufReader<File>) -> anyhow::Result<TitleExecutionInfo>;
    let kinds: [(&str, Kind, ReadInfo); 2] = [
        ("default.xex", Kind::XexFolder, crate::read_xex),
        ("default.xbe", Kind::XbeFolder, crate::read_xbe),
    ];
    kinds.into_iter().find_map(|(name, kind, read)| {
        files
            .iter()
            .filter(|file| {
                file.file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case(name))
            })
            .find_map(|file| read(&mut BufReader::new(File::open(file).ok()?)).ok())
            .map(|info| from_executable(kind, dir, &info))
    })
}

fn read_iso(path: &Path) -> anyhow::Result<Detected> {
    let title = crate::read_title(&Volume::open(path)?)?;
    Ok(from_executable(Kind::Iso, path, &title.execution_info))
}

fn from_executable(kind: Kind, path: &Path, info: &TitleExecutionInfo) -> Detected {
    Detected {
        kind,
        path: path.to_path_buf(),
        title_id: info.title_id,
        media_id: info.media_id,
        name: find_title_by_id(info.title_id),
        content_type: None,
    }
}

/* =============================================================================================
 * CON, LIVE and PIRS containers
 * ---------------------------------------------------------------------------------------------
 * Offsets from https://free60.org/System-Software/Formats/STFS/; those of the type, MediaID,
 * TitleID and names match `con_header.rs` in iso2god. The metadata version rules out files that
 * merely start with the same magic; title updates carry version 0.
 * =========================================================================================== */

fn read_container(path: &Path) -> anyhow::Result<Detected> {
    let mut header = [0; 0x1711];
    let mut file = File::open(path)?;
    file.read_exact(&mut header[..4])?;
    ensure!(
        matches!(&header[..4], b"CON " | b"LIVE" | b"PIRS"),
        "not a container"
    );
    file.read_exact(&mut header[4..])?;

    let word = |at: usize| u32::from_be_bytes(std::array::from_fn(|i| header[at + i]));
    let content_type = word(0x344);
    ensure!(
        matches!((word(0x348), content_type), (1 | 2, _) | (0, 0xB0000)),
        "invalid header"
    );
    let title_id = word(0x360);
    let is_god = [ContentType::GamesOnDemand, ContentType::XboxOriginal]
        .iter()
        .any(|kind| *kind as u32 == content_type)
        && fs::symlink_metadata(data_dir(path)).is_ok_and(|data| data.is_dir());

    Ok(Detected {
        kind: if is_god { Kind::God } else { Kind::Stfs },
        path: path.to_path_buf(),
        title_id,
        media_id: word(0x354),
        name: utf16_be(&header[0x411..0x511])
            .or_else(|| utf16_be(&header[0x1691..0x1711]))
            .or_else(|| find_title_by_id(title_id)),
        content_type: Some(content_type),
    })
}

fn data_dir(header: &Path) -> PathBuf {
    let mut path = header.as_os_str().to_owned();
    path.push(".data");
    path.into()
}

fn utf16_be(bytes: &[u8]) -> Option<String> {
    let units: Vec<u16> = bytes
        .as_chunks()
        .0
        .iter()
        .map(|pair| u16::from_be_bytes(*pair))
        .take_while(|unit| *unit != 0)
        .collect();
    let text: String = String::from_utf16_lossy(&units)
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}
