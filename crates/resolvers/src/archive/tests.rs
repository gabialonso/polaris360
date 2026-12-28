/* =============================================================================================
 * Internet Archive
 * ---------------------------------------------------------------------------------------------
 * SYNTHETIC: built from https://archive.org/developers/md-read.html. Only the answer to an item
 * that does not exist is real (2026-12-25).
 * =========================================================================================== */

use super::*;

const ITEM: &str = r#"{"files":[
{"name":"Demo #1 (100%).iso","source":"original","format":"ISO Image","size":"2048","md5":"x","sha1":"DA39A3EE5E6B4B0D3255BFEF95601890AFD80709"},
{"name":"disc 2/demo.iso","source":"original","format":"ISO Image","size":"10"},
{"name":"demo.mp4","source":"derivative","format":"h.264","size":"5"},
{"name":"item_files.xml","source":"original","format":"Metadata"},
{"name":"__ia_thumb.jpg","source":"original","format":"Item Tile","size":"3"},
{"name":"item.storj-store.trigger","source":"original","format":"Storj Upload Trigger","size":"0"},
{"name":"item_reviews","source":"original","format":"Unknown","size":"9"},
{"name":"item_archive.torrent","source":"metadata","format":"Archive BitTorrent","size":"4"},
{"name":"borrowed.pdf","source":"original","format":"Text PDF","size":"6","private":"true"}
]}"#;

fn list_with(url: &str, json: &str) -> Result<Vec<RemoteFile>> {
    list(&Url::parse(url).unwrap(), &|url: &str| {
        assert_eq!(url, "https://archive.org/metadata/item");
        Ok(json.into())
    })
}

#[test]
fn item_gives_only_the_originals() {
    let expected = [
        RemoteFile {
            name: "Demo #1 (100%).iso".into(),
            size: Some(2048),
            url: "https://archive.org/download/item/Demo%20%231%20(100%25).iso".into(),
            sha1: Some("da39a3ee5e6b4b0d3255bfef95601890afd80709".into()),
            ..Default::default()
        },
        RemoteFile {
            name: "demo.iso".into(),
            size: Some(10),
            url: "https://archive.org/download/item/disc%202/demo.iso".into(),
            ..Default::default()
        },
    ];
    for url in [
        "https://archive.org/details/item",
        "https://archive.org/details/item/page/n5?q=x",
        "https://www.archive.org/download/item/",
    ] {
        assert_eq!(list_with(url, ITEM).unwrap(), expected, "{url}");
    }
    for file in expected {
        assert_eq!(list_with(&file.url, ITEM).unwrap(), [file]);
    }
}

#[test]
fn file_requested_by_name() {
    let url = "https://archive.org/download/item/demo.mp4";
    assert_eq!(list_with(url, ITEM).unwrap()[0].size, Some(5));
    for (file, expected) in [
        ("other.iso", "not in the item"),
        ("borrowed.pdf", "restricted"),
    ] {
        let url = format!("https://archive.org/download/item/{file}");
        let error = list_with(&url, ITEM).unwrap_err().to_string();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn clear_errors() {
    let url = "https://archive.org/details/item";
    for (json, expected) in [
        ("{}", "does not exist"),
        (r#"{"is_dark":true}"#, "removed"),
        (r#"{"files":[]}"#, "no freely"),
        ("<html>", "JSON"),
        (
            r#"{"files":[{"name":"../x","source":"original"}]}"#,
            "no freely",
        ),
    ] {
        let error = list_with(url, json).unwrap_err().to_string();
        assert!(error.contains(expected), "{json}: {error}");
    }
    for url in [
        "https://archive.org/",
        "https://archive.org/details/",
        "https://archive.org/details/a%2Fb",
        "https://archive.org/search?query=x",
    ] {
        let url = Url::parse(url).unwrap();
        assert!(list(&url, &|_: &str| panic!("used the network")).is_err());
    }
}

#[test]
fn invalid_name_does_not_fail_the_item() {
    let json = r#"{"files":[{"name":"../x","source":"original"},{"name":"a\\b.iso","source":"original"}]}"#;
    let files = list_with("https://archive.org/details/item", json).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, "a_b.iso");
    assert_eq!(list_with(&files[0].url, json).unwrap(), files);
}
