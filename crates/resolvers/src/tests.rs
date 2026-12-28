use super::*;

#[test]
fn picks_the_site_by_exact_host() {
    for (url, expected) in [
        ("https://www.mediafire.com/file/a", Site::MediaFire),
        ("https://download12.mediafire.com/t/a/x", Site::MediaFire),
        ("https://PIXELDRAIN.com/u/a", Site::Pixeldrain),
        ("https://archive.org/details/a", Site::Archive),
        ("http://192.168.1.10:8080/a.iso", Site::Other),
        ("https://evilmediafire.com/file/a", Site::Other),
        ("https://archive.org.evil.com/details/a", Site::Other),
        (
            "https://evil.com/?u=https://pixeldrain.com/u/a",
            Site::Other,
        ),
    ] {
        assert_eq!(site(&parse_url(url).unwrap()), expected, "{url}");
    }
    for url in [
        "",
        "a.rar",
        "ftp://x/a.rar",
        "file:///etc/passwd",
        "magnet:?x",
    ] {
        assert!(list(url).is_err(), "accepted {url}");
        assert!(direct(url).is_err(), "accepted {url}");
    }
}

#[test]
fn repeated_names_do_not_collide() {
    let file = |name: &str| RemoteFile {
        name: name.into(),
        size: None,
        url: String::new(),
        ..Default::default()
    };
    let mut files = ["a.part1.rar", "a.part2.rar", "A.part1.rar", "a.part2.rar"].map(file);
    unique_names(&mut files);
    assert_eq!(
        files.map(|f| f.name),
        [
            "a.part1.rar",
            "a.part2.rar",
            "(2) A.part1.rar",
            "(2) a.part2.rar"
        ]
    );
}

/* =============================================================================================
 * On the network
 * ---------------------------------------------------------------------------------------------
 * Reads only the metadata of a US Civil Defense film of 1951, in the public domain.
 * =========================================================================================== */

#[test]
#[ignore = "uses the network"]
fn live_archive_and_pixeldrain() {
    let files = list("https://archive.org/details/DuckandC1951").unwrap();
    println!("{files:#?}");
    assert_eq!(direct(&files[0].url).unwrap().url, files[0].url);
    let error = list("https://pixeldrain.com/u/invalid0")
        .unwrap_err()
        .to_string();
    assert!(error.contains("not_found"), "{error}");
}
