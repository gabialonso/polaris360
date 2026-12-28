/* =============================================================================================
 * The real program, with aria2c and a local server
 * ---------------------------------------------------------------------------------------------
 * The server answers any path, with ranges and a delay per 16 KiB.
 * =========================================================================================== */

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::Arc,
    sync::atomic::{AtomicU64, Ordering},
    thread::{sleep, spawn},
    time::Duration,
};

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("cli-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn polaris(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_polaris"));
        command
            .args(args)
            .env("XDG_DATA_HOME", &self.0)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    fn downloads(&self) -> PathBuf {
        self.0.join("polaris360/downloads")
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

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

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/* =============================================================================================
 * A whole download
 * ---------------------------------------------------------------------------------------------
 * A packed content package that `polaris_xbox::detect` recognizes goes from the link to the
 * list of games.
 * =========================================================================================== */

fn package() -> Vec<u8> {
    let mut data = vec![0; 0x1800];
    data[..4].copy_from_slice(b"LIVE");
    data[0x344..0x34c].copy_from_slice(&[0, 0, 0, 2, 0, 0, 0, 2]);
    data[0x354..0x358].copy_from_slice(&0x1234_ABCDu32.to_be_bytes());
    data[0x360..0x364].copy_from_slice(&0xFFED_0001u32.to_be_bytes());
    data[0x411..0x417].copy_from_slice(b"\0M\0a\0p");
    data
}

fn serve_map(dir: &Dir) -> String {
    let source = dir.0.join("map");
    let archive = dir.0.join("map.zip");
    fs::write(&source, package()).unwrap();
    let packed = Command::new("7z")
        .args(["a", "-bso0", "--"])
        .args([&archive, &source])
        .status()
        .unwrap();
    assert!(packed.success());
    server(fs::read(&archive).unwrap(), Arc::default())
}

fn check_map(dir: &Dir) {
    let group = dir.downloads().join("map");
    let queue = stdout(&dir.polaris(&["queue"]).output().unwrap());
    let game = "Map  STFS, content type 00000002  TitleID FFED0001  MediaID 1234ABCD";
    assert!(queue.contains("map: detect, done"), "{queue}");
    assert!(queue.contains(game), "{queue}");
    let extracted = group.join("extracted");
    let output = dir
        .polaris(&["detect", extracted.to_str().unwrap()])
        .output();
    assert!(stdout(&output.unwrap()).contains(game));
}

#[test]
fn downloads_extracts_and_lists() {
    let dir = Dir::new("whole");
    let url = serve_map(&dir);
    let output = dir.polaris(&["add", &format!("{url}/map.zip")]).output();
    let output = output.unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    check_map(&dir);
}

#[test]
fn a_closed_pipe_does_not_panic() {
    let dir = Dir::new("pipe");
    let mut child = dir.polaris(&["queue"]).spawn().unwrap();
    drop(child.stdout.take());
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

/* =============================================================================================
 * Ctrl+C
 * ---------------------------------------------------------------------------------------------
 * Only on Linux: Windows has no way to send it to a single program. A fake 7-Zip that never
 * ends stands for a long extraction.
 * =========================================================================================== */

#[cfg(unix)]
mod ctrl_c {
    use std::{os::unix::fs::PermissionsExt, process::Child, time::Instant};

    use super::*;

    fn data(len: usize) -> Vec<u8> {
        let mut x = 1u32;
        (0..len)
            .map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (x >> 24) as u8
            })
            .collect()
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

    #[test]
    fn stops_with_ctrl_c_and_resumes() {
        let dir = Dir::new("resume");
        let body = data(8_000_000);
        let delay = Arc::new(AtomicU64::new(300));
        let url = server(body.clone(), delay.clone());
        let file = dir.downloads().join("game.bin/game.bin");
        let control = file.with_file_name("game.bin.aria2");

        let link = format!("{}/game.bin", url.replace("//", "//user:secret@"));
        let child = dir.polaris(&["add", &link]).spawn().unwrap();
        wait("some data", || {
            fs::metadata(&file).is_ok_and(|meta| meta.len() > 0)
        });
        let output = interrupt(child);
        assert_eq!(output.status.code(), Some(130), "{output:?}");
        assert!(stdout(&output).contains("polaris resume"), "{output:?}");
        assert!(!stdout(&output).contains("secret"), "{output:?}");
        assert!(control.exists(), "it was not stopped halfway");
        let queue = stdout(&dir.polaris(&["queue"]).output().unwrap());
        assert!(queue.starts_with("pending"), "{queue}");

        delay.store(0, Ordering::Relaxed);
        let output = dir.polaris(&["resume"]).output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert!(fs::read(&file).unwrap() == body);
        assert!(!control.exists());
    }

    #[test]
    fn stops_while_extracting_and_resumes() {
        let dir = Dir::new("extract");
        let url = serve_map(&dir);

        let bin = dir.0.join("bin");
        let started = dir.0.join("pid");
        fs::create_dir(&bin).unwrap();
        fs::write(
            bin.join("7zz"),
            format!(
                "#!/bin/sh\n[ \"$1\" = x ] || exec 7z \"$@\"\necho $$ > '{}'\nexec sleep 60\n",
                started.display()
            ),
        )
        .unwrap();
        fs::set_permissions(bin.join("7zz"), fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
        let child = dir
            .polaris(&["add", &format!("{url}/map.zip")])
            .env("PATH", path)
            .spawn()
            .unwrap();
        wait("the extraction", || {
            fs::read_to_string(&started).is_ok_and(|pid| pid.ends_with('\n'))
        });
        let start = Instant::now();
        let output = interrupt(child);
        assert_eq!(output.status.code(), Some(130), "{output:?}");
        assert!(start.elapsed() < Duration::from_secs(20));
        let pid = fs::read_to_string(&started).unwrap();
        assert!(!Path::new("/proc").join(pid.trim()).exists());
        let group = dir.downloads().join("map");
        let left: Vec<_> = fs::read_dir(&group)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(left, ["map.zip"]);

        let output = dir.polaris(&["resume"]).output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        check_map(&dir);
    }
}
