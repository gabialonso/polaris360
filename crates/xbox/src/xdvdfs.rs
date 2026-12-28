/* =============================================================================================
 * XDVDFS, the file system of Xbox discs
 * ---------------------------------------------------------------------------------------------
 * Volume descriptor: https://xboxdevwiki.net/XDVDFS
 * Directory entries, as `traverse_xiso` reads them in https://github.com/XboxDev/extract-xiso,
 * little-endian:
 *
 *  Offset  Size  Field
 *  0       2     Left child, in 4-byte units from the start of the table; 0 if none
 *  2       2     Right child, same units
 *  4       4     First sector of the data, from the start of the partition
 *  8       4     Size in bytes
 *  12      1     Attributes; 0x10 is a directory
 *  13      1     Name length
 *  14      n     Name
 *
 * An empty directory has size 0 or a table filled with 0xFF.
 * =========================================================================================== */

use std::collections::HashSet;
use std::fs::File;
use std::io::{self, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use anyhow::{Context, ensure};
use iso2god::iso::{SECTOR_SIZE, VolumeDescriptor};

/* =============================================================================================
 * Volume and entries
 * ---------------------------------------------------------------------------------------------
 * The limits are generous: paths of the 360 top out around 260 characters and a disc holds
 * thousands of files. An empty file may point anywhere.
 * =========================================================================================== */

const MAX_DEPTH: u32 = 64;
const MAX_ENTRIES: usize = 100_000;

pub struct Volume {
    pub file: File,
    pub root_offset: u64,
    pub len: u64,
    root: Extent,
}

#[derive(Clone, Copy)]
pub struct Extent {
    sector: u32,
    pub size: u32,
}

impl Extent {
    fn start(self) -> u64 {
        self.sector as u64 * SECTOR_SIZE
    }

    fn end(self) -> u64 {
        if self.size == 0 {
            return 0;
        }
        self.start() + self.size as u64
    }
}

pub struct Entry {
    pub parent: Option<usize>,
    pub name: Vec<u8>,
    pub is_dir: bool,
    pub data: Extent,
    depth: u32,
}

/* =============================================================================================
 * Reading the tree
 * ---------------------------------------------------------------------------------------------
 * Each folder comes before its contents, and an ISO that does not hold all their data is
 * refused. On Windows reading at a position moves the cursor of the file, so `reader` always
 * places it again and does not stop at the end of the data.
 * =========================================================================================== */

impl Volume {
    pub fn open(iso: &Path) -> anyhow::Result<Volume> {
        let mut file = File::open(iso).context("could not open the ISO")?;
        let descriptor = VolumeDescriptor::read(&mut file).context("invalid ISO")?;
        Ok(Volume {
            file,
            root_offset: descriptor.root_offset,
            len: descriptor.volume_size,
            root: Extent {
                sector: descriptor.root_directory_sector,
                size: descriptor.root_directory_size,
            },
        })
    }

    pub fn reader(&self, data: Extent) -> anyhow::Result<BufReader<&File>> {
        let mut file = &self.file;
        file.seek(SeekFrom::Start(self.root_offset + data.start()))?;
        Ok(BufReader::new(file))
    }

    pub fn root_file(&self, name: &str) -> anyhow::Result<Option<Extent>> {
        let mut entries = Vec::new();
        self.read_dir(self.root, None, 1, &mut entries)?;
        let found = entries
            .iter()
            .find(|e| !e.is_dir && e.name.eq_ignore_ascii_case(name.as_bytes()));
        Ok(found.map(|e| e.data))
    }

    pub fn entries(&self) -> anyhow::Result<Vec<Entry>> {
        let mut entries = Vec::new();
        self.read_dir(self.root, None, 1, &mut entries)?;
        let mut next = 0;
        while let Some(entry) = entries.get(next) {
            if entry.is_dir {
                let (data, depth) = (entry.data, entry.depth + 1);
                ensure!(depth <= MAX_DEPTH, "directories nested too deeply");
                self.read_dir(data, Some(next), depth, &mut entries)?;
            }
            next += 1;
        }

        let ends = entries.iter().map(|e| e.data.end());
        let needed = ends.fold(self.root.end(), u64::max);
        ensure!(
            needed <= self.len,
            "truncated ISO: it has {} bytes and needs {}",
            self.root_offset + self.len,
            self.root_offset + needed
        );
        Ok(entries)
    }

    fn read_dir(
        &self,
        table: Extent,
        parent: Option<usize>,
        depth: u32,
        entries: &mut Vec<Entry>,
    ) -> anyhow::Result<()> {
        if table.size == 0 {
            return Ok(());
        }
        let mut pending = vec![0];
        let mut seen = HashSet::from([0]);
        while let Some(offset) = pending.pop() {
            let mut header = [0; 14];
            self.read_table(table, offset, &mut header)?;
            if header[..4] == [0xff; 4] {
                ensure!(offset == 0, "corrupt directory table");
                return Ok(());
            }
            ensure!(entries.len() < MAX_ENTRIES, "too many directory entries");
            for link in [[header[0], header[1]], [header[2], header[3]]] {
                let child = u16::from_le_bytes(link) as u64 * 4;
                if child != 0 {
                    ensure!(seen.insert(child), "directory entries form a loop");
                    pending.push(child);
                }
            }
            let mut name = vec![0; header[13] as usize];
            self.read_table(table, offset + 14, &mut name)?;
            let word = |at: usize| u32::from_le_bytes(std::array::from_fn(|i| header[at + i]));
            entries.push(Entry {
                parent,
                name,
                is_dir: header[12] & 0x10 != 0,
                data: Extent {
                    sector: word(4),
                    size: word(8),
                },
                depth,
            });
        }
        Ok(())
    }

    fn read_table(&self, table: Extent, offset: u64, buf: &mut [u8]) -> anyhow::Result<()> {
        ensure!(
            offset + buf.len() as u64 <= table.size as u64,
            "corrupt directory table"
        );
        let position = self.root_offset + table.start() + offset;
        read_exact_at(&self.file, buf, position).context("truncated directory table")
    }
}

#[cfg(unix)]
fn read_exact_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, buf, offset)
}

#[cfg(windows)]
fn read_exact_at(file: &File, mut buf: &mut [u8], mut offset: u64) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        let read = file.seek_read(buf, offset)?;
        if read == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        buf = &mut buf[read..];
        offset += read as u64;
    }
    Ok(())
}

/* =============================================================================================
 * Names
 * ---------------------------------------------------------------------------------------------
 * They come from the ISO: only what is safe here and valid on FAT32 gets through. Known limit:
 * ASCII only, because the encoding of other names is unknown; allow them when a real game needs
 * it.
 * =========================================================================================== */

pub fn check_names(entries: &[Entry]) -> anyhow::Result<()> {
    let mut seen = HashSet::new();
    for entry in entries {
        let name = &entry.name;
        let shown = name.escape_ascii();
        ensure!(
            !matches!(name.last(), None | Some(b'.' | b' '))
                && name
                    .iter()
                    .all(|c| matches!(c, b' '..=b'~') && !b"\"*/:<>?\\|".contains(c)),
            "unsupported name in the ISO: \"{shown}\""
        );
        ensure!(
            seen.insert((entry.parent, name.to_ascii_lowercase())),
            "repeated name in the ISO: \"{shown}\""
        );
    }
    Ok(())
}

pub fn path(entries: &[Entry], index: usize) -> PathBuf {
    let chain = std::iter::successors(Some(&entries[index]), |e| e.parent.map(|i| &entries[i]));
    let names: Vec<_> = chain.map(|e| String::from_utf8_lossy(&e.name)).collect();
    names.iter().rev().map(|name| &**name).collect()
}
