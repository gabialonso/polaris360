/* =============================================================================================
 * Direct links, with a local server
 * ---------------------------------------------------------------------------------------------
 * It answers each connection with the next response and returns the requests.
 * =========================================================================================== */

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;

use super::*;

#[test]
fn name_from_content_disposition() {
    for (header, expected) in [
        ("attachment; filename=\"a; b.rar\"", Some("a; b.rar")),
        (
            "attachment; filename=\"a \\\"b\\\".rar\"",
            Some("a \"b\".rar"),
        ),
        ("attachment; FileName=a.rar; size=3", Some("a.rar")),
        (
            "attachment; filename=\"bad.rar\"; filename*=UTF-8''ni%C3%B1o%20%231.rar",
            Some("niño #1.rar"),
        ),
        (
            "attachment; filename=\"good.rar\"; filename*=ISO-8859-1''ni%F1o.rar",
            Some("good.rar"),
        ),
        ("attachment", None),
    ] {
        assert_eq!(disposition_name(header).as_deref(), expected, "{header}");
    }
}

fn serve(responses: &'static [&'static str]) -> (String, thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let requests = thread::spawn(move || {
        responses
            .iter()
            .map(|response| {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = vec![];
                while !request.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    stream.read_exact(&mut byte).unwrap();
                    request.push(byte[0]);
                }
                write!(stream, "HTTP/1.1 {response}\r\nConnection: close\r\n\r\n").unwrap();
                String::from_utf8(request).unwrap()
            })
            .collect()
    });
    (base, requests)
}

fn request_file(base: &str, path: &str) -> Result<RemoteFile> {
    file(
        &crate::agent(),
        &Url::parse(&format!("{base}{path}")).unwrap(),
    )
}

#[test]
fn local_nas_over_http_with_head() {
    let (base, requests) =
        serve(&["200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 5000000000"]);
    let file = request_file(&base, "/games/Demo%20one.iso?x=1").unwrap();
    assert_eq!(
        file,
        RemoteFile {
            name: "Demo one.iso".into(),
            size: Some(5_000_000_000),
            url: format!("{base}/games/Demo%20one.iso?x=1"),
            ..Default::default()
        }
    );
    assert!(requests.join().unwrap()[0].starts_with("HEAD "));
}

#[test]
fn falls_back_to_get_headers_when_head_fails() {
    let (base, requests) = serve(&[
        "405 Method Not Allowed\r\nContent-Length: 0",
        "200 OK\r\nContent-Length: 10\r\nContent-Disposition: attachment; filename=\"a.rar\"",
    ]);
    let file = request_file(&base, "/get").unwrap();
    assert_eq!((file.name.as_str(), file.size), ("a.rar", Some(10)));
    assert!(requests.join().unwrap()[1].starts_with("GET "));
}

#[test]
fn rejects_pages_errors_and_dangerous_names() {
    for (responses, path, expected) in [
        (
            &["200 OK\r\nContent-Type: Text/HTML; charset=utf-8"][..],
            "/a.rar",
            "web page",
        ),
        (
            &[
                "404 Not Found\r\nContent-Length: 0",
                "404 Not Found\r\nContent-Length: 0",
            ],
            "/a.rar",
            "404",
        ),
        (&["200 OK"], "/..%2F..%2Fa.rar", "invalid"),
        (&["200 OK"], "/", "invalid"),
        (
            &["200 OK\r\nContent-Disposition: attachment; filename=\"../a.rar\""],
            "/a.rar",
            "invalid",
        ),
    ] {
        let (base, requests) = serve(responses);
        let error = request_file(&base, path).unwrap_err().to_string();
        assert!(error.contains(expected), "{path}: {error}");
        requests.join().unwrap();
    }
}

#[test]
fn version_and_unknown_size() {
    for (response, size, version) in [
        (
            &["200 OK\r\nContent-Length: 0\r\nETag: \"v1\"\r\nLast-Modified: yesterday"][..],
            None,
            Some("\"v1\""),
        ),
        (
            &["200 OK\r\nContent-Length: 5\r\nETag: W/\"v1\"\r\nLast-Modified: yesterday"],
            Some(5),
            Some("yesterday"),
        ),
        (&["200 OK"], None, None),
    ] {
        let (base, requests) = serve(response);
        let file = request_file(&base, "/a.iso").unwrap();
        assert_eq!((file.size, file.version.as_deref()), (size, version));
        requests.join().unwrap();
    }
}

#[test]
fn tells_offline_from_other_errors() {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let error = request_file(&format!("http://127.0.0.1:{port}"), "/a.iso").unwrap_err();
    assert!(crate::is_offline(&error), "{error:?}");
    let (base, _requests) = serve(&["404 Not Found", "404 Not Found"]);
    let error = request_file(&base, "/a.iso").unwrap_err();
    assert!(!crate::is_offline(&error), "{error:?}");
}
