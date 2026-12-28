/* =============================================================================================
 * Links from web pages
 * ---------------------------------------------------------------------------------------------
 * `polaris360:https://…`, which any page can offer. Nothing is looked up or downloaded until
 * the user accepts.
 * =========================================================================================== */

use std::sync::mpsc::{Receiver, Sender, channel};

use anyhow::Result;
use slint::{ComponentHandle, Model};

use crate::i18n::t;
use crate::{App, Offer, model};

pub const SCHEME: &str = "polaris360:";

/* =============================================================================================
 * One window
 * ---------------------------------------------------------------------------------------------
 * A second start hands its link to the open window and ends; an empty link only calls for it.
 * If the open window cannot be reached, each one works on its own.
 * =========================================================================================== */

pub fn start(link: &str) -> Result<()> {
    let (sender, links) = channel();
    let _ = sender.send(link.to_owned());
    let Some(_claim) = claim(link, sender)? else {
        return Ok(());
    };
    let app = crate::window(None)?;
    listen(&app, links);
    app.run()?;
    Ok(())
}

/* =============================================================================================
 * One window on Linux
 * ---------------------------------------------------------------------------------------------
 * The open window owns a name on the session bus while it lives.
 * =========================================================================================== */

#[cfg(target_os = "linux")]
const NAME: &str = "io.github.gabialonso.polaris360";
#[cfg(target_os = "linux")]
const PATH: &str = "/io/github/gabialonso/polaris360";

#[cfg(target_os = "linux")]
struct Inbox(Sender<String>);

#[cfg(target_os = "linux")]
#[zbus::interface(name = "io.github.gabialonso.polaris360")]
impl Inbox {
    fn open(&self, link: String) {
        let _ = self.0.send(link);
    }
}

#[cfg(target_os = "linux")]
fn claim(link: &str, sender: Sender<String>) -> Result<Option<impl Sized>> {
    let bus = zbus::blocking::connection::Builder::session()
        .and_then(|bus| bus.serve_at(PATH, Inbox(sender)))
        .and_then(|bus| bus.name(NAME))
        .and_then(|bus| {
            bus.allow_name_replacements(false)
                .replace_existing_names(false)
                .build()
        });
    if matches!(bus, Err(zbus::Error::NameTaken)) {
        let bus = zbus::blocking::Connection::session()?;
        bus.call_method(Some(NAME), PATH, Some(NAME), "Open", &link)?;
        return Ok(None);
    }
    Ok(Some(bus))
}

/* =============================================================================================
 * One window on Windows
 * ---------------------------------------------------------------------------------------------
 * The open window owns a pipe of its session, which only its user can write to and no other
 * computer can reach. The one that hands over its link lets the other come to the front. The
 * mutex tells the installer that the app is open. SAFETY: the names outlive the calls, the pipe
 * belongs to the file made from it, and the mutex is meant to last until the process ends.
 * =========================================================================================== */

#[cfg(windows)]
fn claim(link: &str, sender: Sender<String>) -> Result<Option<impl Sized>> {
    use std::os::windows::io::FromRawHandle;
    use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND};
    use windows::Win32::System::Pipes::{
        CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
    };
    use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::core::{HSTRING, w};

    let mut session = 0;
    unsafe { ProcessIdToSessionId(std::process::id(), &mut session)? };
    let name = format!(r"\\.\pipe\polaris360-{session}");
    let pipe = unsafe {
        CreateNamedPipeW(
            &HSTRING::from(&name),
            PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            0,
            MAX_LINK as u32,
            0,
            None,
        )
    };
    if !pipe.is_invalid() {
        let pipe = unsafe { std::fs::File::from_raw_handle(pipe.0) };
        std::thread::spawn(move || receive(&pipe, &sender));
    } else if hand_over(&name, link).is_ok() {
        return Ok(None);
    }
    Ok(Some(unsafe { CreateMutexW(None, false, w!("Polaris360")) }))
}

#[cfg(windows)]
const MAX_LINK: u64 = 64 << 10;

#[cfg(windows)]
fn receive(pipe: &std::fs::File, sender: &Sender<String>) {
    use std::io::Read;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Pipes::{ConnectNamedPipe, DisconnectNamedPipe};

    loop {
        let handle = HANDLE(pipe.as_raw_handle());
        let _ = unsafe { ConnectNamedPipe(handle, None) };
        let mut link = String::new();
        let read = pipe.take(MAX_LINK).read_to_string(&mut link);
        let _ = unsafe { DisconnectNamedPipe(handle) };
        if read.is_err() {
            std::thread::sleep(std::time::Duration::from_millis(100));
        } else if sender.send(link).is_err() {
            break;
        }
    }
}

#[cfg(windows)]
fn hand_over(pipe: &str, link: &str) -> Result<()> {
    use std::io::Write;
    use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    let mut tries = 0;
    let mut pipe = loop {
        match std::fs::OpenOptions::new().write(true).open(pipe) {
            Ok(pipe) => break pipe,
            Err(err) if tries == 20 => return Err(err.into()),
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(100)),
        }
        tries += 1;
    };
    pipe.write_all(link.as_bytes())?;
    Ok(pipe.sync_all()?)
}

/* =============================================================================================
 * Receiving links
 * ---------------------------------------------------------------------------------------------
 * Wayland does not let a window come to the front by itself, so the taskbar highlights it.
 * =========================================================================================== */

fn listen(app: &App, links: Receiver<String>) {
    let weak = app.as_weak();
    std::thread::spawn(move || {
        for (i, link) in links.into_iter().enumerate() {
            let shown = weak.upgrade_in_event_loop(move |app| {
                if let Some(offer) = parse(&link) {
                    let mut offers: Vec<_> = app.get_offers().iter().collect();
                    if !offers.contains(&offer) {
                        offers.push(offer);
                    }
                    app.invoke_show_offers(model(offers));
                } else if !link.is_empty() {
                    app.set_notice(t("That link is not valid").into());
                    app.set_notice_bad(true);
                }
                if i > 0 {
                    call(&app);
                }
            });
            if shown.is_err() {
                break;
            }
        }
    });
}

fn call(app: &App) {
    use i_slint_backend_winit::{WinitWindowAccessor, winit::window::UserAttentionType};
    app.window().set_minimized(false);
    app.window().with_winit_window(|window| {
        window.focus_window();
        window.request_user_attention(Some(UserAttentionType::Critical));
    });
}

fn parse(link: &str) -> Option<Offer> {
    let url = url::Url::parse(link.strip_prefix(SCHEME)?).ok()?;
    let web = matches!(url.scheme(), "http" | "https");
    web.then_some(Offer {
        site: url.host_str()?.into(),
        link: url.as_str().into(),
    })
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn only_web_links_with_their_real_site() {
        let site = |link| parse(link).map(|offer| offer.site.to_string());
        let real = site("polaris360:https://mediafire.com@example.org/a%20b.7z");
        assert_eq!(real.as_deref(), Some("example.org"));
        for bad in [
            "",
            "https://example.org/a.7z",
            "polaris360:",
            "polaris360:file:///etc/passwd",
            "polaris360:ftp://example.org/a.7z",
        ] {
            assert_eq!(site(bad), None, "{bad}");
        }
    }
}
