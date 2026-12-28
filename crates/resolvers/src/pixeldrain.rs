/* =============================================================================================
 * Pixeldrain
 * ---------------------------------------------------------------------------------------------
 * Documentation: https://pixeldrain.com/api
 * =========================================================================================== */

use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use url::Url;

use crate::{RemoteFile, fixed_name, hex, parse_json, size};

const API: &str = "https://pixeldrain.com/api";

pub(crate) fn list(link: &Url, fetch: &impl Fn(&str) -> Result<String>) -> Result<Vec<RemoteFile>> {
    let path: Vec<_> = link.path_segments().into_iter().flatten().collect();
    match path.as_slice() {
        ["u", id, ..] => Ok(vec![remote_file(&file_info(id, fetch)?)?]),
        ["l", id, ..] => {
            let list = parse_api(&fetch(&format!("{API}/list/{}", valid_id(id)?))?)?;
            let files = list["files"]
                .as_array()
                .context("Pixeldrain did not return the file list")?;
            ensure!(!files.is_empty(), "the Pixeldrain list is empty");
            files.iter().map(remote_file).collect()
        }
        _ => bail!("the link is not a Pixeldrain file (/u/) or list (/l/)"),
    }
}

pub(crate) fn direct(link: &Url, fetch: &impl Fn(&str) -> Result<String>) -> Result<RemoteFile> {
    let path: Vec<_> = link.path_segments().into_iter().flatten().collect();
    let ["u", id, ..] = path.as_slice() else {
        bail!("the link is not a Pixeldrain file");
    };
    let info = file_info(id, fetch)?;
    let file = remote_file(&info)?;
    let availability = info["availability"].as_str().unwrap_or_default();
    ensure!(
        availability.is_empty(),
        "Pixeldrain does not allow the download right now ({availability:?}): open {} in a browser",
        file.url
    );
    Ok(RemoteFile {
        url: format!("{API}/file/{id}"),
        ..file
    })
}

fn file_info(id: &str, fetch: &impl Fn(&str) -> Result<String>) -> Result<Value> {
    parse_api(&fetch(&format!("{API}/file/{}/info", valid_id(id)?))?)
}

fn valid_id(id: &str) -> Result<&str> {
    ensure!(
        !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')),
        "invalid Pixeldrain id"
    );
    Ok(id)
}

fn parse_api(json: &str) -> Result<Value> {
    let response = parse_json(json)?;
    ensure!(
        response["success"] == true,
        "Pixeldrain returned an error {:?}: {:?}",
        response["value"].as_str().unwrap_or("unknown"),
        response["message"].as_str().unwrap_or("no details")
    );
    Ok(response)
}

fn remote_file(file: &Value) -> Result<RemoteFile> {
    let id = valid_id(file["id"].as_str().unwrap_or_default())?;
    Ok(RemoteFile {
        name: fixed_name(file["name"].as_str().unwrap_or_default()),
        size: size(&file["size"]),
        url: format!("https://pixeldrain.com/u/{id}"),
        sha256: hex(&file["hash_sha256"], 64),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests;
