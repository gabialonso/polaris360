/* =============================================================================================
 * Links from web pages
 * ---------------------------------------------------------------------------------------------
 * `polaris360:https://…`, which any page can offer. Nothing is looked up or downloaded until
 * the user accepts.
 * =========================================================================================== */

use crate::i18n::t;
#[cfg(target_os = "linux")]
use std::sync::mpsc::Sender;
use std::sync::mpsc::{Receiver, channel};

use anyhow::Result;
use slint::{ComponentHandle, Model};

use crate::{App, Offer, model};

pub const SCHEME: &str = "polaris360:";

/* =============================================================================================
 * One window
 * ---------------------------------------------------------------------------------------------
 * On Linux, a second start hands its link to the open window over D-Bus, and an empty link only
 * calls for it. Without a session bus each window works on its own.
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

pub fn start(link: &str) -> Result<()> {
    let (sender, links) = channel();
    let _ = sender.send(link.to_owned());
    #[cfg(target_os = "linux")]
    let claim = claim(sender);
    #[cfg(target_os = "linux")]
    if matches!(claim, Err(zbus::Error::NameTaken)) {
        let bus = zbus::blocking::Connection::session()?;
        bus.call_method(Some(NAME), PATH, Some(NAME), "Open", &link)?;
        return Ok(());
    }
    let app = crate::window(None)?;
    listen(&app, links);
    app.run()?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn claim(sender: Sender<String>) -> zbus::Result<zbus::blocking::Connection> {
    zbus::blocking::connection::Builder::session()
        .and_then(|bus| bus.serve_at(PATH, Inbox(sender)))
        .and_then(|bus| bus.name(NAME))
        .and_then(|bus| {
            bus.allow_name_replacements(false)
                .replace_existing_names(false)
                .build()
        })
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
