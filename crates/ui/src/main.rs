/* =============================================================================================
 * Entry point
 * ---------------------------------------------------------------------------------------------
 * On Windows it has no console, which would open behind the window.
 * =========================================================================================== */

#![cfg_attr(windows, windows_subsystem = "windows")]

use slint::ComponentHandle;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rows = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => return polaris_ui::start(""),
        [link] if link.starts_with(polaris_ui::SCHEME) => return polaris_ui::start(link),
        ["--demo"] => 0,
        ["--demo", rows] => rows.parse()?,
        _ => anyhow::bail!("usage: polaris360 [polaris360:LINK | --demo [ROWS]]"),
    };
    Ok(polaris_ui::window(Some(rows))?.run()?)
}
