use slint::ComponentHandle;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let demo = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => None,
        ["--demo"] => Some(0),
        ["--demo", rows] => Some(rows.parse()?),
        _ => anyhow::bail!("usage: polaris360 [--demo [ROWS]]"),
    };
    Ok(polaris_ui::window(demo)?.run()?)
}
