/* =============================================================================================
 * File chooser
 * ---------------------------------------------------------------------------------------------
 * The one of the desktop, for a folder or an image. It blocks until the user answers and gives
 * nothing if they cancel. It listens before asking, so that the answer cannot be missed.
 * =========================================================================================== */

use std::path::PathBuf;

use anyhow::Result;

#[cfg(target_os = "linux")]
pub fn pick(title: &str, folder: bool) -> Result<Option<PathBuf>> {
    use anyhow::Context;
    use std::collections::HashMap;
    use zbus::zvariant::{OwnedValue, Value};

    let connection = zbus::blocking::Connection::session()?;
    let name = connection.unique_name().context("no name on the bus")?;
    let sender = name.trim_start_matches(':').replace('.', "_");
    let request = zbus::blocking::Proxy::new(
        &connection,
        "org.freedesktop.portal.Desktop",
        format!("/org/freedesktop/portal/desktop/request/{sender}/polaris"),
        "org.freedesktop.portal.Request",
    )?;
    let mut answers = request.receive_signal("Response")?;
    let mut options = HashMap::from([
        ("handle_token", Value::from("polaris")),
        ("directory", Value::from(folder)),
    ]);
    if !folder {
        let images = vec![(1u32, "image/png"), (1u32, "image/jpeg")];
        options.insert("filters", Value::from(vec![("PNG, JPEG", images)]));
    }
    connection.call_method(
        Some("org.freedesktop.portal.Desktop"),
        "/org/freedesktop/portal/desktop",
        Some("org.freedesktop.portal.FileChooser"),
        "OpenFile",
        &("", title, options),
    )?;
    let answer = answers.next().context("the file chooser closed")?;
    let body = answer.body();
    let (code, mut results): (u32, HashMap<String, OwnedValue>) = body.deserialize()?;
    if code != 0 {
        return Ok(None);
    }
    let uris = results.remove("uris").context("no file chosen")?;
    let uris = Vec::<String>::try_from(uris)?;
    let uri = url::Url::parse(uris.first().context("no file chosen")?)?;
    Ok(uri.to_file_path().ok())
}

#[cfg(not(target_os = "linux"))]
pub fn pick(_: &str, _: bool) -> Result<Option<PathBuf>> {
    anyhow::bail!("not available on this system yet")
}
