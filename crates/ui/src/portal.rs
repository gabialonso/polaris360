/* =============================================================================================
 * File chooser
 * ---------------------------------------------------------------------------------------------
 * The one of the system, for a folder or an image. It blocks until the user answers and gives
 * nothing if they cancel. On Linux it is the portal of the desktop, and it listens before asking
 * so that the answer cannot be missed. On Windows it opens over the window that asked for it.
 * SAFETY: COM is started on this thread and stopped after the last use, and the path it gives is
 * copied before it is released.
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

#[cfg(windows)]
pub fn pick(title: &str, folder: bool) -> Result<Option<PathBuf>> {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
    let picked = ask(title, folder);
    unsafe { CoUninitialize() };
    Ok(picked?)
}

#[cfg(windows)]
fn ask(title: &str, folder: bool) -> windows::core::Result<Option<PathBuf>> {
    use windows::Win32::Foundation::ERROR_CANCELLED;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    use windows::core::{HSTRING, w};

    unsafe {
        let mut process = 0;
        let front = GetForegroundWindow();
        GetWindowThreadProcessId(front, Some(&mut process));
        let owner = (process == std::process::id()).then_some(front);

        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetTitle(&HSTRING::from(title))?;
        let mut options = dialog.GetOptions()? | FOS_FORCEFILESYSTEM;
        if folder {
            options |= FOS_PICKFOLDERS;
        } else {
            dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
                pszName: w!("PNG, JPEG"),
                pszSpec: w!("*.png;*.jpg;*.jpeg"),
            }])?;
        }
        dialog.SetOptions(options)?;
        match dialog.Show(owner) {
            Err(err) if err.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
            shown => shown?,
        }
        let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let picked = PathBuf::from(path.to_hstring().to_os_string());
        CoTaskMemFree(Some(path.0.cast()));
        Ok(Some(picked))
    }
}
