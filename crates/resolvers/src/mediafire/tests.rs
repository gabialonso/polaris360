/* =============================================================================================
 * MediaFire
 * ---------------------------------------------------------------------------------------------
 * The API answers to missing and invalid keys are real (2026-12-25). To try a real link:
 * POLARIS_MEDIAFIRE_URL=<link> cargo test -p polaris-resolvers live_resolves -- --ignored
 * --nocapture
 * =========================================================================================== */

use std::cell::RefCell;

use super::*;
use crate::resolve_mediafire;

const PAGE: &str = include_str!("../../tests/fixtures/file_page_trimmed.html");
const CHUNK1: &str = include_str!("../../tests/fixtures/folder_chunk1_synthetic.json");
const CHUNK2: &str = include_str!("../../tests/fixtures/folder_chunk2_synthetic.json");

#[test]
fn accepts_file_and_folder() {
    for url in [
        "https://www.mediafire.com/file/abc123/game.rar/file",
        "https://mediafire.com/file/abc123",
        "https://WWW.mediafire.com/file/abc123/?x=1#y",
    ] {
        let expected = Link::File {
            key: "abc123".into(),
            direct: None,
        };
        assert_eq!(parse_link(url).unwrap(), expected, "{url}");
    }
    assert_eq!(
        parse_link("https://www.mediafire.com/folder/abc123/Games").unwrap(),
        Link::Folder("abc123".into())
    );
}

#[test]
fn accepts_pasted_direct_link() {
    let url = "https://download1234.mediafire.com/token-_x/abc123/game+uno.rar";
    assert_eq!(
        parse_link(url).unwrap(),
        Link::File {
            key: "abc123".into(),
            direct: Some(url.into()),
        }
    );
}

#[test]
fn rejects_other_links_without_network() {
    for url in [
        "",
        "not a url",
        "http://www.mediafire.com/file/abc123/",
        "https://mediafire.com.evil.com/file/abc123/",
        "https://evilmediafire.com/file/abc123/",
        "https://www.mediafire.com@evil.com/file/abc123/",
        "https://evil.com/?u=https://www.mediafire.com/file/abc123/",
        "https://www.mediafire.com/",
        "https://www.mediafire.com/file/",
        "https://www.mediafire.com/folder/abc,def/",
        "http://download1234.mediafire.com/token/abc123/x.rar",
        "https://download1234.mediafire.com.evil.com/token/abc123/x.rar",
        "https://download.mediafire.com/token/abc123/x.rar",
        "https://download12x.mediafire.com/token/abc123/x.rar",
        "https://download1234.mediafire.com/token/abc123",
        "https://download1234.mediafire.com/token/abc%26x=1/x.rar",
        "https://www.mediafire.com/folder/abc%26chunk=9/",
    ] {
        assert!(parse_link(url).is_err(), "accepted {url}");
        assert!(resolve_mediafire(url).is_err());
    }
}

#[test]
fn page_gives_the_direct_link_even_if_it_mentions_captcha() {
    assert!(PAGE.contains("captcha"));
    assert_eq!(
        parse_file_page(PAGE).unwrap(),
        "https://download1234.mediafire.com/faketoken/fakekey00000001/Test.rar"
    );
}

#[test]
fn page_without_a_valid_link_asks_to_paste_it() {
    let button = |href| format!(r#"<a href="{href}" id="downloadButton">Download</a>"#);
    for html in [
        "<html></html>".into(),
        r#"<div class="g-recaptcha"></div>"#.into(),
        button("http://download1.mediafire.com/a/b/x.rar"),
        button("https://download1.mediafire.com.evil.com/a/b/x.rar"),
        button("https://evilmediafire.com/a/b/x.rar"),
        button("https://www.mediafire.com/file/abc/x.rar"),
        button("javascript:void(0)"),
    ] {
        let error = parse_file_page(&html).unwrap_err().to_string();
        assert!(error.contains("paste the direct link"), "{html}: {error}");
    }
}

#[test]
fn file_details() {
    let json = format!(
        r#"{{"response":{{"file_info":{{"quickkey":"fakekey00000001","filename":"Test.rar","size":"1048576","hash":"{}"}},"result":"Success"}}}}"#,
        "a".repeat(64)
    );
    assert_eq!(
        parse_file_info(&json).unwrap(),
        RemoteFile {
            name: "Test.rar".into(),
            size: Some(1_048_576),
            url: "https://www.mediafire.com/file/fakekey00000001/".into(),
            sha256: Some("a".repeat(64)),
            ..Default::default()
        }
    );
    assert!(parse_file_info(r#"{"response":{"result":"Success"}}"#).is_err());
}

#[test]
fn pasted_link_only_replaces_a_page_read_without_link() {
    const PASTED: &str = "https://download1.mediafire.com/t/fakekey00000001/Test.rar";
    const INFO: &str = r#"{"response":{"file_info":{"quickkey":"fakekey00000001","filename":"Test.rar","size":"1","privacy":"public"},"result":"Success"}}"#;
    let resolver = |info: &str, page: Option<&str>, direct: Option<&str>| {
        super::direct(&page_url("fakekey00000001", direct), &|url: &str| {
            if url.starts_with(API) {
                Ok(info.into())
            } else {
                Ok(page.context("could not read the page")?.into())
            }
        })
    };
    let url = |page| resolver(INFO, Some(page), Some(PASTED)).unwrap().url;
    assert_eq!(url("<html></html>"), PASTED);
    assert_ne!(url(PAGE), PASTED);

    assert!(resolver(INFO, Some("<html></html>"), None).is_err());
    assert!(resolver(INFO, None, Some(PASTED)).is_err());
    let private = INFO.replace("public", "private");
    let unknown = r#"{"response":{"action":"file\/get_info","message":"Unknown or Invalid QuickKey","error":110,"result":"Error","current_api_version":"1.5"}}"#;
    for (info, expected) in [
        (private.as_str(), "private"),
        (unknown, "Unknown or Invalid QuickKey"),
    ] {
        let error = resolver(info, Some("<html></html>"), Some(PASTED)).unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[test]
fn stable_link_is_the_page_and_keeps_the_pasted_one() {
    const PASTED: &str = "https://download1.mediafire.com/t/fakekey00000001/Test.rar";
    let info = r#"{"response":{"file_info":{"quickkey":"fakekey00000001","filename":"Test.rar"},"result":"Success"}}"#;
    let list_with = |link| {
        super::list(link, &|url: &str| {
            assert!(url.starts_with(API), "list must not read the page");
            Ok(info.into())
        })
        .unwrap()
        .remove(0)
        .url
    };
    let page_url_text = "https://www.mediafire.com/file/fakekey00000001/";
    assert_eq!(list_with(page_url_text), page_url_text);
    let stable = list_with(PASTED);
    assert_eq!(stable, format!("{page_url_text}#{PASTED}"));
    assert_eq!(list_with(&stable), stable);
    assert_eq!(
        parse_link(&stable).unwrap(),
        Link::File {
            key: "fakekey00000001".into(),
            direct: Some(PASTED.into()),
        }
    );
    for foreign in [
        "https://download1.mediafire.com/t/otherkey/Test.rar",
        "https://evil.com/t/fakekey00000001/Test.rar",
    ] {
        assert_eq!(
            parse_link(&format!("{page_url_text}#{foreign}")).unwrap(),
            parse_link(page_url_text).unwrap()
        );
    }
}

const NO_FOLDERS: &str =
    r#"{"response":{"folder_content":{"more_chunks":"no","folders":[]},"result":"Success"}}"#;

fn list_with(respond: impl Fn(&str) -> String) -> Result<Vec<RemoteFile>> {
    super::list("https://www.mediafire.com/folder/root", &|url: &str| {
        Ok(respond(url))
    })
}

fn subfolder(key: &str) -> String {
    format!(
        r#"{{"response":{{"folder_content":{{"more_chunks":"no","folders":[{{"folderkey":"{key}","name":"x"}}]}},"result":"Success"}}}}"#
    )
}

#[test]
fn folder_joins_pages_and_subfolders() {
    let requests = RefCell::new(vec![]);
    let files = list_with(|url| {
        let query = url.split_once('?').unwrap().1.to_owned();
        let response = match query.as_str() {
            q if q.contains("content_type=folders") && q.contains("key=root&") => {
                subfolder("child")
            }
            q if q.contains("content_type=folders") => NO_FOLDERS.into(),
            q if q.contains("key=child&") => CHUNK2.replace("synthkey0000002", "synthkey0000003"),
            q if q.ends_with("chunk=1") => CHUNK1.into(),
            _ => CHUNK2.into(),
        };
        requests.borrow_mut().push(query);
        response
    })
    .unwrap();
    assert_eq!(requests.borrow().len(), 5);
    let page = |n| format!("https://www.mediafire.com/file/synthkey000000{n}/");
    assert_eq!(
        files,
        [
            RemoteFile {
                name: "Part 1.rar".into(),
                size: Some(1_048_576),
                url: page(1),
                sha256: Some("a".repeat(64)),
                ..Default::default()
            },
            RemoteFile {
                name: "Part 2.rar".into(),
                size: Some(2048),
                url: page(2),
                ..Default::default()
            },
            RemoteFile {
                name: "Part 2.rar".into(),
                size: Some(2048),
                url: page(3),
                ..Default::default()
            },
        ]
    );
}

#[test]
fn endless_folder_stops() {
    let error = list_with(|_| CHUNK1.into()).unwrap_err().to_string();
    assert!(error.contains("too many"), "{error}");
    let error = list_with(|url| {
        if url.contains("content_type=folders") {
            subfolder("root")
        } else {
            CHUNK2.into()
        }
    })
    .unwrap_err()
    .to_string();
    assert!(error.contains("levels"), "{error}");
}

#[test]
fn folder_reports_errors() {
    let invalid = r#"{"response":{"action":"folder\/get_content","message":"Unknown or invalid FolderKey","error":112,"result":"Error","current_api_version":"1.5"}}"#;
    let error = list_with(|_| invalid.into()).unwrap_err().to_string();
    assert!(error.contains("Unknown or invalid FolderKey"), "{error}");

    let empty = r#"{"response":{"folder_content":{"more_chunks":"no","files":[],"folders":[]},"result":"Success"}}"#;
    let error = list_with(|_| empty.into()).unwrap_err().to_string();
    assert!(error.contains("no files"), "{error}");

    let key = CHUNK2.replace("synthkey0000002", "a/../b");
    for bad in ["<html>", "{}", key.as_str()] {
        assert!(list_with(|_| bad.into()).is_err(), "accepted {bad}");
    }
}

#[test]
#[ignore = "uses the network"]
fn live_api_rejects_invalid_key() {
    let error = resolve_mediafire("https://www.mediafire.com/folder/invalidkey000/")
        .unwrap_err()
        .to_string();
    assert!(error.contains("Unknown or invalid FolderKey"), "{error}");
}

#[test]
#[ignore = "uses the network and your own link"]
fn live_resolves_link() {
    let url = std::env::var("POLARIS_MEDIAFIRE_URL").expect("POLARIS_MEDIAFIRE_URL is not set");
    let files = crate::list(&url).unwrap();
    println!("{files:#?}");
    let file = crate::direct(&files[0].url).unwrap();
    println!("{file:#?}");
    assert_ne!(file.url, files[0].url);
}

#[test]
fn error_message_does_not_control_the_terminal() {
    let json = r#"{"response":{"result":"Error","message":"\u001b[2Jfake"}}"#;
    let error = parse_api(json).unwrap_err().to_string();
    assert!(!error.contains('\u{1b}'), "{error:?}");
}

#[test]
fn invalid_name_does_not_fail_the_folder() {
    let files = list_with(|url| {
        if url.contains("content_type=folders") {
            NO_FOLDERS.into()
        } else {
            CHUNK2.replace("Part 2.rar", "../x.rar")
        }
    })
    .unwrap();
    assert_eq!(files[0].name, ".._x.rar");
}
