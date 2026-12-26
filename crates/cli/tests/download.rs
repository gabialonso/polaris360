//! The real program, with aria2c and a local server.

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    sync::Arc,
    sync::atomic::{AtomicU64, Ordering},
    thread::{sleep, spawn},
    time::{Duration, Instant},
};

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("cli-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn forja(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_forja"));
        command
            .args(args)
            .env("XDG_DATA_HOME", &self.0)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    fn downloads(&self) -> PathBuf {
        self.0.join("forja360/downloads")
    }
}

impl Drop for Dir {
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

/// Serves `body` at any path, with ranges and `delay` milliseconds per 16 KiB.
fn server(body: Vec<u8>, delay: Arc<AtomicU64>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let body = Arc::new(body);
    spawn(move || {
        for stream in listener.incoming().flatten() {
            let (body, delay) = (body.clone(), delay.clone());
            spawn(move || serve(stream, &body, &delay));
        }
    });
    format!("http://{address}")
}

fn serve(mut stream: TcpStream, body: &[u8], delay: &AtomicU64) -> Option<()> {
    let mut lines = BufReader::new(stream.try_clone().ok()?).lines();
    let head = lines.next()?.ok()?.starts_with("HEAD ");
    let mut range = None;
    for line in lines {
        let line = line.ok()?.to_ascii_lowercase();
        if line.is_empty() {
            break;
        }
        if let Some((start, end)) = line
            .strip_prefix("range: bytes=")
            .and_then(|range| range.split_once('-'))
        {
            let end = end.parse().map_or(body.len(), |end: usize| end + 1);
            range = Some((start.parse::<usize>().ok()?, end));
        }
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
        "HTTP/1.1 {status}\r\nETag: \"v1\"\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        end - start
    )
    .ok()?;
    if head {
        return Some(());
    }
    for chunk in body[start..end].chunks(16 * 1024) {
        stream.write_all(chunk).ok()?;
        sleep(Duration::from_millis(delay.load(Ordering::Relaxed)));
    }
    Some(())
}

fn wait(what: &str, ready: impl Fn() -> bool) {
    let limit = Instant::now() + Duration::from_secs(30);
    while !ready() {
        assert!(Instant::now() < limit, "timed out: {what}");
        sleep(Duration::from_millis(50));
    }
}

fn interrupt(child: Child) -> Output {
    let pid = child.id().to_string();
    let killed = Command::new("kill").args(["-INT", &pid]).status().unwrap();
    assert!(killed.success());
    child.wait_with_output().unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn stops_with_ctrl_c_and_resumes() {
    let dir = Dir::new("resume");
    let body = data(8_000_000);
    let delay = Arc::new(AtomicU64::new(300));
    let url = server(body.clone(), delay.clone());
    let file = dir.downloads().join("game.bin/game.bin");
    let control = file.with_file_name("game.bin.aria2");

    let link = format!("{}/game.bin", url.replace("//", "//user:secret@"));
    let child = dir.forja(&["add", &link]).spawn().unwrap();
    wait("some data", || {
        fs::metadata(&file).is_ok_and(|meta| meta.len() > 0)
    });
    let output = interrupt(child);
    assert_eq!(output.status.code(), Some(130), "{output:?}");
    assert!(stdout(&output).contains("forja resume"), "{output:?}");
    assert!(!stdout(&output).contains("secret"), "{output:?}");
    assert!(control.exists(), "it was not stopped halfway");
    let queue = stdout(&dir.forja(&["queue"]).output().unwrap());
    assert!(queue.starts_with("pending"), "{queue}");

    delay.store(0, Ordering::Relaxed);
    let output = dir.forja(&["resume"]).output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(fs::read(&file).unwrap() == body);
    assert!(!control.exists());
}

#[test]
fn a_closed_pipe_does_not_panic() {
    let dir = Dir::new("pipe");
    let mut child = dir.forja(&["queue"]).spawn().unwrap();
    drop(child.stdout.take());
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}
