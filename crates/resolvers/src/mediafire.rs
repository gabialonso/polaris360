/* =============================================================================================
 * MediaFire
 * ---------------------------------------------------------------------------------------------
 * The stable link is the page of each file. A direct link pasted by hand is kept in its
 * fragment, never sent to the server and used only if the page was read and has none. Known
 * limit: the button is found by its text; use an HTML parser if the page changes. The API pages
 * files and folders separately.
 * =========================================================================================== */

use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use url::Url;

use crate::{RemoteFile, fixed_name, hex, parse_json, size};

const API: &str = "https://www.mediafire.com/api/1.5";
const MAX_CHUNKS: u32 = 100;
const MAX_DEPTH: u32 = 8;
const MAX_FOLDERS: usize = 200;

#[derive(Debug, PartialEq)]
enum Link {
    File { key: String, direct: Option<String> },
    Folder(String),
}

pub(crate) fn list(link: &str, fetch: &impl Fn(&str) -> Result<String>) -> Result<Vec<RemoteFile>> {
    match parse_link(link)? {
        Link::File { key, direct } => {
            let info = file_info(&key, fetch)?;
            Ok(vec![RemoteFile {
                url: page_url(&key, direct.as_deref()),
                ..info
            }])
        }
        Link::Folder(key) => list_folder(key, fetch),
    }
}

pub(crate) fn direct(link: &str, fetch: &impl Fn(&str) -> Result<String>) -> Result<RemoteFile> {
    let Link::File { key, direct } = parse_link(link)? else {
        bail!("the link is a folder, not a file");
    };
    let info = file_info(&key, fetch)?;
    let page = fetch(&page_url(&key, None))?;
    let url = parse_file_page(&page).or_else(|error| direct.ok_or(error))?;
    Ok(RemoteFile { url, ..info })
}

pub(crate) fn is_folder(link: &str) -> Result<bool> {
    Ok(matches!(parse_link(link)?, Link::Folder(_)))
}

fn page_url(key: &str, pasted: Option<&str>) -> String {
    let fragment = pasted.map(|url| format!("#{url}")).unwrap_or_default();
    format!("https://www.mediafire.com/file/{key}/{fragment}")
}

fn file_info(key: &str, fetch: &impl Fn(&str) -> Result<String>) -> Result<RemoteFile> {
    parse_file_info(&fetch(&format!(
        "{API}/file/get_info.php?quick_key={key}&response_format=json"
    ))?)
}

fn parse_link(link: &str) -> Result<Link> {
    let url = Url::parse(link.trim()).context("the link is not a valid URL")?;
    ensure!(url.scheme() == "https", "the link must be https");
    let host = url.host_str().unwrap_or_default();
    let path: Vec<_> = url.path_segments().into_iter().flatten().collect();
    match (host, path.as_slice()) {
        ("mediafire.com" | "www.mediafire.com", ["file", key, ..]) => {
            let direct = url
                .fragment()
                .and_then(|pasted| match parse_link(pasted).ok()? {
                    Link::File { key: k, direct } if k == *key => direct,
                    _ => None,
                });
            Ok(Link::File {
                key: valid_key(key)?,
                direct,
            })
        }
        ("mediafire.com" | "www.mediafire.com", ["folder", key, ..]) => {
            Ok(Link::Folder(valid_key(key)?))
        }
        (host, [_token, key, _name, ..]) if is_download_host(host) => Ok(Link::File {
            key: valid_key(key)?,
            direct: Some(url.to_string()),
        }),
        _ => bail!("the link is not a MediaFire file or folder"),
    }
}

fn is_download_host(host: &str) -> bool {
    host.strip_prefix("download")
        .and_then(|rest| rest.strip_suffix(".mediafire.com"))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn valid_key(key: &str) -> Result<String> {
    ensure!(
        !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric()),
        "invalid MediaFire key"
    );
    Ok(key.to_owned())
}

fn parse_file_page(html: &str) -> Result<String> {
    html.split("<a ")
        .skip(1)
        .filter_map(|rest| rest.split('>').next())
        .find(|tag| {
            tag.split_whitespace()
                .any(|a| a == r#"id="downloadButton""#)
        })
        .and_then(|tag| {
            tag.split_whitespace()
                .find_map(|a| a.strip_prefix("href=\"")?.strip_suffix('"'))
        })
        .and_then(|href| Url::parse(&href.replace("&amp;", "&")).ok())
        .filter(|url| {
            url.scheme() == "https"
                && url
                    .host_str()
                    .is_some_and(|h| h.ends_with(".mediafire.com") && h != "www.mediafire.com")
        })
        .map(String::from)
        .context(
            "MediaFire did not show a download link (it may want a captcha or a password): \
             open the page in a browser and paste the direct link by hand",
        )
}

fn parse_file_info(json: &str) -> Result<RemoteFile> {
    let response = parse_api(json)?;
    let info = &response["file_info"];
    ensure!(info["privacy"] != "private", "the file is private");
    remote_file(info)
}

fn list_folder(root: String, fetch: &impl Fn(&str) -> Result<String>) -> Result<Vec<RemoteFile>> {
    let mut files = vec![];
    let mut folders = vec![(root, 0)];
    let mut next = 0;
    while let Some((key, depth)) = folders.get(next).cloned() {
        next += 1;
        for file in folder_content(&key, "files", fetch)? {
            files.push(remote_file(&file)?);
        }
        for folder in folder_content(&key, "folders", fetch)? {
            ensure!(
                depth < MAX_DEPTH,
                "the folder has more than {MAX_DEPTH} levels of subfolders"
            );
            ensure!(
                folders.len() < MAX_FOLDERS,
                "the folder has too many subfolders (maximum {MAX_FOLDERS})"
            );
            let key = valid_key(folder["folderkey"].as_str().unwrap_or_default())?;
            folders.push((key, depth + 1));
        }
    }
    ensure!(!files.is_empty(), "the folder has no files");
    Ok(files)
}

fn folder_content(
    key: &str,
    kind: &str,
    fetch: &impl Fn(&str) -> Result<String>,
) -> Result<Vec<Value>> {
    let mut items = vec![];
    for chunk in 1..=MAX_CHUNKS {
        let mut response = parse_api(&fetch(&format!(
            "{API}/folder/get_content.php?folder_key={key}&content_type={kind}&response_format=json&chunk={chunk}"
        ))?)?;
        let content = &mut response["folder_content"];
        items.append(
            content[kind]
                .as_array_mut()
                .context("MediaFire did not return the folder contents")?,
        );
        if content["more_chunks"] != "yes" {
            return Ok(items);
        }
    }
    bail!("the folder has too many files")
}

fn parse_api(json: &str) -> Result<Value> {
    let response = parse_json(json)?
        .get_mut("response")
        .context("MediaFire returned an unknown response")?
        .take();
    ensure!(
        response["result"] == "Success",
        "MediaFire returned an error: {:?}",
        response["message"].as_str().unwrap_or("no details")
    );
    Ok(response)
}

fn remote_file(file: &Value) -> Result<RemoteFile> {
    let key = valid_key(file["quickkey"].as_str().unwrap_or_default())?;
    Ok(RemoteFile {
        name: fixed_name(file["filename"].as_str().unwrap_or_default()),
        size: size(&file["size"]),
        url: page_url(&key, None),
        sha256: hex(&file["hash"], 64),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests;
