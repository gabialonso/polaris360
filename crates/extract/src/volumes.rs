/* =============================================================================================
 * Archive type and parts
 * ---------------------------------------------------------------------------------------------
 * Which program opens a file, and whether a part is missing after the last one.
 * =========================================================================================== */

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

/* =============================================================================================
 * Type
 * ---------------------------------------------------------------------------------------------
 * By content and extension, and only for the first part. Anything that is not a regular file is
 * skipped, since opening a named pipe would block.
 * =========================================================================================== */

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Seven,
    Rar,
}

const RAR4: &[u8] = b"Rar!\x1a\x07\x00";
const RAR5: &[u8] = b"Rar!\x1a\x07\x01\x00";

pub fn kind(path: &Path) -> Option<Kind> {
    let mut head = Vec::new();
    if !path.metadata().ok()?.is_file() {
        return None;
    }
    File::open(path).ok()?.take(8).read_to_end(&mut head).ok()?;
    let ext = path.extension()?.to_ascii_lowercase();
    let zip = [b"PK\x03\x04", b"PK\x05\x06", b"PK\x07\x08"];
    if head.starts_with(RAR4) || head.starts_with(RAR5) {
        let first = part_digits(path.file_name()?.as_encoded_bytes())
            .is_none_or(|d| str::from_utf8(d).is_ok_and(|d| d.parse() == Ok(1)));
        (ext == "rar" && first).then_some(Kind::Rar)
    } else if head.starts_with(b"7z\xbc\xaf\x27\x1c") || zip.iter().any(|z| head.starts_with(*z)) {
        (ext == "zip" || ext == "7z" || ext == "001").then_some(Kind::Seven)
    } else {
        None
    }
}

pub fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/* =============================================================================================
 * Names of the parts
 * ---------------------------------------------------------------------------------------------
 * `x.partN.rar`, `x.rar` with `x.r00`, `x.001`, and `.s00` after `.r99`. SAFETY: the new name
 * comes from the bytes of a valid one, where only ASCII characters are replaced by others.
 * =========================================================================================== */

fn part_digits(name: &[u8]) -> Option<&[u8]> {
    let stem = &name[..name.len().checked_sub(4)?];
    let start = stem.iter().rposition(|b| !b.is_ascii_digit())? + 1;
    let named = stem[..start].to_ascii_lowercase().ends_with(b".part");
    (named && start < stem.len()).then_some(&stem[start..])
}

fn next(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.as_encoded_bytes();
    let (head, ext) = name.split_at(name.len().checked_sub(3)?);
    let bump = |digits: &[u8]| -> Option<Vec<u8>> {
        let n: u64 = str::from_utf8(digits).ok()?.parse().ok()?;
        Some(format!("{:0w$}", n.checked_add(1)?, w = digits.len()).into_bytes())
    };
    let new = if ext.eq_ignore_ascii_case(b"rar") {
        match part_digits(name) {
            Some(d) => {
                let start = name.len() - 4 - d.len();
                [&name[..start], &bump(d)?, &name[name.len() - 4..]].concat()
            }
            None => [head, &ext[..1], b"00"].concat(),
        }
    } else if !head.ends_with(b".")
        || !ext[0].is_ascii_alphanumeric()
        || !ext[1..].iter().all(u8::is_ascii_digit)
    {
        return None;
    } else if ext[0].is_ascii_digit() {
        [head, &bump(ext)?].concat()
    } else if &ext[1..] == b"99" {
        [head, &[ext[0] + 1], b"00"].concat()
    } else {
        [head, &ext[..1], &bump(&ext[1..])?].concat()
    };
    let new = unsafe { OsString::from_encoded_bytes_unchecked(new) };
    Some(path.with_file_name(new))
}

pub fn last(first: &Path) -> (PathBuf, Option<PathBuf>) {
    let mut last = first.to_path_buf();
    loop {
        match next(&last) {
            Some(n) if n.is_file() => last = n,
            n => return (last, n),
        }
    }
}

/* =============================================================================================
 * Missing parts
 * ---------------------------------------------------------------------------------------------
 * unar succeeds even when the last part is missing, so this is checked before. Known limit:
 * encrypted headers hide whether there are more parts, so the last one is assumed to be smaller
 * than the others; a lone `.rar` without its `.r00` goes undetected.
 * =========================================================================================== */

pub fn check_rar(first: &Path) -> Result<()> {
    let (last, next) = last(first);
    let more = match continues(&last) {
        Ok(Some(more)) => more,
        Ok(None) => {
            (last != first || part_digits(first.as_os_str().as_encoded_bytes()).is_some())
                && last.metadata()?.len() == first.metadata()?.len()
        }
        Err(e) => bail!("could not read {}: {e}", name(&last)),
    };
    if let Some(next) = next.filter(|_| more) {
        bail!("missing part: {}", name(&next));
    }
    Ok(())
}

fn continues(path: &Path) -> io::Result<Option<bool>> {
    let mut file = BufReader::new(File::open(path)?);
    let mut split = false;
    let mut sig = [0; 8];
    file.read_exact(&mut sig)?;
    let result = if sig == RAR5 {
        rar5(&mut file, &mut split)
    } else {
        file.seek_relative(-1)?;
        rar4(&mut file, &mut split)
    };
    match result {
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(Some(split)),
        r => r,
    }
}

/* =============================================================================================
 * RAR headers
 * ---------------------------------------------------------------------------------------------
 * Only what is needed to know whether the archive continues. Old RARs have no end block, and
 * over 4 GB the high half of the size is stored apart.
 * =========================================================================================== */

fn vint(r: &mut impl Read) -> io::Result<u64> {
    let mut n = 0;
    for shift in (0..63).step_by(7) {
        let mut b = [0];
        r.read_exact(&mut b)?;
        n |= u64::from(b[0] & 127) << shift;
        if b[0] < 128 {
            return Ok(n);
        }
    }
    Err(io::Error::other("invalid RAR header"))
}

fn skip(file: &mut BufReader<File>, n: u64) -> io::Result<()> {
    file.seek_relative(n.try_into().map_err(io::Error::other)?)
}

fn rar5(file: &mut BufReader<File>, split: &mut bool) -> io::Result<Option<bool>> {
    loop {
        file.read_exact(&mut [0; 4])?;
        let size = vint(file)?;
        let mut head = Vec::new();
        file.take(size.min(2 << 20)).read_to_end(&mut head)?;
        let head = &mut &head[..];
        let (kind, flags) = (vint(head)?, vint(head)?);
        if flags & 1 != 0 {
            vint(head)?;
        }
        let data = if flags & 2 != 0 { vint(head)? } else { 0 };
        match kind {
            2 => *split = flags & 0x10 != 0,
            4 => return Ok(None),
            5 => return Ok(Some(vint(head)? & 1 != 0)),
            _ => {}
        }
        skip(file, data)?;
    }
}

fn rar4(file: &mut BufReader<File>, split: &mut bool) -> io::Result<Option<bool>> {
    loop {
        let mut h = [0; 7];
        file.read_exact(&mut h)?;
        let flags = u16::from_le_bytes([h[3], h[4]]);
        let Some(size) = u16::from_le_bytes([h[5], h[6]]).checked_sub(7) else {
            return Ok(None);
        };
        let mut body = vec![0; size.into()];
        file.read_exact(&mut body)?;
        let word = |at: usize| {
            let bytes = body.get(at..at + 4).and_then(|b| b.try_into().ok());
            u64::from(u32::from_le_bytes(bytes.unwrap_or_default()))
        };
        match h[2] {
            0x73 if flags & 0x80 != 0 => return Ok(None),
            0x74 => *split = flags & 2 != 0,
            0x7b => return Ok(Some(flags & 1 != 0)),
            _ => {}
        }
        if flags & 0x8000 != 0 {
            let high = if matches!(h[2], 0x74 | 0x7a) && flags & 0x100 != 0 {
                word(25)
            } else {
                0
            };
            skip(file, high << 32 | word(0))?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_part() {
        for (a, b) in [
            ("a.7z.001", "a.7z.002"),
            ("a.zip.099", "a.zip.100"),
            ("a.part1.rar", "a.part2.rar"),
            ("a.part09.rar", "a.part10.rar"),
            ("a.Part9.RAR", "a.Part10.RAR"),
            ("a.rar", "a.r00"),
            ("A.RAR", "A.R00"),
            ("a.r00", "a.r01"),
            ("a.r99", "a.s00"),
        ] {
            assert_eq!(next(Path::new(a)), Some(b.into()), "{a}");
        }
        assert_eq!(next(Path::new("a.zip")), None);
        assert_eq!(next(Path::new("a.7z")), None);
    }
}
