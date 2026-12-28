/* =============================================================================================
 * Internet Archive
 * ---------------------------------------------------------------------------------------------
 * An item gives its original files; `/download/<item>/<file>` gives only that one, which may be
 * in a subfolder. The stable link is already the direct one, because the site redirects to the
 * server that has the file. Internal files that the API marks as original are left out, and a
 * name that does not fit in a link does not make the others fail.
 * =========================================================================================== */

use anyhow::{Context, Result, bail, ensure};
use percent_encoding::percent_decode_str;
use serde_json::Value;
use url::Url;

use crate::{RemoteFile, fixed_name, hex, parse_json, size};

const INTERNAL: [&str; 3] = ["Metadata", "Item Tile", "Storj Upload Trigger"];

pub(crate) fn list(link: &Url, fetch: &impl Fn(&str) -> Result<String>) -> Result<Vec<RemoteFile>> {
    let path: Vec<_> = link.path_segments().into_iter().flatten().collect();
    let (item, wanted) = match path.as_slice() {
        ["details", item, ..] => (*item, String::new()),
        ["download", item, file @ ..] => (
            *item,
            percent_decode_str(&file.join("/"))
                .decode_utf8()
                .context("the file name is not UTF-8")?
                .into_owned(),
        ),
        _ => bail!("the link is not an Internet Archive item or file"),
    };
    ensure!(
        !item.is_empty()
            && item
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')),
        "invalid Internet Archive identifier"
    );

    let metadata = parse_json(&fetch(&format!("https://archive.org/metadata/{item}"))?)?;
    ensure!(
        metadata["is_dark"] != true,
        "the item was removed from Internet Archive"
    );
    let files = metadata["files"]
        .as_array()
        .context("the item does not exist on Internet Archive")?;

    if !wanted.is_empty() {
        let file = files
            .iter()
            .find(|file| file["name"] == wanted.as_str())
            .with_context(|| format!("{wanted:?} is not in the item"))?;
        ensure!(!is_private(file), "{wanted:?} is restricted");
        return Ok(vec![remote_file(item, file)?]);
    }
    let reviews = format!("{item}_reviews");
    let files = files
        .iter()
        .filter(|file| {
            file["source"] == "original"
                && !INTERNAL.iter().any(|format| file["format"] == *format)
                && file["name"] != reviews.as_str()
                && !is_private(file)
        })
        .filter_map(|file| remote_file(item, file).ok())
        .collect::<Vec<_>>();
    ensure!(
        !files.is_empty(),
        "the item has no freely available original files"
    );
    Ok(files)
}

pub(crate) fn direct(link: &Url, fetch: &impl Fn(&str) -> Result<String>) -> Result<RemoteFile> {
    let mut files = list(link, fetch)?;
    ensure!(files.len() == 1, "the link is an item, not a file");
    Ok(files.remove(0))
}

fn is_private(file: &Value) -> bool {
    file["private"] == "true" || file["private"] == true
}

fn remote_file(item: &str, file: &Value) -> Result<RemoteFile> {
    let path = file["name"].as_str().unwrap_or_default();
    let parts: Vec<_> = path.split('/').collect();
    ensure!(
        !parts.iter().any(|part| matches!(*part, "" | "." | "..")),
        "invalid remote file name: {path:?}"
    );
    let mut url = Url::parse("https://archive.org/download")?;
    url.path_segments_mut()
        .expect("https has a path")
        .push(item)
        .extend(&parts);
    Ok(RemoteFile {
        name: fixed_name(parts.last().unwrap_or(&"")),
        size: size(&file["size"]),
        url: url.into(),
        sha1: hex(&file["sha1"], 40),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests;
