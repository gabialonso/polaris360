use std::{
    env, fs,
    io::{self, IsTerminal, Write},
    path::Path,
    process::{Command, ExitCode},
    sync::atomic::{AtomicBool, Ordering},
};

use anyhow::{Context, bail};
use forja_core::{Event, Queue};

const USAGE: &str = "\
Usage:
  forja add [--dir <folder>] <links...>   add to the queue and download
  forja resume                            resume what is pending
  forja retry                             try again what failed
  forja queue                             list the queue
  forja doctor                            check the tools Forja needs
  forja cover <image> <TitleID: 8 hex digits> <output_folder>
  forja god <iso> <output_folder>
  forja resolve <MediaFire url>";

/// Writes to the terminal ignoring errors: with `forja queue | head`, println! would panic.
macro_rules! say {
    ($($arg:tt)*) => {{
        let _ = writeln!(io::stdout(), $($arg)*);
    }};
}

fn parse_title_id(s: &str) -> Option<u32> {
    // from_str_radix accepts a leading "+", hence the check on the digits.
    if s.len() != 8 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(s, 16).ok()
}

/// First word in the output that looks like a version ("26.06", "v1.10.7").
fn parse_version(output: &str) -> Option<&str> {
    output
        .split_whitespace()
        .map(|word| word.trim_start_matches('v'))
        .find(|word| {
            word.contains('.')
                && word
                    .split('.')
                    .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        })
}

/// Looks at the codecs of `7z i`: listing the Rar format alone is not enough to extract.
fn supports_rar(info: &str) -> bool {
    info.lines()
        .skip_while(|line| *line != "Codecs:")
        .take_while(|line| *line != "Hashers:")
        .any(|line| line.split_whitespace().any(|word| word.starts_with("Rar")))
}

fn run_tool(name: &str, arg: &str) -> Option<String> {
    match Command::new(name).arg(arg).env("LC_ALL", "C").output() {
        Ok(out) if out.status.success() => Some(String::from_utf8_lossy(&out.stdout).into_owned()),
        Ok(out) => {
            log::warn!("{name} {arg} failed ({})", out.status);
            None
        }
        Err(err) => {
            log::info!("could not run {name}: {err}");
            None
        }
    }
}

fn doctor() -> anyhow::Result<()> {
    let tools: [(&str, &[&str], &str); 3] = [
        ("aria2c", &["aria2c"], "--version"),
        ("7-Zip (7zz or 7z)", &["7zz", "7z"], "i"),
        ("unar", &["unar"], "--version"),
    ];
    let mut missing = Vec::new();
    for (label, names, arg) in tools {
        let Some((name, output)) = names
            .iter()
            .find_map(|name| Some((*name, run_tool(name, arg)?)))
        else {
            say!("MISSING  {label}: not installed or not working");
            missing.push(label);
            continue;
        };
        say!(
            "OK       {name} {}",
            parse_version(&output).unwrap_or("(unknown version)")
        );
        if arg == "i" {
            let rar = if supports_rar(&output) {
                "supports RAR"
            } else {
                "does not support RAR"
            };
            say!("         {name} {rar}; Forja extracts RAR files with unar");
        }
    }
    if !missing.is_empty() {
        bail!("required tools are missing: {}", missing.join(", "));
    }
    Ok(())
}

fn cover(image: &Path, title_id: u32, out_dir: &Path) -> anyhow::Result<()> {
    let bytes = fs::read(image).with_context(|| format!("could not read {}", image.display()))?;
    let files = forja_aurora::make_cover(&bytes, title_id, out_dir)?;
    say!(
        "Asset: {}\nPNG:   {}",
        files.asset.display(),
        files.import_png.display()
    );
    Ok(())
}

fn god(iso: &Path, out_dir: &Path) -> anyhow::Result<()> {
    say!("GOD: {}", forja_xbox::iso_to_god(iso, out_dir)?.display());
    Ok(())
}

/// Text from the network is printed without control characters.
///
/// Bidirectional marks could make a name look like another, and links may carry a password.
fn clean(s: &str) -> String {
    let mut clean = String::new();
    let mut rest = s;
    while let Some(start) = rest.find("://").map(|at| at + 3) {
        let (scheme, after) = rest.split_at(start);
        clean.push_str(scheme);
        let end = after
            .find(|c: char| matches!(c, '/' | '?' | '#' | '"') || c.is_whitespace())
            .unwrap_or(after.len());
        rest = match after[..end].rfind('@') {
            Some(at) => {
                clean.push_str("***");
                &after[at..]
            }
            None => after,
        };
    }
    clean.push_str(rest);
    clean.replace(
        |c: char| {
            c.is_control()
                || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        },
        "",
    )
}

fn resolve(url: &str) -> anyhow::Result<()> {
    for file in forja_resolvers::resolve_mediafire(url)? {
        let size = file
            .size
            .map_or("unknown".into(), |bytes| format!("{bytes} bytes"));
        say!(
            "Name: {}\nSize: {size}\nURL:  {}",
            clean(&file.name),
            clean(&file.url)
        );
    }
    Ok(())
}

static STOP: AtomicBool = AtomicBool::new(false);

fn open_queue() -> anyhow::Result<Queue> {
    Queue::open(&forja_core::data_dir()?)
}

fn catch_ctrl_c() -> anyhow::Result<()> {
    ctrlc::set_handler(|| {
        // Second time: leave now. aria2c exits on its own when it sees that Forja is gone.
        if STOP.swap(true, Ordering::Relaxed) {
            std::process::exit(130);
        }
        let _ = writeln!(
            io::stderr(),
            "\nClosing and saving progress… (it may take a few seconds; Ctrl+C again to quit now)"
        );
    })
    .context("could not set up Ctrl+C")
}

fn add(links: &[&str], dir: Option<&Path>) -> anyhow::Result<ExitCode> {
    catch_ctrl_c()?;
    let mut queue = open_queue()?;
    let mut failed = 0;
    for link in links {
        if STOP.load(Ordering::Relaxed) {
            say!("Not added: {}", clean(link));
            continue;
        }
        let added = forja_resolvers::list(link)
            .and_then(|files| Ok((queue.add(&files, dir)?, files.len())));
        match added {
            Ok((added, total)) => say!(
                "Added: {}, queued again: {}, already in the queue: {} ({})",
                added.new,
                added.requeued,
                total - added.new - added.requeued,
                clean(link)
            ),
            Err(err) => {
                failed += 1;
                say!("Error: {}: {}", clean(link), clean(&format!("{err:#}")));
            }
        }
    }
    download(&queue, failed)
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1e6)
}

/// `failed_links`: links that could not be added.
fn download(queue: &Queue, failed_links: usize) -> anyhow::Result<ExitCode> {
    let terminal = io::stdout().is_terminal();
    let mut drawn = 0;
    let summary = queue.download(&STOP, |event| {
        // After Ctrl+C nothing is erased: it would hide the closing notice.
        if drawn > 0 && !STOP.load(Ordering::Relaxed) {
            // Erases the previous progress lines.
            let _ = write!(io::stdout(), "\x1b[{drawn}A\r\x1b[J");
            drawn = 0;
        }
        match event {
            Event::Started(file) if !terminal => say!("Downloading: {}", clean(&file.name)),
            Event::Progress(active) if terminal => {
                for item in active {
                    let (done, total) = (item.status.done, item.status.total);
                    let percent = (done * 100).checked_div(total).unwrap_or(0);
                    // No line wrap: a long name is cut and does not break the erasing.
                    say!(
                        "\x1b[?7l{percent:3} %  {} of {}  {}/s  {}\x1b[?7h",
                        megabytes(done),
                        megabytes(total),
                        megabytes(item.status.speed),
                        clean(&item.file.name)
                    );
                }
                drawn = active.len();
            }
            Event::Started(_) | Event::Progress(_) => {}
            Event::Done(file) => say!("Done: {}", clean(&file.path().to_string_lossy())),
            Event::Failed(file, message) => {
                say!("Error: {}: {}", clean(&file.name), clean(message));
            }
            Event::Offline(reason, wait) => {
                say!("{}. Next attempt in {} s", clean(reason), wait.as_secs());
            }
        }
        let _ = io::stdout().flush();
    })?;
    let failed = summary.failed + failed_links;
    say!("Done: {}, failed: {failed}", summary.done);
    if summary.interrupted {
        say!("Stopped. To resume: forja resume");
        return Ok(ExitCode::from(130));
    }
    if summary.offline {
        say!("No connection: the rest is still pending. To resume: forja resume");
    }
    if summary.failed > 0 {
        say!("To try again: forja retry");
    }
    Ok(if failed > 0 || summary.offline {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

fn resume(retry_failed: bool) -> anyhow::Result<ExitCode> {
    catch_ctrl_c()?;
    let queue = open_queue()?;
    if retry_failed {
        say!("Queued again: {}", queue.retry_failed()?);
    }
    download(&queue, 0)
}

fn show_queue() -> anyhow::Result<()> {
    let files = open_queue()?.list()?;
    if files.is_empty() {
        say!("The queue is empty");
    }
    for file in files {
        say!(
            "{:<11}  {:>12}  {}{}",
            file.state,
            file.size.map_or("?".into(), megabytes),
            clean(&file.path().to_string_lossy()),
            file.message
                .map_or(String::new(), |message| format!("  ({})", clean(&message)))
        );
    }
    Ok(())
}

fn usage_error(message: &str) -> ExitCode {
    eprintln!("{message}\n\n{USAGE}");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    // args_os: Linux paths may not be UTF-8, and env::args() would panic.
    let args: Vec<_> = env::args_os().skip(1).collect();
    let args: Vec<&Path> = args.iter().map(Path::new).collect();
    log::info!("arguments: {}", clean(&format!("{args:?}")));

    let command = args
        .first()
        .and_then(|arg| arg.to_str())
        .unwrap_or_default();
    let ok = |()| ExitCode::SUCCESS;
    let result = match (command, args.get(1..).unwrap_or_default()) {
        ("add", rest) => {
            let (dir, links) = match rest {
                [flag, dir, links @ ..] if flag.as_os_str() == "--dir" => (Some(*dir), links),
                links => (None, links),
            };
            let links: Option<Vec<_>> = links
                .iter()
                .map(|link| link.to_str().filter(|link| !link.starts_with('-')))
                .collect();
            match links {
                Some(links) if !links.is_empty() => add(&links, dir),
                _ => return usage_error("Links are missing or one is invalid"),
            }
        }
        ("resume", []) => resume(false),
        ("retry", []) => resume(true),
        ("queue", []) => show_queue().map(ok),
        ("doctor", []) => doctor().map(ok),
        ("cover", [image, id, out_dir]) => match id.to_str().and_then(parse_title_id) {
            Some(id) => cover(image, id, out_dir).map(ok),
            None => return usage_error("Invalid TitleID: it must be 8 hexadecimal digits"),
        },
        ("god", [iso, out_dir]) => god(iso, out_dir).map(ok),
        ("resolve", [url]) => match url.to_str() {
            Some(url) => resolve(url).map(ok),
            None => return usage_error("Invalid URL"),
        },
        _ => return usage_error("Invalid arguments"),
    };
    match result {
        Ok(code) => code,
        Err(err) => {
            eprintln!("Error: {}", clean(&format!("{err:#}")));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEVEN_ZIP_FEDORA: &str = include_str!("../tests/fixtures/7z-i-26.06-fedora.txt");

    #[test]
    fn title_id() {
        assert_eq!(parse_title_id("4D5307E6"), Some(0x4D5307E6));
        assert_eq!(parse_title_id("4d5307e6"), Some(0x4D5307E6));
        for bad in [
            "",
            "4D5307E",
            "4D5307E60",
            "0x4D5307",
            "+4D5307E",
            "4D5307EG",
            "ññññ",
        ] {
            assert_eq!(parse_title_id(bad), None, "{bad}");
        }
    }

    #[test]
    fn versions_from_real_output() {
        let aria2 = "aria2 version 1.37.0\nCopyright (C) 2006, 2019 Tatsuhiro Tsujikawa\n";
        assert_eq!(parse_version(aria2), Some("1.37.0"));
        assert_eq!(parse_version(SEVEN_ZIP_FEDORA), Some("26.06"));
        assert_eq!(parse_version("v1.10.7\n"), Some("1.10.7"));
        assert_eq!(parse_version(""), None);
        assert_eq!(parse_version("no version\n"), None);
    }

    #[test]
    fn fedora_7z_has_no_rar() {
        assert!(!supports_rar(SEVEN_ZIP_FEDORA));
    }

    #[test]
    fn printed_text_is_clean() {
        for (text, shown) in [
            ("a\x1b[2J\u{202e}b\u{2066}", "a[2Jb"),
            ("http://user:pass@nas/a@b", "http://***@nas/a@b"),
            (
                "x: ftp://u:p@h, http://u:p@h?c \"https://u@h\"",
                "x: ftp://***@h, http://***@h?c \"https://***@h\"",
            ),
            ("https://host/a@b ñ", "https://host/a@b ñ"),
            ("://", "://"),
        ] {
            assert_eq!(clean(text), shown);
        }
    }

    // Written by hand: there was no 7-Zip with RAR support to capture this from.
    #[test]
    fn rar_needs_the_codec_not_just_the_format() {
        let format = "Formats:\n 0  ...F..................  Rar5     rar r00       R a r ! 1A 07 01 00\n\nCodecs:\n";
        assert!(!supports_rar(format));
        assert!(supports_rar(&format!(
            "{format} 0  ED     40305 Rar5\n\nHashers:\n"
        )));
    }
}
