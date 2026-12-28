/* =============================================================================================
 * Places on the drive
 * ---------------------------------------------------------------------------------------------
 * Where each game and cover goes, following the layout Aurora scans.
 * =========================================================================================== */

use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};

use crate::Game;

/* =============================================================================================
 * Destinations
 * ---------------------------------------------------------------------------------------------
 * Names are cut to 42 characters, the limit of FATX, the file system of the console. The header
 * of a container goes last: without it the console ignores an unfinished copy. Covers go next
 * to each other, to be installed by hand.
 * =========================================================================================== */

const MAX_NAME: usize = 42;

pub fn destinations(game: &Game, group: &str) -> Result<Vec<(PathBuf, PathBuf)>> {
    let file_name = game.path.file_name().context("the game has no name")?;
    match game.kind.as_str() {
        "XEX folder" | "XBE folder (original Xbox)" => {
            let name = folder_name(game.name.as_deref().unwrap_or(group));
            Ok(vec![(game.path.clone(), Path::new("Games").join(name))])
        }
        kind if kind == "GOD" || kind.starts_with("STFS") => {
            let mut content = [0; 4];
            File::open(&game.path)
                .and_then(|mut file| {
                    file.seek(SeekFrom::Start(0x344))?;
                    file.read_exact(&mut content)
                })
                .with_context(|| format!("could not read {}", game.path.display()))?;
            let to = PathBuf::from(format!(
                "Content/0000000000000000/{:08X}/{:08X}",
                game.title_id,
                u32::from_be_bytes(content)
            ))
            .join(file_name);
            let data = |path: &Path| {
                let mut path = path.as_os_str().to_owned();
                path.push(".data");
                PathBuf::from(path)
            };
            let mut parts = vec![(game.path.clone(), to.clone())];
            if kind == "GOD" {
                parts.insert(0, (data(&game.path), data(&to)));
            }
            Ok(parts)
        }
        kind => bail!("the console cannot run this: {kind}"),
    }
}

pub fn cover_destination(game: &Game, group: &str) -> PathBuf {
    let id = format!("{:08X}", game.title_id);
    let name = folder_name(game.name.as_deref().unwrap_or(group));
    let name: String = name.chars().take(MAX_NAME - 11).collect();
    PathBuf::from(format!("Caratulas/{} ({id})/GC{id}.asset", name.trim_end()))
}

/* =============================================================================================
 * What is already there
 * ---------------------------------------------------------------------------------------------
 * Compared by name and size, not by content.
 * =========================================================================================== */

pub fn is_on(parts: &[(PathBuf, PathBuf)], root: &Path) -> bool {
    parts.iter().all(|(from, to)| same(from, &root.join(to)))
}

fn same(from: &Path, to: &Path) -> bool {
    let (Ok(a), Ok(b)) = (fs::metadata(from), fs::metadata(to)) else {
        return false;
    };
    if !a.is_dir() {
        return b.is_file() && a.len() == b.len();
    }
    let inside = |entry: fs::DirEntry| same(&entry.path(), &to.join(entry.file_name()));
    b.is_dir() && fs::read_dir(from).is_ok_and(|mut dir| dir.all(|entry| entry.is_ok_and(inside)))
}

fn folder_name(name: &str) -> String {
    let valid = |c: &char| !c.is_control() && !"<>:\"/\\|?*".contains(*c);
    let name: String = name.chars().filter(valid).take(MAX_NAME).collect();
    match name.trim().trim_end_matches(['.', ' ']) {
        "" => "Game".into(),
        name => name.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::TempDir;

    fn game(path: PathBuf, kind: &str, name: Option<&str>) -> Game {
        Game {
            path,
            kind: kind.into(),
            name: name.map(Into::into),
            title_id: 0xFFED_0001,
            media_id: 0,
        }
    }

    #[test]
    fn a_god_goes_to_content_with_its_header_last() {
        let tmp = TempDir::new();
        let header = tmp.0.join("1234ABCD");
        let mut bytes = vec![0; 0x400];
        bytes[0x344..0x348].copy_from_slice(&0x7000u32.to_be_bytes());
        fs::write(&header, bytes).unwrap();
        fs::create_dir(tmp.0.join("1234ABCD.data")).unwrap();
        fs::write(tmp.0.join("1234ABCD.data/Data0000"), "data").unwrap();

        let parts = destinations(&game(header, "GOD", None), "x").unwrap();
        let base = Path::new("Content/0000000000000000/FFED0001/00007000");
        let to: Vec<_> = parts.iter().map(|(_, to)| to.clone()).collect();
        assert_eq!(to, [base.join("1234ABCD.data"), base.join("1234ABCD")]);

        let usb = tmp.0.join("usb");
        assert!(!is_on(&parts, &usb));
        fs::create_dir_all(usb.join(&to[0])).unwrap();
        fs::copy(&parts[1].0, usb.join(&to[1])).unwrap();
        assert!(!is_on(&parts, &usb), "a part is missing");
        fs::write(usb.join(&to[0]).join("Data0000"), "data").unwrap();
        assert!(is_on(&parts, &usb));
    }

    #[test]
    fn folders_get_a_name_the_drive_accepts() {
        let long = "x".repeat(50);
        for (name, folder) in [
            (Some("Game: The \"Return\"?. "), "Game The Return"),
            (Some("../.."), "Game"),
            (Some(&*long), &long[..42]),
            (None, "group"),
        ] {
            let game = game("/tmp/extracted".into(), "XEX folder", name);
            let parts = destinations(&game, "group").unwrap();
            assert_eq!(parts[0].1, Path::new("Games").join(folder));
        }
        let iso = game("/tmp/a.iso".into(), "ISO", None);
        assert!(destinations(&iso, "group").is_err());
    }
}
