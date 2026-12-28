/* =============================================================================================
 * Resolvers
 * ---------------------------------------------------------------------------------------------
 * Turn a link into the files it holds, and each file into a direct link when it is time to
 * download it.
 * =========================================================================================== */

use std::collections::HashSet;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use serde_json::Value;
use ureq::{Agent, ResponseExt};
use url::Url;

mod archive;
mod generic;
mod mediafire;
mod pixeldrain;

/* =============================================================================================
 * Files
 * ---------------------------------------------------------------------------------------------
 * The version is an ETag or Last-Modified: if it changes, the server has a different file. When
 * a server does not answer, the network may be at fault and not the file.
 * =========================================================================================== */

const MAX_BODY: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoteFile {
    pub name: String,
    pub size: Option<u64>,
    pub url: String,
    pub sha256: Option<String>,
    pub sha1: Option<String>,
    pub version: Option<String>,
}

pub fn is_offline(error: &anyhow::Error) -> bool {
    use ureq::Error::{ConnectionFailed, HostNotFound, Io, Timeout};
    error.chain().any(|cause| {
        matches!(
            cause.downcast_ref(),
            Some(Io(_) | Timeout(_) | HostNotFound | ConnectionFailed)
        )
    })
}

/* =============================================================================================
 * Links
 * ---------------------------------------------------------------------------------------------
 * `list` gives stable links that do not expire, with names that are unique in the list;
 * `direct` resolves one of them just before downloading.
 * =========================================================================================== */

pub fn list(link: &str) -> Result<Vec<RemoteFile>> {
    let url = parse_url(link)?;
    let agent = agent();
    let fetch = |url: &str| get(&agent, url);
    let mut files = match site(&url) {
        Site::MediaFire => mediafire::list(url.as_str(), &fetch),
        Site::Pixeldrain => pixeldrain::list(&url, &fetch),
        Site::Archive => archive::list(&url, &fetch),
        Site::Other => Ok(vec![generic::file(&agent, &url)?]),
    }?;
    unique_names(&mut files);
    Ok(files)
}

pub fn direct(url: &str) -> Result<RemoteFile> {
    let url = parse_url(url)?;
    let agent = agent();
    let fetch = |url: &str| get(&agent, url);
    match site(&url) {
        Site::MediaFire => mediafire::direct(url.as_str(), &fetch),
        Site::Pixeldrain => pixeldrain::direct(&url, &fetch),
        Site::Archive => archive::direct(&url, &fetch),
        Site::Other => generic::file(&agent, &url),
    }
}

pub fn resolve_mediafire(url: &str) -> Result<Vec<RemoteFile>> {
    let agent = agent();
    let fetch = |url: &str| get(&agent, url);
    if mediafire::is_folder(url)? {
        mediafire::list(url, &fetch)
    } else {
        Ok(vec![mediafire::direct(url, &fetch)?])
    }
}

/* =============================================================================================
 * Sites
 * ---------------------------------------------------------------------------------------------
 * Known by their exact host. They are read over https without leaving that host, and each
 * interprets its own errors, which come in the body of a 4xx.
 * =========================================================================================== */

#[derive(Debug, PartialEq)]
enum Site {
    MediaFire,
    Pixeldrain,
    Archive,
    Other,
}

fn site(url: &Url) -> Site {
    match url.host_str().unwrap_or_default() {
        "mediafire.com" => Site::MediaFire,
        host if host.ends_with(".mediafire.com") => Site::MediaFire,
        "pixeldrain.com" | "www.pixeldrain.com" => Site::Pixeldrain,
        "archive.org" | "www.archive.org" => Site::Archive,
        _ => Site::Other,
    }
}

fn parse_url(link: &str) -> Result<Url> {
    let url = Url::parse(link.trim()).context("the link is not a valid URL")?;
    ensure!(
        matches!(url.scheme(), "http" | "https"),
        "the link must be http or https"
    );
    Ok(url)
}

fn agent() -> Agent {
    Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .user_agent("Mozilla/5.0 (compatible)")
        .build()
        .into()
}

fn get(agent: &Agent, url: &str) -> Result<String> {
    let host = Url::parse(url)?.host_str().unwrap_or_default().to_owned();
    let mut response = agent
        .get(url)
        .config()
        .https_only(true)
        .max_redirects(3)
        .build()
        .call()
        .with_context(|| format!("could not connect to {host}"))?;
    ensure!(
        response.get_uri().host() == Some(&host),
        "{host} redirected to another site"
    );
    ensure!(
        response.status().is_success() || response.body().mime_type() == Some("application/json"),
        "{host} responded {}",
        response.status()
    );
    response
        .body_mut()
        .with_config()
        .limit(MAX_BODY)
        .lossy_utf8(true)
        .read_to_string()
        .with_context(|| format!("could not read the response from {host}"))
}

fn parse_json(json: &str) -> Result<Value> {
    serde_json::from_str(json).context("the site returned a response that is not JSON")
}

/* =============================================================================================
 * Names and values
 * ---------------------------------------------------------------------------------------------
 * A name ends up in a local path, so it must not leave the download folder. In a list it is
 * fixed instead of refused, so that the other files do not fail. Repeated names get their
 * number first, which keeps the parts of a RAR together.
 * =========================================================================================== */

fn safe_name(name: &str) -> Result<String> {
    ensure!(
        !matches!(name, "" | "." | "..")
            && !name.contains(|c: char| matches!(c, '/' | '\\') || c.is_control()),
        "invalid remote file name: {name:?}"
    );
    Ok(name.to_owned())
}

fn fixed_name(name: &str) -> String {
    match name {
        "" | "." | ".." => "unnamed".into(),
        _ => name.replace(|c: char| matches!(c, '/' | '\\') || c.is_control(), "_"),
    }
}

fn size(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

fn hex(value: &Value, len: usize) -> Option<String> {
    value
        .as_str()
        .filter(|h| h.len() == len && h.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase)
}

fn unique_names(files: &mut [RemoteFile]) {
    let mut seen = HashSet::new();
    for file in files {
        let original = file.name.clone();
        let mut n = 1;
        while !seen.insert(file.name.to_lowercase()) {
            n += 1;
            file.name = format!("({n}) {original}");
        }
    }
}

#[cfg(test)]
mod tests;
