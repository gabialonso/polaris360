/* =============================================================================================
 * Pixeldrain
 * ---------------------------------------------------------------------------------------------
 * SYNTHETIC: built from https://pixeldrain.com/api. Only the answer to an id that does not
 * exist is real (2026-12-25).
 * =========================================================================================== */

use super::*;

const INFO: &str = r#"{"success":true,"id":"a_B-12","name":"Test.rar","size":123456,"hash_sha256":"E3B0C44298FC1C149AFBF4C8996FB92427AE41E4649B934CA495991B7852B855","availability":"","availability_message":""}"#;
const LIST: &str = r#"{"success":true,"id":"L8","files":[{"detail_href":"/file/a_1/info","id":"a_1","name":"1.rar","size":1},{"detail_href":"/file/b_2/info","id":"b_2","name":"2.rar","size":2}]}"#;

fn link(url: &str) -> Url {
    Url::parse(url).unwrap()
}

#[test]
fn file_and_list() {
    let files = list(
        &link("https://pixeldrain.com/u/a_B-12?x=1"),
        &|url: &str| {
            assert_eq!(url, "https://pixeldrain.com/api/file/a_B-12/info");
            Ok(INFO.into())
        },
    )
    .unwrap();
    let expected = RemoteFile {
        name: "Test.rar".into(),
        size: Some(123_456),
        url: "https://pixeldrain.com/u/a_B-12".into(),
        sha256: Some("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".into()),
        ..Default::default()
    };
    assert_eq!(files, std::slice::from_ref(&expected));
    assert_eq!(
        direct(&link(&files[0].url), &|_: &str| Ok(INFO.into())).unwrap(),
        RemoteFile {
            url: "https://pixeldrain.com/api/file/a_B-12".into(),
            ..expected
        }
    );

    let files = list(&link("https://pixeldrain.com/l/L8#item=1"), &|url: &str| {
        assert_eq!(url, "https://pixeldrain.com/api/list/L8");
        Ok(LIST.into())
    })
    .unwrap();
    let urls: Vec<_> = files.iter().map(|f| f.url.as_str()).collect();
    assert_eq!(
        urls,
        [
            "https://pixeldrain.com/u/a_1",
            "https://pixeldrain.com/u/b_2"
        ]
    );
}

#[test]
fn captcha_or_limit_is_a_clear_error() {
    let info = INFO.replace(
        r#""availability":"""#,
        r#""availability":"file_rate_limited_captcha_required""#,
    );
    let url = link("https://pixeldrain.com/u/a_B-12");
    let error = direct(&url, &|_: &str| Ok(info.clone()))
        .unwrap_err()
        .to_string();
    assert!(error.contains("captcha_required"), "{error}");
    assert!(error.contains("https://pixeldrain.com/u/a_B-12"), "{error}");
}

#[test]
fn rejects_errors_and_invalid_links() {
    let unknown = r#"{"success":false,"value":"not_found","message":"The entity you requested could not be found"}"#;
    let empty = r#"{"success":true,"files":[]}"#;
    for response in [unknown, empty, "<html>", "{}"] {
        for url in ["https://pixeldrain.com/u/x", "https://pixeldrain.com/l/x"] {
            assert!(
                list(&link(url), &|_: &str| Ok(response.into())).is_err(),
                "accepted {response}"
            );
        }
    }
    for url in [
        "https://pixeldrain.com/",
        "https://pixeldrain.com/u/",
        "https://pixeldrain.com/u/a,b",
        "https://pixeldrain.com/u/a%2Fb",
        "https://pixeldrain.com/d/abc",
    ] {
        assert!(
            list(&link(url), &|_: &str| panic!("used the network")).is_err(),
            "accepted {url}"
        );
    }
}

#[test]
fn invalid_name_is_fixed_and_does_not_fail_the_list() {
    let list_json = LIST.replacen("\"name\":\"", "\"name\":\"../", 1);
    assert_ne!(list_json, LIST);
    let files = list(&link("https://pixeldrain.com/l/L8"), &|_: &str| {
        Ok(list_json.clone())
    })
    .unwrap();
    assert_eq!(files.len(), 2);
    assert!(files[0].name.starts_with(".._"), "{}", files[0].name);
}
