use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::spawn;

use super::*;

const WAIT: Duration = Duration::from_secs(20);

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("polaris-test-{}", random_hex().unwrap()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn sha256(&self, data: &[u8]) -> String {
        let file = self.0.join("reference");
        fs::write(&file, data).unwrap();
        hash_of(&file, 64).unwrap()
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn data(len: usize) -> Vec<u8> {
    let mut x = 1u32;
    (0..len)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        })
        .collect()
}

/* =============================================================================================
 * Local server
 * ---------------------------------------------------------------------------------------------
 * Serves the body at /ok, with a pause per 16 KiB, answers 404 elsewhere and records the start
 * of every requested range.
 * =========================================================================================== */

struct Server {
    port: u16,
    ranges: Arc<Mutex<Vec<Option<usize>>>>,
}

impl Server {
    fn new(body: Vec<u8>, delay: Duration) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let ranges = Arc::new(Mutex::new(vec![]));
        let (body, log) = (Arc::new(body), ranges.clone());
        spawn(move || {
            for stream in listener.incoming().flatten() {
                let (body, log) = (body.clone(), log.clone());
                spawn(move || serve(stream, &body, &log, delay));
            }
        });
        Self { port, ranges }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}/{path}", self.port)
    }

    fn requests(&self) -> Vec<Option<usize>> {
        self.ranges.lock().unwrap().clone()
    }
}

fn serve(
    mut stream: TcpStream,
    body: &[u8],
    log: &Mutex<Vec<Option<usize>>>,
    delay: Duration,
) -> Option<()> {
    let mut lines = BufReader::new(stream.try_clone().ok()?).lines();
    let first = lines.next()?.ok()?;
    let mut range = None;
    for line in lines {
        let line = line.ok()?.to_ascii_lowercase();
        if line.is_empty() {
            break;
        }
        if let Some(r) = line.strip_prefix("range: bytes=") {
            let (a, b) = r.split_once('-')?;
            range = Some((
                a.parse::<usize>().ok()?,
                b.parse().map_or(body.len(), |end: usize| end + 1),
            ));
        }
    }
    log.lock().unwrap().push(range.map(|r| r.0));
    if !first.starts_with("GET /ok ") {
        let reply = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        return stream.write_all(reply).ok();
    }
    let (start, end) = range.unwrap_or((0, body.len()));
    let status = match range {
        Some(_) => format!(
            "206 Partial Content\r\nContent-Range: bytes {start}-{}/{}",
            end - 1,
            body.len()
        ),
        None => "200 OK".into(),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        end - start
    )
    .ok()?;
    for chunk in body[start..end].chunks(16 * 1024) {
        stream.write_all(chunk).ok()?;
        sleep(delay);
    }
    Some(())
}

fn wait_for(aria: &Aria2, gid: &str, done: impl Fn(&Status) -> bool) -> Status {
    let limit = Instant::now() + WAIT;
    loop {
        let status = aria.status(gid).unwrap();
        if done(&status) {
            return status;
        }
        assert!(Instant::now() < limit, "not finished: {status:?}");
        sleep(Duration::from_millis(30));
    }
}

fn finish(aria: &Aria2, gid: &str) -> Status {
    wait_for(aria, gid, |s| {
        matches!(s.state, State::Complete | State::Error(_))
    })
}

fn error(status: Status) -> String {
    match status.state {
        State::Error(e) => e,
        other => panic!("expected an error: {other:?}"),
    }
}

fn gone(pid: u32) -> bool {
    if cfg!(unix) {
        return !Path::new(&format!("/proc/{pid}")).exists();
    }
    let filter = format!("PID eq {pid}");
    let list = Command::new("tasklist")
        .args(["/NH", "/FI", &filter])
        .output();
    !String::from_utf8_lossy(&list.unwrap().stdout).contains("aria2c")
}

/* =============================================================================================
 * Downloading and resuming
 * ---------------------------------------------------------------------------------------------
 * Pausing before closing, as Windows does, is tried on every system. Closing has to be quick:
 * Polaris waits for it every time it pauses.
 * =========================================================================================== */

#[test]
fn complete_segmented_download() {
    let (tmp, body) = (Temp::new(), data(4_000_000));
    let hash = tmp.sha256(&body);
    let server = Server::new(body.clone(), Duration::from_millis(5));
    let aria = Aria2::start(2).unwrap();
    let gid = aria
        .add(&server.url("ok"), &tmp.0, "game ñ.iso", Some(&hash))
        .unwrap();
    let status = finish(&aria, &gid);
    assert_eq!(status.state, State::Complete);
    assert_eq!((status.done, status.total), (4_000_000, 4_000_000));
    assert!(fs::read(tmp.0.join("game ñ.iso")).unwrap() == body);
    assert!(server.requests().len() > 1, "not segmented");
}

#[test]
fn hash_mismatch() {
    let tmp = Temp::new();
    let server = Server::new(data(100_000), Duration::ZERO);
    let aria = Aria2::start(1).unwrap();
    let gid = aria
        .add(&server.url("ok"), &tmp.0, "a.iso", Some(&"0".repeat(64)))
        .unwrap();
    let e = error(finish(&aria, &gid));
    assert!(e.contains("hash does not match"), "{e}");
}

#[test]
fn stops_and_resumes() {
    stop_and_resume(drop);
}

#[test]
fn stops_and_resumes_by_pausing() {
    stop_and_resume(|mut aria| {
        aria.pause_all();
        aria.child.get_mut().kill().unwrap();
    });
}

fn stop_and_resume(close: impl Fn(Aria2)) {
    let (tmp, body) = (Temp::new(), data(6_000_000));
    let hash = tmp.sha256(&body);
    let slow = Server::new(body.clone(), Duration::from_millis(250));
    let aria = Aria2::start(1).unwrap();
    let gid = aria
        .add(&slow.url("ok"), &tmp.0, "a.iso", Some(&hash))
        .unwrap();
    wait_for(&aria, &gid, |s| s.done > 1_000_000);
    assert_ne!(aria.status(&gid).unwrap().state, State::Complete);
    let closing = Instant::now();
    close(aria);
    assert!(closing.elapsed() < Duration::from_secs(2));
    assert!(tmp.0.join("a.iso.aria2").exists());

    let fast = Server::new(body.clone(), Duration::ZERO);
    let aria = Aria2::start(1).unwrap();
    let gid = aria
        .add(&fast.url("ok"), &tmp.0, "a.iso", Some(&hash))
        .unwrap();
    assert_eq!(finish(&aria, &gid).state, State::Complete);
    let requests = fast.requests();
    println!("ranges on resume: {requests:?}");
    assert!(
        requests.iter().flatten().any(|start| *start > 0),
        "{requests:?}"
    );
    assert!(fs::read(tmp.0.join("a.iso")).unwrap() == body);
    assert!(!tmp.0.join("a.iso.aria2").exists());
}

#[test]
fn error_404() {
    let tmp = Temp::new();
    let server = Server::new(vec![], Duration::ZERO);
    let aria = Aria2::start(1).unwrap();
    let gid = aria
        .add(&server.url("missing"), &tmp.0, "a.iso", None)
        .unwrap();
    let e = error(finish(&aria, &gid));
    assert!(e.contains("404"), "{e}");
}

#[test]
fn keeps_existing_files() {
    let (tmp, body) = (Temp::new(), data(50_000));
    let hash = tmp.sha256(&body);
    let server = Server::new(body.clone(), Duration::ZERO);
    let aria = Aria2::start(1).unwrap();
    let file = tmp.0.join("a.iso");
    for old in [&body[..], &body[..1000], b"other"] {
        fs::write(&file, old).unwrap();
        assert!(aria.add(&server.url("ok"), &tmp.0, "a.iso", None).is_err());
        let with_hash = aria.add(&server.url("ok"), &tmp.0, "a.iso", Some(&hash));
        if old == body {
            let status = aria.status(&with_hash.unwrap()).unwrap();
            assert_eq!(status.state, State::Complete);
            assert_eq!((status.done, status.total), (50_000, 50_000));
        } else {
            assert!(with_hash.is_err());
        }
        assert!(fs::read(&file).unwrap() == old);
    }
    assert!(server.requests().is_empty());
}

#[test]
fn rejects_malicious_input() {
    let tmp = Temp::new();
    let aria = Aria2::start(1).unwrap();
    for name in [
        "", " ", ".", "..", "../a", "/etc/a", "a/b", "a\\b", "a\nb", "a\0", "a.aria2",
    ] {
        assert!(
            aria.add("http://127.0.0.1:1/", &tmp.0, name, None).is_err(),
            "{name:?}"
        );
    }
    for url in [
        "",
        "ftp://x/a",
        "file:///etc/passwd",
        "magnet:?xt=urn:btih:0",
        "http://x/a\nout=b",
    ] {
        assert!(aria.add(url, &tmp.0, "a", None).is_err(), "{url:?}");
    }
    let bad_hash = aria.add("http://127.0.0.1:1/", &tmp.0, "a", Some("abc"));
    assert!(bad_hash.is_err());
}

/* =============================================================================================
 * Process
 * ---------------------------------------------------------------------------------------------
 * To see that aria2c dies with Polaris, the test runs itself again and that copy exits without
 * cleaning up.
 * =========================================================================================== */

#[test]
fn process_is_isolated_and_closed_on_drop() {
    let aria = Aria2::start(1).unwrap();
    let pid = aria.child.borrow().id();
    #[cfg(unix)]
    check_process(pid, &aria.secret);
    drop(aria);
    assert!(gone(pid));
}

#[cfg(unix)]
fn check_process(pid: u32, secret: &str) {
    let cmdline = fs::read_to_string(format!("/proc/{pid}/cmdline")).unwrap();
    assert!(!cmdline.contains(secret));
    let conf = cmdline.split('\0').find(|a| a.ends_with("aria2.conf"));
    assert!(!Path::new(conf.unwrap()).exists());
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let group = stat.rsplit(") ").next().unwrap().split(' ').nth(2).unwrap();
    assert_eq!(group, pid.to_string());
}

#[test]
fn retries_when_the_port_is_busy() {
    let busy = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let busy_port = busy.local_addr().unwrap().port();
    spawn(move || busy.incoming().for_each(drop));
    let mut first = true;
    let aria = Aria2::start_on(1, || {
        if std::mem::take(&mut first) {
            Ok(busy_port)
        } else {
            free_port()
        }
    })
    .unwrap();
    assert_ne!(aria.port, busy_port);
}

#[test]
fn aria2_dies_with_polaris() {
    const VAR: &str = "POLARIS_TEST_ORPHAN";
    if let Some(file) = std::env::var_os(VAR) {
        let aria = Aria2::start(1).unwrap();
        fs::write(file, aria.child.borrow().id().to_string()).unwrap();
        std::process::exit(0);
    }
    let tmp = Temp::new();
    let file = tmp.0.join("pid");
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::aria2_dies_with_polaris"])
        .env(VAR, &file)
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    let pid = fs::read_to_string(file).unwrap().parse().unwrap();
    let limit = Instant::now() + WAIT;
    while !gone(pid) {
        assert!(Instant::now() < limit, "aria2c {pid} is still alive");
        sleep(Duration::from_millis(100));
    }
}

#[test]
fn verifies_sha1() {
    let (tmp, body) = (Temp::new(), data(50_000));
    let server = Server::new(body.clone(), Duration::ZERO);
    let aria = Aria2::start(1).unwrap();
    fs::write(tmp.0.join("reference"), &body).unwrap();
    let hash = hash_of(&tmp.0.join("reference"), 40).unwrap();
    assert_eq!(hash.len(), 40);
    fs::write(tmp.0.join("abc"), "abc").unwrap();
    let known = hash_of(&tmp.0.join("abc"), 40).unwrap();
    assert_eq!(known, "a9993e364706816aba3e25717850c26c9cd0d89d");
    let gid = aria
        .add(&server.url("ok"), &tmp.0, "a", Some(&hash))
        .unwrap();
    assert_eq!(finish(&aria, &gid).state, State::Complete);
    let again = aria
        .add(&server.url("ok"), &tmp.0, "a", Some(&hash))
        .unwrap();
    assert_eq!(aria.status(&again).unwrap().state, State::Complete);
    let bad = "0".repeat(40);
    let gid = aria
        .add(&server.url("ok"), &tmp.0, "b", Some(&bad))
        .unwrap();
    let e = error(finish(&aria, &gid));
    assert!(e.contains("hash does not match"), "{e}");
}

#[test]
fn a_dead_server_is_offline_and_not_an_error() {
    let tmp = Temp::new();
    let aria = Aria2::start(1).unwrap();
    assert!(aria.alive());
    let port = free_port().unwrap();
    let gid = aria
        .add(&format!("http://127.0.0.1:{port}/a"), &tmp.0, "a", None)
        .unwrap();
    let status = wait_for(&aria, &gid, |s| {
        !matches!(s.state, State::Waiting | State::Active)
    });
    assert!(matches!(status.state, State::Offline(_)), "{status:?}");
}

#[test]
fn removed_download_stops() {
    let tmp = Temp::new();
    let server = Server::new(data(6_000_000), Duration::from_millis(250));
    let aria = Aria2::start(1).unwrap();
    let gid = aria.add(&server.url("ok"), &tmp.0, "a", None).unwrap();
    wait_for(&aria, &gid, |s| s.done > 0);
    aria.remove(&gid).unwrap();
    error(finish(&aria, &gid));
}
