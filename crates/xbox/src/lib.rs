/* =============================================================================================
 * ISO conversion
 * ---------------------------------------------------------------------------------------------
 * To GOD or to a folder. Orchestration ported from iso2god-rs (MIT), Copyright (c) 2023 Ilia
 * Pozdnyakov, https://github.com/iliazeus/iso2god-rs. Full license in `LICENSE-iso2god`.
 * =========================================================================================== */

mod detect;
mod xdvdfs;
pub use detect::{Detected, Kind, detect};

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, bail, ensure};
use iso2god::executable::{TitleExecutionInfo, TitleInfo, xbe::XbeHeader, xex::XexHeader};
use iso2god::{game_list, god};
use xdvdfs::{Entry, Volume};

/* =============================================================================================
 * Conversions
 * ---------------------------------------------------------------------------------------------
 * Always into a folder that did not exist; if one fails midway, what it wrote stays there. A
 * GOD is `<TitleID>/<type>/<MediaID>`. The files of an ISO never add up to more than its size.
 * =========================================================================================== */

const MAX_XEX_FIELDS: u32 = 1024;

pub fn iso_to_god(iso: &Path, out_dir: &Path) -> anyhow::Result<PathBuf> {
    let (volume, title, _) = open_game(iso)?;
    in_new_folder(out_dir, || write_god(&volume, &title, out_dir))
}

pub fn iso_to_xex(iso: &Path, out_dir: &Path) -> anyhow::Result<PathBuf> {
    let (volume, _, entries) = open_game(iso)?;
    xdvdfs::check_names(&entries)?;
    let files = entries.iter().filter(|e| !e.is_dir);
    let total: u64 = files.map(|e| e.data.size as u64).sum();
    ensure!(
        total <= volume.len,
        "corrupt ISO: its files are larger than the ISO"
    );
    in_new_folder(out_dir, || {
        for (index, entry) in entries.iter().enumerate() {
            let path = out_dir.join(xdvdfs::path(&entries, index));
            write_entry(&volume, entry, &path)
                .with_context(|| format!("error writing {}", path.display()))?;
        }
        Ok(out_dir.to_path_buf())
    })
}

fn open_game(iso: &Path) -> anyhow::Result<(Volume, TitleInfo, Vec<Entry>)> {
    let volume = Volume::open(iso)?;
    let entries = volume.entries().context("invalid ISO")?;
    let title = read_title(&volume).context("invalid executable in the ISO")?;
    Ok((volume, title, entries))
}

fn in_new_folder(
    dir: &Path,
    write: impl FnOnce() -> anyhow::Result<PathBuf>,
) -> anyhow::Result<PathBuf> {
    fs::create_dir(dir)
        .with_context(|| format!("could not create {} as a new folder", dir.display()))?;
    write().with_context(|| {
        format!(
            "conversion failed; {} is incomplete and can be deleted by hand",
            dir.display()
        )
    })
}

fn write_entry(volume: &Volume, entry: &Entry, path: &Path) -> anyhow::Result<()> {
    if entry.is_dir {
        return Ok(fs::create_dir(path)?);
    }
    let mut file = File::create_new(path)?;
    let size = entry.data.size as u64;
    let copied = io::copy(&mut volume.reader(entry.data)?.take(size), &mut file)?;
    ensure!(copied == size, "the ISO ended early");
    Ok(())
}

/* =============================================================================================
 * Writing a GOD
 * ---------------------------------------------------------------------------------------------
 * Each part stores the hash of the next one, so they are linked from the end. Known limit: the
 * padding at the end is not trimmed, so a GOD is as large as its ISO; trim it once a trimmed
 * one has been checked on a console.
 * =========================================================================================== */

fn write_god(volume: &Volume, title: &TitleInfo, out_dir: &Path) -> anyhow::Result<PathBuf> {
    let exe_info = &title.execution_info;
    let block_count = volume.len.div_ceil(god::BLOCK_SIZE);
    let part_count = block_count.div_ceil(god::BLOCKS_PER_PART);

    let layout = god::FileLayout::new(out_dir, exe_info, title.content_type);
    fs::create_dir_all(layout.data_dir_path())?;

    let mut parts = Vec::new();
    for index in 0..part_count {
        let mut part = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(layout.part_file_path(index))?;
        let mut source = &volume.file;
        source.seek(SeekFrom::Start(volume.root_offset))?;
        god::write_part(source, index, &mut part)
            .with_context(|| format!("error writing part {index}"))?;
        parts.push(part);
    }

    let mut next_hash = None;
    let mut parts_size = 0;
    for part in parts.iter_mut().rev() {
        parts_size += part.metadata()?.len();
        part.rewind()?;
        let mut mht = god::HashList::read(&mut *part)?;
        if let Some(hash) = next_hash {
            mht.add_hash(&hash);
            part.rewind()?;
            mht.write(part)?;
        }
        next_hash = Some(mht.digest());
    }
    let mht_hash = next_hash.context("ISO has no data")?;

    let mut header = god::ConHeaderBuilder::new()
        .with_execution_info(exe_info)
        .with_block_counts(block_count as u32, 0)
        .with_data_parts_info(part_count as u32, parts_size)
        .with_content_type(title.content_type)
        .with_mht_hash(&mht_hash);
    if let Some(name) = game_list::find_title_by_id(exe_info.title_id) {
        header = header.with_game_title(&name);
    }

    let header_path = layout.con_header_file_path();
    File::create_new(&header_path)?.write_all(&header.finalize())?;
    Ok(header_path)
}

/* =============================================================================================
 * Executables
 * ---------------------------------------------------------------------------------------------
 * What iso2god does not check: it walks every declared field, even if there are billions, and
 * subtracts addresses that may overflow. A real XEX has a few dozen fields.
 * =========================================================================================== */

fn read_title(volume: &Volume) -> anyhow::Result<TitleInfo> {
    if let Some(xex) = volume.root_file("default.xex")? {
        return Ok(TitleInfo {
            content_type: god::ContentType::GamesOnDemand,
            execution_info: read_xex(&mut volume.reader(xex)?)?,
        });
    }
    let Some(xbe) = volume.root_file("default.xbe")? else {
        bail!("no default.xex or default.xbe found");
    };
    Ok(TitleInfo {
        content_type: god::ContentType::XboxOriginal,
        execution_info: read_xbe(&mut volume.reader(xbe)?)?,
    })
}

fn read_xex<R: Read + Seek>(reader: &mut R) -> anyhow::Result<TitleExecutionInfo> {
    let start = reader.stream_position()?;
    let mut header = [0; 0x18];
    reader
        .read_exact(&mut header)
        .context("truncated default.xex")?;
    let fields = u32::from_be_bytes(std::array::from_fn(|i| header[0x14 + i]));
    ensure!(
        &header[..4] == b"XEX2" && fields <= MAX_XEX_FIELDS,
        "corrupt default.xex"
    );
    reader.seek(SeekFrom::Start(start))?;
    let info = XexHeader::read(reader)?.fields.execution_info;
    info.context("default.xex has no TitleID")
}

fn read_xbe<R: Read + Seek>(reader: &mut R) -> anyhow::Result<TitleExecutionInfo> {
    let start = reader.stream_position()?;
    let mut header = [0; 0x11c];
    reader
        .read_exact(&mut header)
        .context("truncated default.xbe")?;
    let word = |at: usize| u32::from_le_bytes(std::array::from_fn(|i| header[at + i]));
    ensure!(word(0x118) >= word(0x104), "corrupt default.xbe");
    reader.seek(SeekFrom::Start(start))?;
    let info = XbeHeader::read(reader)?.fields.execution_info;
    info.context("default.xbe has no TitleID")
}
