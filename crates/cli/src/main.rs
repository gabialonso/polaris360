/* =============================================================================================
 * Command line
 * ---------------------------------------------------------------------------------------------
 * The `polaris` binary: the whole process without a window. It speaks Spanish.
 * =========================================================================================== */

use std::{
    env, fs,
    io::{self, IsTerminal, Write},
    path::Path,
    process::{Command, ExitCode},
    sync::atomic::{AtomicBool, Ordering},
};

use anyhow::{Context, bail, ensure};
use polaris_core::{Event, ExtractError, Game, Group, Queue, Summary};

const USAGE: &str = "\
Uso:
  polaris add [--dir <carpeta>] <enlaces...>   añadir a la cola y descargar
  polaris resume                              reanudar lo pendiente
  polaris retry                               intentar de nuevo lo que falló
  polaris queue                               listar la cola y los juegos encontrados
  polaris password <grupo>                    extraer un grupo que necesita contraseña
  polaris extract <archivo> <nueva_carpeta>   extraer un ZIP, 7z o RAR
  polaris detect <carpeta>                    listar los juegos en una carpeta
  polaris doctor                              verificar las herramientas que Polaris necesita
  polaris cover <image> <TitleID: 8 hex digits> <output_folder>
  polaris god <iso> <carpeta_salida>
  polaris resolve <url de MediaFire>";

/* =============================================================================================
 * Output and arguments
 * ---------------------------------------------------------------------------------------------
 * Printing never fails, so that `polaris queue | head` does not panic.
 * =========================================================================================== */

macro_rules! say {
    ($($arg:tt)*) => {{
        let _ = writeln!(io::stdout(), $($arg)*);
    }};
}

fn parse_title_id(s: &str) -> Option<u32> {
    if s.len() != 8 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(s, 16).ok()
}

/* =============================================================================================
 * Doctor
 * ---------------------------------------------------------------------------------------------
 * Looks for the programs Polaris needs. Listing the RAR format is not enough for 7-Zip to
 * extract it: the codec has to be there.
 * =========================================================================================== */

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
    let mut rar = false;
    for (label, names, arg) in tools {
        let Some((name, output)) = names
            .iter()
            .find_map(|name| Some((*name, run_tool(name, arg)?)))
        else {
            if label == "unar" && rar {
                continue;
            }
            say!("FALTA  {label}: no instalado o no funciona");
            missing.push(label);
            continue;
        };
        say!(
            "OK       {name} {}",
            parse_version(&output).unwrap_or("(unknown version)")
        );
        if arg == "i" {
            rar = supports_rar(&output);
            if !rar {
                say!("         {name} no abre RAR; Polaris usa unar");
            }
        }
    }
    if !missing.is_empty() {
        bail!("faltan herramientas requeridas: {}", missing.join(", "));
    }
    Ok(())
}

fn cover(image: &Path, title_id: u32, out_dir: &Path) -> anyhow::Result<()> {
    let bytes = fs::read(image).with_context(|| format!("could not read {}", image.display()))?;
    let files = polaris_aurora::make_cover(&bytes, title_id, out_dir)?;
    say!(
        "Recurso: {}\nPNG:   {}",
        files.asset.display(),
        files.import_png.display()
    );
    Ok(())
}

fn god(iso: &Path, out_dir: &Path) -> anyhow::Result<()> {
    say!("GOD: {}", polaris_xbox::iso_to_god(iso, out_dir)?.display());
    Ok(())
}

/* =============================================================================================
 * Text from the network
 * ---------------------------------------------------------------------------------------------
 * Shown without control characters or bidirectional marks, which could make a name look like
 * another, and without the password a link may carry.
 * =========================================================================================== */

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
    for file in polaris_resolvers::resolve_mediafire(url)? {
        let size = file
            .size
            .map_or("desconocido".into(), |bytes| format!("{bytes} bytes"));
        say!(
            "Nombre: {}\nTamaño: {size}\nURL:  {}",
            clean(&file.name),
            clean(&file.url)
        );
    }
    Ok(())
}

/* =============================================================================================
 * Ctrl+C
 * ---------------------------------------------------------------------------------------------
 * The first one stops in order and saves the progress; the second leaves at once, and aria2c
 * exits on its own when Polaris is gone. While a password is typed nothing is running, so it
 * only restores the terminal.
 * =========================================================================================== */

static STOP: AtomicBool = AtomicBool::new(false);
static HIDDEN: AtomicBool = AtomicBool::new(false);

fn open_queue() -> anyhow::Result<Queue> {
    Queue::open(&polaris_core::data_dir()?)
}

fn catch_ctrl_c() -> anyhow::Result<()> {
    ctrlc::set_handler(|| {
        if HIDDEN.load(Ordering::Relaxed) {
            let _ = echo(true);
            std::process::exit(130);
        }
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

/* =============================================================================================
 * Password
 * ---------------------------------------------------------------------------------------------
 * Asked on the terminal without showing it. On Windows, SAFETY: the console handle belongs to
 * this process and the mode outlives both calls.
 * =========================================================================================== */

#[cfg(windows)]
fn echo(on: bool) -> anyhow::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Console::{ENABLE_ECHO_INPUT, GetConsoleMode, SetConsoleMode};
    let input = io::stdin().as_raw_handle();
    let mut mode = 0;
    let known = unsafe { GetConsoleMode(input, &mut mode) } != 0;
    ensure!(known, "a terminal is needed to type the password");
    let mode = if on {
        mode | ENABLE_ECHO_INPUT
    } else {
        mode & !ENABLE_ECHO_INPUT
    };
    ensure!(
        unsafe { SetConsoleMode(input, mode) } != 0,
        "could not hide the password"
    );
    HIDDEN.store(!on, Ordering::Relaxed);
    Ok(())
}

#[cfg(windows)]
fn read_line() -> io::Result<String> {
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(line)
}

#[cfg(unix)]
fn read_line() -> io::Result<String> {
    use io::BufRead;
    let mut line = String::new();
    io::BufReader::new(fs::File::open("/dev/tty")?).read_line(&mut line)?;
    Ok(line)
}

#[cfg(unix)]
fn echo(on: bool) -> anyhow::Result<()> {
    let status = Command::new("stty")
        .arg(if on { "echo" } else { "-echo" })
        .stdin(fs::File::open("/dev/tty").context("a terminal is needed to type the password")?)
        .status()
        .context("could not run stty")?;
    ensure!(status.success(), "could not hide the password");
    HIDDEN.store(!on, Ordering::Relaxed);
    Ok(())
}

fn ask_password() -> anyhow::Result<String> {
    echo(false)?;
    let _ = write!(io::stderr(), "Contraseña: ");
    let line = read_line();
    echo(true)?;
    let _ = writeln!(io::stderr());
    let line = line.context("could not read the password")?;
    let password = line.trim_end_matches(['\r', '\n']);
    ensure!(!password.is_empty(), "no se escribió contraseña");
    Ok(password.to_owned())
}

/* =============================================================================================
 * Queue
 * ---------------------------------------------------------------------------------------------
 * Adds, downloads and lists. The progress lines erase the previous ones, without wrapping long
 * names; after Ctrl+C nothing is erased, so that the closing notice stays.
 * =========================================================================================== */

fn add(links: &[&str], dir: Option<&Path>) -> anyhow::Result<ExitCode> {
    catch_ctrl_c()?;
    let mut queue = open_queue()?;
    let mut failed = 0;
    for link in links {
        if STOP.load(Ordering::Relaxed) {
            say!("No añadido: {}", clean(link));
            continue;
        }
        let added = polaris_resolvers::list(link)
            .and_then(|files| Ok((queue.add(&files, dir)?, files.len())));
        match added {
            Ok((added, total)) => say!(
                "Añadidos: {}, reencolados: {}, ya en la cola: {} ({})",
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

fn download(queue: &Queue, failed_links: usize) -> anyhow::Result<ExitCode> {
    let terminal = io::stdout().is_terminal();
    let mut drawn = 0;
    let summary = queue.download(&STOP, |event| {
        if drawn > 0 && !STOP.load(Ordering::Relaxed) {
            let _ = write!(io::stdout(), "\x1b[{drawn}A\r\x1b[J");
            drawn = 0;
        }
        match event {
            Event::Started(file) if !terminal => say!("Descargando: {}", clean(&file.name)),
            Event::Progress(active) if terminal => {
                for item in active {
                    let (done, total) = (item.status.done, item.status.total);
                    let percent = (done * 100).checked_div(total).unwrap_or(0);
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
            Event::Done(file) => say!("Listo: {}", clean(&file.path().to_string_lossy())),
            Event::Failed(file, message) => {
                say!("Error: {}: {}", clean(&file.name), clean(message));
            }
            Event::Group(group) => show_group(group),
            Event::Leftover(path) => say!(
                "Dejado por una extracción que se cortó, puedes borrarlo: {}",
                clean(&path.to_string_lossy())
            ),
            Event::Offline(reason, wait) => {
                say!("{}. Próximo intento en {} s", clean(reason), wait.as_secs());
            }
        }
        let _ = io::stdout().flush();
    })?;
    Ok(finish(&summary, failed_links))
}

fn finish(summary: &Summary, failed_links: usize) -> ExitCode {
    let failed = summary.failed + summary.groups_failed + failed_links;
    say!(
        "Descargados: {}, procesados: {}, esperando contraseña: {}, fallidos: {failed}",
        summary.done,
        summary.ready,
        summary.locked
    );
    if summary.interrupted {
        say!("Detenido. Para reanudar: polaris resume");
        return ExitCode::from(130);
    }
    if summary.offline {
        say!("Sin conexión: el resto sigue pendiente. Para reanudar: polaris resume");
    }
    if summary.failed + summary.groups_failed > 0 {
        say!("Para intentarlo de nuevo: polaris retry");
    }
    if failed > 0 || summary.locked > 0 || summary.offline {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn show_group(group: &Group) {
    let name = clean(&group.name());
    let message = clean(group.message.as_deref().unwrap_or_default());
    match group.state.as_str() {
        "working" => say!("Extrayendo: {name}"),
        "error" => say!("Error: {name}: {message}"),
        "password needed" => say!("{name}: {message}. Para escribirla: polaris password {name:?}"),
        "done" if group.games.is_empty() => say!("{name}: {message}"),
        "done" => {
            say!("Listo: {name}");
            group.games.iter().for_each(show_game);
        }
        _ => {}
    }
}

fn show_game(game: &Game) {
    say!(
        "    {}  {}  TitleID {:08X}  MediaID {:08X}  {}",
        clean(game.name.as_deref().unwrap_or("(unnamed)")),
        game.kind,
        game.title_id,
        game.media_id,
        clean(&game.path.to_string_lossy())
    );
}

fn password(name: &str) -> anyhow::Result<ExitCode> {
    catch_ctrl_c()?;
    let queue = open_queue()?;
    let group = queue.locked(name)?;
    let password = ask_password()?;
    let summary = queue.unlock(group, &password, &STOP, |event| {
        if let Event::Group(group) = event {
            show_group(group);
        }
    })?;
    Ok(finish(&summary, 0))
}

fn extract(archive: &Path, dest: &Path) -> anyhow::Result<ExitCode> {
    catch_ctrl_c()?;
    let result = match polaris_core::extract(archive, dest, None, &STOP) {
        Err(ExtractError::NeedsPassword) if !STOP.load(Ordering::Relaxed) => {
            polaris_core::extract(archive, dest, Some(&ask_password()?), &STOP)
        }
        result => result,
    };
    if result.is_err() && STOP.load(Ordering::Relaxed) {
        return Ok(ExitCode::from(130));
    }
    result?;
    say!("Extraído: {}", clean(&dest.to_string_lossy()));
    Ok(ExitCode::SUCCESS)
}

fn detect(dir: &Path) -> anyhow::Result<()> {
    let games = polaris_core::detect(dir)?;
    if games.is_empty() {
        say!(
            "No se reconoció ningún juego en {}",
            clean(&dir.to_string_lossy())
        );
    }
    games.iter().for_each(show_game);
    Ok(())
}

fn resume(retry_failed: bool) -> anyhow::Result<ExitCode> {
    catch_ctrl_c()?;
    let queue = open_queue()?;
    if retry_failed {
        say!("Reencolados: {}", queue.retry_failed()?);
    }
    download(&queue, 0)
}

fn show_queue() -> anyhow::Result<()> {
    let queue = open_queue()?;
    let files = queue.list()?;
    if files.is_empty() {
        say!("La cola está vacía");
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
    for group in queue.groups()? {
        say!(
            "{}: {}, {}{}",
            clean(&group.name()),
            group.step,
            group.state,
            group
                .message
                .as_ref()
                .map_or(String::new(), |message| format!("  ({})", clean(message)))
        );
        group.games.iter().for_each(show_game);
    }
    Ok(())
}

/* =============================================================================================
 * Entry point
 * ---------------------------------------------------------------------------------------------
 * Arguments are read as `args_os`: a path on Linux may not be UTF-8.
 * =========================================================================================== */

fn usage_error(message: &str) -> ExitCode {
    eprintln!("{message}\n\n{USAGE}");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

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
                _ => return usage_error("Faltan enlaces o uno es inválido"),
            }
        }
        ("resume", []) => resume(false),
        ("retry", []) => resume(true),
        ("queue", []) => show_queue().map(ok),
        ("password", [group]) => match group.to_str() {
            Some(group) => password(group),
            None => return usage_error("Grupo inválido"),
        },
        ("extract", [archive, dest]) => extract(archive, dest),
        ("detect", [dir]) => detect(dir).map(ok),
        ("doctor", []) => doctor().map(ok),
        ("cover", [image, id, out_dir]) => match id.to_str().and_then(parse_title_id) {
            Some(id) => cover(image, id, out_dir).map(ok),
            None => return usage_error("TitleID inválido: debe tener 8 dígitos hexadecimales"),
        },
        ("god", [iso, out_dir]) => god(iso, out_dir).map(ok),
        ("resolve", [url]) => match url.to_str() {
            Some(url) => resolve(url).map(ok),
            None => return usage_error("URL inválida"),
        },
        _ => return usage_error("Argumentos inválidos"),
    };
    match result {
        Ok(code) => code,
        Err(err) => {
            eprintln!("Error: {}", clean(&format!("{err:#}")));
            ExitCode::FAILURE
        }
    }
}

/* =============================================================================================
 * Tests
 * ---------------------------------------------------------------------------------------------
 * The listing of a 7-Zip that reads RAR is written by hand, not captured.
 * =========================================================================================== */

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

    #[test]
    fn rar_needs_the_codec_not_just_the_format() {
        let format = "Formats:\n 0  ...F..................  Rar5     rar r00       R a r ! 1A 07 01 00\n\nCodecs:\n";
        assert!(!supports_rar(format));
        assert!(supports_rar(&format!(
            "{format} 0  ED     40305 Rar5\n\nHashers:\n"
        )));
    }
}
