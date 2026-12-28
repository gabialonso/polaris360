/* =============================================================================================
 * Direct links
 * ---------------------------------------------------------------------------------------------
 * Plain http and local hosts are allowed: it may be a NAS. The original link is kept, because
 * the target of a redirect may expire. The size is asked for uncompressed; some servers refuse
 * HEAD or answer it with 0, and then only the headers of a GET are read. A weak ETag may differ
 * between servers that hold the same file, so it is ignored.
 * =========================================================================================== */

use anyhow::{Context, Result, ensure};
use percent_encoding::percent_decode_str;
use ureq::http::{HeaderMap, header};
use ureq::{Agent, ResponseExt};
use url::Url;

use crate::{RemoteFile, safe_name};

pub(crate) fn file(agent: &Agent, link: &Url) -> Result<RemoteFile> {
    let mut response = agent
        .head(link.as_str())
        .header(header::ACCEPT_ENCODING, "identity")
        .call()
        .context("could not connect to the server")?;
    if !response.status().is_success() {
        response = agent
            .get(link.as_str())
            .header(header::ACCEPT_ENCODING, "identity")
            .call()
            .context("could not connect to the server")?;
    }
    ensure!(
        response.status().is_success(),
        "the server responded {}",
        response.status()
    );
    let headers = response.headers();
    let mime = text(headers, header::CONTENT_TYPE).to_ascii_lowercase();
    ensure!(
        !mime.starts_with("text/html") && !mime.starts_with("application/xhtml"),
        "the link is a web page, not a file"
    );
    let name = match disposition_name(&text(headers, header::CONTENT_DISPOSITION)) {
        Some(name) => name,
        None => {
            let path = response.get_uri().path();
            percent_decode_str(path.rsplit('/').next().unwrap_or_default())
                .decode_utf8_lossy()
                .into_owned()
        }
    };
    let etag = text(headers, header::ETAG);
    let modified = text(headers, header::LAST_MODIFIED);
    let version = if etag.starts_with('"') || modified.is_empty() {
        etag
    } else {
        modified
    };
    Ok(RemoteFile {
        name: safe_name(&name)?,
        size: text(headers, header::CONTENT_LENGTH)
            .parse()
            .ok()
            .filter(|size| *size > 0),
        url: link.to_string(),
        version: Some(version).filter(|version| !version.is_empty()),
        ..Default::default()
    })
}

/* =============================================================================================
 * Name of the file
 * ---------------------------------------------------------------------------------------------
 * In Content-Disposition, `filename*` takes precedence over `filename`.
 * =========================================================================================== */

fn text(headers: &HeaderMap, name: header::HeaderName) -> String {
    headers
        .get(name)
        .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned())
        .unwrap_or_default()
}

fn disposition_name(header: &str) -> Option<String> {
    let lower = header.to_ascii_lowercase();
    let value = |key: &str| Some(&header[lower.find(key)? + key.len()..]);
    let extended = value("filename*=").and_then(|v| {
        let (charset, rest) = v.split(';').next()?.trim().split_once('\'')?;
        let (_language, name) = rest.split_once('\'')?;
        if !charset.eq_ignore_ascii_case("utf-8") {
            return None;
        }
        Some(percent_decode_str(name).decode_utf8().ok()?.into_owned())
    });
    extended.or_else(|| {
        let v = value("filename=")?.trim_start();
        let Some(quoted) = v.strip_prefix('"') else {
            return Some(v.split(';').next()?.trim().to_owned());
        };
        let mut name = String::new();
        let mut chars = quoted.chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => break,
                '\\' => name.extend(chars.next()),
                c => name.push(c),
            }
        }
        Some(name)
    })
}

#[cfg(test)]
mod tests;
