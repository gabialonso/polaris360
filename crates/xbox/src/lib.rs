//! Orchestration ported from iso2god-rs (MIT), Copyright (c) 2023 Ilia Pozdnyakov.
//! <https://github.com/iliazeus/iso2god-rs>. Full license in `LICENSE-iso2god`.

mod detect;
pub use detect::{Detected, Kind, detect};

use std::fs::{self, File};
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, ensure};
use iso2god::executable::{TitleExecutionInfo, TitleInfo, xbe::XbeHeader, xex::XexHeader};
use iso2god::iso::{IsoReader, SECTOR_SIZE, VolumeDescriptor};
use iso2god::{game_list, god};

// Generous limits: 360 paths top out around 260 characters and a disc holds thousands of files;
// a 1 MiB table is over 20,000 files in a single folder.
const MAX_DIR_DEPTH: u32 = 64;
const MAX_TABLE_SIZE: u32 = 1 << 20;
const MAX_ENTRY_READS: u32 = 1_000_000;
// A real XEX has a few dozen fields.
const MAX_XEX_FIELDS: u32 = 1024;

/// Returns the path of the GOD header: `<out_dir>/<TitleID>/<type>/<MediaID>`.
///
/// `out_dir` must not exist. If the conversion fails midway, partial output stays there.
pub fn iso_to_god(iso: &Path, out_dir: &Path) -> anyhow::Result<PathBuf> {
    let source = File::open(iso).context("could not open the ISO")?;
    let source_len = source.metadata()?.len();

    let mut image = open_image(iso).context("invalid ISO")?;
    let title = read_title(&mut image).context("invalid executable in the ISO")?;

    let root_offset = image.volume_descriptor.root_offset;
    let used_end = root_offset + image.get_max_used_prefix_size();
    ensure!(
        source_len >= used_end,
        "truncated ISO: it has {source_len} bytes and needs {used_end}"
    );
    // shortcut: trailing padding is not trimmed because iso2god skips the entries that follow an
    // empty file, which could lose data; trim once it reads those directories correctly.
    let data_size = source_len - root_offset;

    fs::create_dir(out_dir)
        .with_context(|| format!("could not create {} as a new folder", out_dir.display()))?;
    write_god(source, root_offset, data_size, &title, out_dir).with_context(|| {
        format!(
            "conversion failed; {} is incomplete and can be deleted by hand",
            out_dir.display()
        )
    })
}

fn write_god(
    mut source: File,
    root_offset: u64,
    data_size: u64,
    title: &TitleInfo,
    out_dir: &Path,
) -> anyhow::Result<PathBuf> {
    let exe_info = &title.execution_info;
    let block_count = data_size.div_ceil(god::BLOCK_SIZE);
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
        source.seek(SeekFrom::Start(root_offset))?;
        god::write_part(&source, index, &mut part)
            .with_context(|| format!("error writing part {index}"))?;
        parts.push(part);
    }

    // Each part stores the hash of the next one, so walk them from the end.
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

fn open_image(iso: &Path) -> anyhow::Result<IsoReader<BufReader<File>>> {
    let mut reader = BufReader::new(File::open(iso)?);
    check_directories(&mut reader)?;
    IsoReader::read(reader)
}

fn read_title<R: Read + Seek>(image: &mut IsoReader<R>) -> anyhow::Result<TitleInfo> {
    if let Some(xex) = image.get_entry(&"\\default.xex".into())? {
        return Ok(TitleInfo {
            content_type: god::ContentType::GamesOnDemand,
            execution_info: read_xex(xex)?,
        });
    }
    let xbe = image.get_entry(&"\\default.xbe".into())?.context(
        "no default.xex or default.xbe found; \
         if there is one, it may be hidden behind an empty file",
    )?;
    Ok(TitleInfo {
        content_type: god::ContentType::XboxOriginal,
        execution_info: read_xbe(xbe)?,
    })
}

fn read_xex<R: Read + Seek>(reader: &mut R) -> anyhow::Result<TitleExecutionInfo> {
    let start = reader.stream_position()?;
    let mut header = [0; 0x18];
    reader
        .read_exact(&mut header)
        .context("truncated default.xex")?;
    let fields = u32::from_be_bytes(std::array::from_fn(|i| header[0x14 + i]));
    // iso2god walks every declared field, even if there are billions.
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
    // iso2god subtracts these addresses unchecked and panics in debug builds.
    ensure!(word(0x118) >= word(0x104), "corrupt default.xbe");
    reader.seek(SeekFrom::Start(start))?;
    let info = XbeHeader::read(reader)?.fields.execution_info;
    info.context("default.xbe has no TitleID")
}

/// `iso2god` reads directories recursively and without limits, so a hostile ISO exhausts the stack
/// or memory. This does the same reads, repeated ones included, but iteratively and bounded.
fn check_directories<R: Read + Seek>(reader: &mut R) -> anyhow::Result<()> {
    let volume = VolumeDescriptor::read(&mut *reader)?;
    let mut pending = vec![(volume.root_directory_sector, volume.root_directory_size, 1)];
    let mut reads = 0;
    while let Some((sector, size, depth)) = pending.pop() {
        ensure!(depth <= MAX_DIR_DEPTH, "directories nested too deeply");
        ensure!(size <= MAX_TABLE_SIZE, "directory table too large");
        for index in 0..size.div_ceil(SECTOR_SIZE as u32) {
            let position = (sector as u64 + index as u64) * SECTOR_SIZE;
            reader.seek(SeekFrom::Start(volume.root_offset + position))?;
            loop {
                reads += 1;
                ensure!(reads <= MAX_ENTRY_READS, "too many directory entries");
                let mut links = [0; 4];
                reader.read_exact(&mut links)?;
                if links[..2] == [0xff; 2] || links[2..] == [0xff; 2] {
                    break;
                }
                let mut entry = [0; 10];
                reader.read_exact(&mut entry)?;
                let word = |at: usize| u32::from_le_bytes(std::array::from_fn(|i| entry[at + i]));
                let (entry_sector, entry_size) = (word(0), word(4));
                if entry_size == 0 {
                    break;
                }
                // Name plus padding to a multiple of 4; the entry header is 14 bytes.
                let rest = (14 + entry[9] as usize).next_multiple_of(4) - 14;
                reader.read_exact(&mut [0; 258][..rest])?;
                if entry[8] & 0x10 != 0 {
                    pending.push((entry_sector, entry_size, depth + 1));
                }
            }
        }
    }
    Ok(())
}
