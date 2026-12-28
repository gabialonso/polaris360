/* =============================================================================================
 * Downloads
 * ---------------------------------------------------------------------------------------------
 * Runs its own `aria2c` and drives it over JSON-RPC.
 * =========================================================================================== */

use std::cell::RefCell;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use sha2::Sha256;

#[cfg(test)]
mod tests;

/* =============================================================================================
 * State of a download
 * ---------------------------------------------------------------------------------------------
 * An offline state means the network may be at fault, not the file. An identifier with our own
 * prefix is a file that was already complete and verified, without aria2.
 * =========================================================================================== */

const VERIFIED: &str = "verified:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Waiting,
    Active,
    Complete,
    Offline(String),
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub state: State,
    pub done: u64,
    pub total: u64,
    pub speed: u64,
}

/* =============================================================================================
 * Process
 * ---------------------------------------------------------------------------------------------
 * The secret travels in a private configuration file that is deleted once aria2c has read it,
 * and never through a proxy. Another process may take the port between choosing it and using
 * it, so starting is tried several times. Messages are asked for in English to tell errors
 * apart. Windows takes 2 s to give up on a closed port, hence the short timeout.
 * =========================================================================================== */

pub struct Aria2 {
    child: RefCell<Child>,
    agent: ureq::Agent,
    port: u16,
    secret: String,
}

impl Aria2 {
    pub fn start(max_downloads: u32) -> Result<Self> {
        Self::start_on(max_downloads, free_port)
    }

    fn start_on(max_downloads: u32, mut next_port: impl FnMut() -> Result<u16>) -> Result<Self> {
        ensure!(
            max_downloads > 0,
            "at least one download at a time is needed"
        );
        let mut last = None;
        for _ in 0..5 {
            let mut aria = Self::spawn(max_downloads, next_port()?)?;
            match aria.wait_ready() {
                Ok(()) => return Ok(aria),
                Err(e) => {
                    let _ = aria.child.get_mut().kill();
                    let _ = aria.child.get_mut().wait();
                    last = Some(e);
                }
            }
        }
        Err(last.unwrap()).context("aria2c did not start after 5 attempts")
    }

    fn spawn(max_downloads: u32, port: u16) -> Result<Self> {
        let secret = random_hex()?;
        let conf_dir = std::env::temp_dir().join(format!("polaris-aria2-{}", random_hex()?));
        #[cfg_attr(windows, expect(unused_mut))]
        let mut dir = DirBuilder::new();
        let mut file = OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
            dir.mode(0o700);
            file.mode(0o600);
        }
        dir.create(&conf_dir)?;
        let _cleanup = RemoveDir(&conf_dir);
        let conf = conf_dir.join("aria2.conf");
        file.write(true).create_new(true).open(&conf)?.write_all(
            format!(
                "enable-rpc=true\n\
                     rpc-listen-all=false\n\
                     rpc-listen-port={port}\n\
                     rpc-secret={secret}\n\
                     stop-with-process={}\n\
                     max-concurrent-downloads={max_downloads}\n\
                     no-netrc=true\n\
                     continue=true\n\
                     allow-overwrite=false\n\
                     auto-file-renaming=false\n\
                     follow-torrent=false\n\
                     follow-metalink=false\n\
                     file-allocation=none\n\
                     disk-cache=64M\n\
                     auto-save-interval=5\n\
                     split=8\n\
                     max-connection-per-server=8\n\
                     min-split-size=1M\n",
                std::process::id()
            )
            .as_bytes(),
        )?;

        let mut command = Command::new("aria2c");
        detach(&mut command);
        let child = command
            .arg("--conf-path")
            .arg(&conf)
            .env("LC_ALL", "C.UTF-8")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("could not run aria2c")?;
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(5)))
            .build()
            .into();
        let mut aria = Self {
            child: child.into(),
            agent,
            port,
            secret,
        };
        aria.wait_listening();
        Ok(aria)
    }

    fn wait_listening(&mut self) {
        let limit = Instant::now() + Duration::from_secs(5);
        let address = ([127, 0, 0, 1], self.port).into();
        let patience = Duration::from_millis(200);
        while Instant::now() < limit
            && matches!(self.child.get_mut().try_wait(), Ok(None))
            && TcpStream::connect_timeout(&address, patience).is_err()
        {
            sleep(Duration::from_millis(20));
        }
    }

    fn wait_ready(&mut self) -> Result<()> {
        if let Some(code) = self.child.get_mut().try_wait()? {
            bail!("aria2c exited on startup ({code})");
        }
        self.call("aria2.getVersion", vec![]).map(drop)
    }

    fn call(&self, method: &str, params: Vec<Value>) -> Result<Value> {
        let mut all = vec![json!(format!("token:{}", self.secret))];
        all.extend(params);
        let body = json!({"jsonrpc": "2.0", "id": "polaris", "method": method, "params": all});
        let text = self
            .agent
            .post(format!("http://127.0.0.1:{}/jsonrpc", self.port))
            .header("Content-Type", "application/json")
            .send(body.to_string())
            .context("aria2c is not responding")?
            .body_mut()
            .read_to_string()?;
        let mut reply: Value =
            serde_json::from_str(&text).context("invalid response from aria2c")?;
        if let Some(message) = reply["error"]["message"].as_str() {
            bail!("aria2c: {message}");
        }
        ensure!(
            reply.get("result").is_some(),
            "invalid response from aria2c"
        );
        Ok(reply["result"].take())
    }

    /* =========================================================================================
     * Downloads over JSON-RPC
     * -----------------------------------------------------------------------------------------
     * Partial downloads are resumed. A file without its `.aria2` is not ours to change, because
     * aria2 would append data to it: with a hash it is verified and accepted if it matches, and
     * anything else is an error. A refused connection has no error code of its own.
     * ======================================================================================= */

    pub fn add(&self, url: &str, dir: &Path, name: &str, hash: Option<&str>) -> Result<String> {
        check_url(url)?;
        check_name(name)?;
        if let Some(hash) = hash {
            ensure!(
                matches!(hash.len(), 40 | 64) && hash.bytes().all(|b| b.is_ascii_hexdigit()),
                "invalid hash"
            );
        }
        let dir = std::path::absolute(dir)?;
        let file = dir.join(name);
        match fs::symlink_metadata(&file) {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("could not read {}", file.display())),
            Ok(meta) => {
                ensure!(
                    meta.is_file(),
                    "{} already exists and is not a file",
                    file.display()
                );
                if !dir.join(format!("{name}.aria2")).try_exists()? {
                    let Some(hash) = hash else {
                        bail!(
                            "{} already exists; it will not be overwritten",
                            file.display()
                        );
                    };
                    ensure!(
                        hash_of(&file, hash.len())?.eq_ignore_ascii_case(hash),
                        "{} already exists and its hash does not match; it will not be overwritten",
                        file.display()
                    );
                    return Ok(format!("{VERIFIED}{}", meta.len()));
                }
            }
        }

        let dir = dir.to_str().context("the folder is not valid UTF-8")?;
        let mut options = json!({"dir": dir, "out": name});
        if let Some(hash) = hash {
            options["checksum"] = json!(format!(
                "{}={hash}",
                if hash.len() == 40 { "sha-1" } else { "sha-256" }
            ));
        }
        let gid = self.call("aria2.addUri", vec![json!([url]), options])?;
        Ok(gid.as_str().context("aria2c did not return a GID")?.into())
    }

    pub fn remove(&self, gid: &str) -> Result<()> {
        self.call("aria2.forceRemove", vec![json!(gid)]).map(drop)
    }

    pub fn alive(&self) -> bool {
        matches!(self.child.borrow_mut().try_wait(), Ok(None))
    }

    pub fn status(&self, gid: &str) -> Result<Status> {
        if let Some(len) = gid.strip_prefix(VERIFIED) {
            let len = len.parse()?;
            return Ok(Status {
                state: State::Complete,
                done: len,
                total: len,
                speed: 0,
            });
        }
        let s = self.call("aria2.tellStatus", vec![json!(gid)])?;
        let text = |key: &str| s[key].as_str().unwrap_or_default();
        let number = |key: &str| {
            text(key)
                .parse::<u64>()
                .with_context(|| format!("aria2c returned an invalid {key}"))
        };
        Ok(Status {
            state: match text("status") {
                "waiting" | "paused" => State::Waiting,
                "active" => State::Active,
                "complete" => State::Complete,
                "removed" => State::Error("download cancelled".into()),
                "error" => {
                    let (code, message) = (text("errorCode"), text("errorMessage"));
                    let error = error_text(code, message);
                    if matches!(code, "2" | "6" | "19")
                        || message.contains("Failed to establish connection")
                        || message.contains("Network problem has occurred")
                    {
                        State::Offline(error)
                    } else {
                        State::Error(error)
                    }
                }
                other => bail!("unknown aria2c status: {other:?}"),
            },
            done: number("completedLength")?,
            total: number("totalLength")?,
            speed: number("downloadSpeed")?,
        })
    }
}

/* =============================================================================================
 * Closing
 * ---------------------------------------------------------------------------------------------
 * The Ctrl+C of the terminal does not reach aria2c: Polaris closes it, which saves its
 * progress. On Linux a signal is enough, since over RPC it would first wait 3 s. Windows has no
 * such signal: pausing saves the progress, and then there is nothing to lose by killing it.
 * =========================================================================================== */

#[cfg(unix)]
fn detach(command: &mut Command) {
    std::os::unix::process::CommandExt::process_group(command, 0);
}

#[cfg(windows)]
fn detach(command: &mut Command) {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::os::windows::process::CommandExt::creation_flags(command, CREATE_NO_WINDOW);
}

impl Aria2 {
    #[cfg(unix)]
    fn quit(&self) -> bool {
        Command::new("kill")
            .arg(self.child.borrow().id().to_string())
            .status()
            .is_ok_and(|status| status.success())
    }

    #[cfg(windows)]
    fn quit(&self) -> bool {
        self.pause_all();
        false
    }

    #[cfg(any(windows, test))]
    fn pause_all(&self) {
        let limit = Instant::now() + Duration::from_secs(10);
        let mut waiting = self.call("aria2.forcePauseAll", vec![]).is_ok();
        while waiting && Instant::now() < limit {
            sleep(Duration::from_millis(20));
            waiting = self
                .call("aria2.getGlobalStat", vec![])
                .is_ok_and(|stat| stat["numActive"] != "0");
        }
    }
}

impl Drop for Aria2 {
    fn drop(&mut self) {
        let quitting = self.alive() && self.quit();
        let child = self.child.get_mut();
        if quitting {
            let limit = Instant::now() + Duration::from_secs(10);
            while Instant::now() < limit && matches!(child.try_wait(), Ok(None)) {
                sleep(Duration::from_millis(20));
            }
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

struct RemoveDir<'a>(&'a Path);

impl Drop for RemoveDir<'_> {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.0);
    }
}

/* =============================================================================================
 * Checks and errors
 * ---------------------------------------------------------------------------------------------
 * Links, names and hashes come from the network. A name ending in `.aria2` would be mistaken
 * for the control file of another download. The codes are those of the EXIT STATUS section of
 * aria2c(1).
 * =========================================================================================== */

fn free_port() -> Result<u16> {
    Ok(TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port())
}

fn random_hex() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn check_url(url: &str) -> Result<()> {
    let scheme = url.split_once("://").map(|(s, _)| s.to_ascii_lowercase());
    ensure!(
        matches!(scheme.as_deref(), Some("http" | "https")),
        "only http and https links are accepted"
    );
    ensure!(
        !url.contains(|c: char| c.is_control() || c.is_whitespace()),
        "the link has spaces or control characters"
    );
    Ok(())
}

fn check_name(name: &str) -> Result<()> {
    ensure!(
        !name.trim().is_empty()
            && name != "."
            && name != ".."
            && !name.contains(|c: char| c == '/' || c == '\\' || c.is_control())
            && !name.to_ascii_lowercase().ends_with(".aria2"),
        "file name not allowed: {name:?}"
    );
    Ok(())
}

fn hash_of(file: &Path, len: usize) -> Result<String> {
    fn read<H: Digest + Write>(file: &Path) -> io::Result<String> {
        let mut hash = H::new();
        io::copy(
            &mut io::BufReader::with_capacity(1 << 20, File::open(file)?),
            &mut hash,
        )?;
        Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
    }
    if len == 40 {
        read::<Sha1>(file)
    } else {
        read::<Sha256>(file)
    }
    .with_context(|| format!("could not read {}", file.display()))
}

fn error_text(code: &str, message: &str) -> String {
    let text = match code {
        "2" => "the server took too long to respond",
        "3" | "4" => "the file does not exist on the server (404)",
        "6" => "the connection failed",
        "8" => "the server does not support resuming the download",
        "9" => "not enough disk space",
        "10" => "the partial file does not belong to this download",
        "11" => "that file is already being downloaded",
        "13" => "the file already exists; it will not be overwritten",
        "15" | "16" | "17" | "18" => "could not write to the destination folder",
        "19" => "the server was not found",
        "22" => "the server returned an error",
        "24" => "the server asks for a user name and password",
        "29" => "the server is overloaded; try again later",
        "32" => "the hash does not match: the file is damaged or is not the expected one",
        _ => "the download failed",
    };
    format!("{text} (aria2 {code}: {message})")
}
