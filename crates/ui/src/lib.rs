mod demo;
mod engine;
mod table;

use slint::{ComponentHandle, Global, Image, Model, ModelRc, VecModel};
use std::{cell::RefCell, rc::Rc};
use polaris_core::{File, Group};
use table::{Game, Table};
use engine::Engine;

slint::include_modules!();

/// Builds the main window. When `demo` is `None` the core is connected and the
/// window shows the real queue; `demo` is the number of sample rows otherwise.
pub fn window(demo: Option<usize>) -> Result<App, slint::PlatformError> {
    // Select the winit windowing backend explicitly so the window opens on
    // Wayland (native) or X11 (via XWayland). Without this, Slint with
    // `default-features = false` does not auto-select any platform backend.
    // This must happen before any other Slint call that touches the platform.
    let backend = i_slint_backend_winit::Backend::new()?;
    slint::platform::set_platform(Box::new(backend))
        .map_err(slint::PlatformError::SetPlatformError)?;
    slint::set_xdg_app_id("polaris360")?;
    let app = App::new()?;
    Theme::get(&app).set_reduce_motion(system_reduces_motion());
    app.set_folder("No conectado al motor aún".into());

    let table = if let Some(demo) = demo {
        let mut t = Table::new(demo::games(demo));
        t.ticked.extend(8..12);
        app.set_folder("~/Games".into());
        app.set_drives(model(demo::drives()));
        app.set_drive_index(0);
        app.set_activity("Descargando a 19.6 MB/s, convirtiendo 1 juego".into());
        app.set_disk("212 GB libres en este equipo".into());
        t
    } else {
        Table::new(Vec::new())
    };

    let screen = Rc::new(RefCell::new(Screen {
        table,
        rows: Rc::default(),
        shown: vec![],
        page: Page::Queue,
        case: None,
    }));
    app.set_rows(ModelRc::from(screen.borrow().rows.clone()));
    screen.borrow_mut().show(&app);

    let engine = if demo.is_none() {
        match Engine::open() {
            Ok(e) => Some(e),
            Err(e) => {
                app.set_notice(format!("No se pudo abrir la cola: {e:#}").into());
                None
            }
        }
    } else {
        None
    };
    if let Some(engine) = engine.as_ref() {
        if let Err(e) = engine.refresh_screen(&mut screen.borrow_mut(), &app) {
            app.set_notice(format!("No se pudo abrir la cola: {e:#}").into());
        }
    }

    // Every input changes the table and then updates what is on screen.
    macro_rules! on {
        ($setter:ident, |$table:ident $(, $arg:ident)*| $body:expr) => {{
            let (weak, screen) = (app.as_weak(), screen.clone());
            app.$setter(move |$($arg),*| {
                let mut screen = screen.borrow_mut();
                let $table = &mut screen.table;
                $body;
                screen.show(&weak.unwrap());
            });
        }};
    }
    on!(on_opened, |t, page| t.open(page));
    on!(on_search, |t, text| t.search(&text));
    on!(on_filter, |t, filter| t.set_filter(filter));
    on!(on_sort, |t, column| t.sort_by(column));
    on!(on_click, |t, row, ctrl, shift| t.click(row as usize, ctrl, shift));
    on!(on_tick, |t, row| t.tick(row as usize));
    on!(on_context, |t, row| t.click(row as usize, false, false));
    on!(on_move, |t, delta, shift| t.step(delta as isize, shift));
    on!(on_tick_all, |t| t.tick_all());

    app.on_is_text(|data| data.has_plain_text());
    app.on_dropped_text(|data| data.plain_text().unwrap_or_default());

    let weak = app.as_weak();
    let screen_for_action = screen.clone();
    let engine_for_action = Rc::new(RefCell::new(engine));
    let engine_for_links = engine_for_action.clone();
    app.on_action(move |action| {
        let app = weak.unwrap();
        let mut engine = engine_for_action.borrow_mut();
        let mut screen = screen_for_action.borrow_mut();
        match action {
            Action::AddLinks => {
                app.set_notice("Pegá los enlaces en el campo de arriba y presioná Enter.".into());
            }
            Action::Pause => {
                if let Some(e) = engine.as_mut() {
                    match e.pause() {
                        Ok(()) => app.set_notice("Descargas pausadas.".into()),
                        Err(e) => app.set_notice(format!("No se pudo pausar: {e:#}").into()),
                    }
                }
            }
            Action::Retry => {
                if let Some(e) = engine.as_mut() {
                    match e.retry_failed() {
                        Ok(n) => app.set_notice(format!("Reencolados: {n}").into()),
                        Err(e) => app.set_notice(format!("Reintento falló: {e:#}").into()),
                    }
                    let _ = e.refresh_screen(&mut screen, &app);
                }
            }
            Action::Remove => {
                if let Some(e) = engine.as_mut() {
                    match e.remove_selected(&mut screen.table) {
                        Ok(n) => app.set_notice(format!("Eliminados: {n}").into()),
                        Err(e) => app.set_notice(format!("No se pudo eliminar: {e:#}").into()),
                    }
                    let _ = e.refresh_screen(&mut screen, &app);
                }
            }
            Action::ChangeImage => {
                app.set_notice("Cambiar imagen no está conectado aún.".into());
            }
            Action::Copy => {
                if let Some(e) = engine.as_mut() {
                    match e.copy_to_usb(&mut screen.table) {
                        Ok(n) => app.set_notice(format!("Copiando {n} juego(s) a USB…").into()),
                        Err(e) => app.set_notice(format!("No se pudo copiar: {e:#}").into()),
                    }
                }
            }
            Action::ChangeFolder => {
                app.set_notice("Cambiar carpeta no está conectado aún.".into());
            }
        }
        screen.show(&app);
    });

    let screen_for_links = screen.clone();
    let weak_for_links = app.as_weak();
    app.on_add_links(move |text| {
        let app = weak_for_links.unwrap();
        let mut engine = engine_for_links.borrow_mut();
        let mut screen = screen_for_links.borrow_mut();
        let links: Vec<String> = text
            .split_whitespace()
            .map(|s| s.to_owned())
            .collect();
        if links.is_empty() {
            return;
        }
        match engine.as_mut() {
            Some(e) => {
                match e.add_links(&links) {
                    Ok(n) => {
                        app.set_notice(format!("Se añadieron {n} archivo(s). Iniciando descarga…").into());
                        let _ = e.download(app.as_weak());
                        let _ = e.refresh_screen(&mut screen, &app);
                    }
                    Err(err) => app.set_notice(format!("Error: {err:#}").into()),
                }
            }
            None => app.set_notice("Motor no disponible (modo demo).".into()),
        }
        screen.show(&app);
    });

    Ok(app)
}

fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::from(Rc::new(VecModel::from(items)))
}

pub(crate) struct Screen {
    table: Table,
    rows: Rc<VecModel<Row>>,
    /// Game, tick and current mark of each row already in `rows`.
    shown: Vec<(usize, bool, bool)>,
    /// The page `rows` was built for.
    page: Page,
    /// The game whose case is on screen.
    case: Option<usize>,
}

impl Screen {
    fn show(&mut self, app: &App) {
        let table = &self.table;
        let current = table.current();
        let new: Vec<_> = table
            .rows
            .iter()
            .map(|&g| (g, table.ticked.contains(&g), Some(g) == current))
            .collect();
        let row = |&(g, ticked, current): &(usize, bool, bool)| {
            row(&table.games[g], table.page, ticked, current)
        };
        // The status text depends on the page, so a page change rebuilds every row.
        if new.len() == self.shown.len() && table.page == self.page {
            for (i, key) in new.iter().enumerate() {
                if *key != self.shown[i] {
                    self.rows.set_row_data(i, row(key));
                }
            }
        } else {
            self.rows.set_vec(new.iter().map(row).collect::<Vec<_>>());
        }
        self.shown = new;
        self.page = table.page;

        app.set_current_row(table.current_row().map_or(-1, |row| row as i32));
        app.set_ticked_here(table.ticked_here() as i32);
        app.set_page_total(table.count(table.page, Filter::All) as i32);
        app.set_copy_count(table.to_copy().count() as i32);
        app.set_copy_size(table.to_copy().map(|g| g.size).sum());
        app.set_queue_count(table.count(Page::Queue, Filter::All) as i32);
        app.set_library_count(table.count(Page::Library, Filter::All) as i32);
        app.set_missing_count(table.count(Page::Covers, Filter::NoCover) as i32);
        app.set_filters(model(filters(table)));
        app.set_current_filter(table.filter());
        app.set_has_sort(table.sort().is_some());
        if let Some((column, ascending)) = table.sort() {
            app.set_sorted(column);
            app.set_ascending(ascending);
        }
        if let Some(game) = current {
            app.set_detail(detail(&table.games[game], table.page));
        }
        if current.is_some() && current != self.case {
            self.case = current;
            let case = current.map_or(slint::Image::default(), |g| table.games[g].case.clone());
            let show_b = !app.get_show_b();
            if show_b { app.set_case_b(case) } else { app.set_case_a(case) }
            app.set_show_b(show_b);
        }
    }
}

impl Screen {
    /// Replaces the game list with the current queue contents (files + detected groups).
    pub(crate) fn set_queue(&mut self, files: Vec<File>, groups: Vec<Group>) {
        let mut games: Vec<Game> = Vec::new();

        for file in files {
            let state = match file.state.as_str() {
                "pending" => State::Waiting,
                "downloading" => State::Working,
                "done" => State::Ready,
                "error" => State::Failed,
                _ => State::Waiting,
            };
            let lower = file.name.to_ascii_lowercase();
            let format = if lower.ends_with(".iso") { "ISO" }
                else if lower.ends_with(".rar") { "RAR" }
                else if lower.ends_with(".7z") { "7Z" }
                else if lower.ends_with(".zip") { "ZIP" }
                else { "File" };
            let size = file.size.map_or(0.0, |s| s as f32 / 1_000_000_000.0);
            let status = file.message.unwrap_or_else(|| file.state.clone());
            games.push(Game {
                name: file.name,
                title_id: String::new(),
                size,
                format,
                step: -1,
                progress: -1.0,
                state,
                status,
                speed: "",
                time_left: "",
                source: "",
                in_queue: true,
                in_library: false,
                on_usb: false,
                thumb: Default::default(),
                case: Default::default(),
            });
        }

        for group in groups {
            let name = group.name();
            if group.games.is_empty() {
                let state = match group.state.as_str() {
                    "done" => State::Ready,
                    "error" => State::Failed,
                    "password needed" => State::Waiting,
                    "working" => State::Working,
                    _ => State::Waiting,
                };
                games.push(Game {
                    name: name.clone(),
                    title_id: String::new(),
                    size: 0.0,
                    format: "Group",
                    step: if group.step == "detect" { 4 } else { 2 },
                    progress: -1.0,
                    state,
                    status: group.message.unwrap_or_else(|| group.state.clone()),
                    speed: "",
                    time_left: "",
                    source: "",
                    in_queue: false,
                    in_library: true,
                    on_usb: false,
                    thumb: Default::default(),
                    case: Default::default(),
                });
            }
            for game in &group.games {
                let kind = match game.kind.as_str() {
                    "ISO" => "ISO",
                    "XEX folder" => "XEX",
                    "XBE folder (original Xbox)" => "XBE",
                    "GOD" => "GOD",
                    "incomplete GOD" => "GOD",
                    s if s.starts_with("STFS") => "STFS",
                    _ => "File",
                };
                let title_id = format!("{:08X}", game.title_id);
                games.push(Game {
                    name: game.name.clone().unwrap_or_else(|| name.clone()),
                    title_id,
                    size: 0.0,
                    format: kind,
                    step: 6,
                    progress: -1.0,
                    state: State::Ready,
                    status: "Listo para copiar".into(),
                    speed: "",
                    time_left: "",
                    source: "",
                    in_queue: false,
                    in_library: true,
                    on_usb: false,
                    thumb: Default::default(),
                    case: Default::default(),
                });
            }
        }

        self.table.set_games(games);
    }

    /// Updates a single group after a core event (extract/detect step changed).
    pub(crate) fn table_changed(&mut self, _group: &Group) {
        // The window re-reads from the queue on the next show(); kept for future use.
    }
}

fn filters(table: &Table) -> Vec<FilterChip> {
    let filters: &[(Filter, &str)] = match table.page {
        Page::Queue => &[
            (Filter::All, "Todos"),
            (Filter::Active, "En progreso"),
            (Filter::Ready, "Listo"),
            (Filter::Problems, "Problemas"),
        ],
        Page::Covers => &[(Filter::All, "Todos"), (Filter::NoCover, "Faltantes")],
        _ => &[(Filter::All, "Todos"), (Filter::NotOnUsb, "No en USB")],
    };
    let chip = |&(filter, label): &(Filter, &str)| FilterChip {
        filter,
        label: format!("{label} {}", table.count(table.page, filter)).into(),
    };
    filters.iter().map(chip).collect()
}

fn status(game: &Game, page: Page, ticked: bool) -> (&str, Tone) {
    let missing = game.case == slint::Image::default();
    match page {
        Page::Queue if game.state == State::Failed => (&game.status, Tone::Bad),
        Page::Queue if game.state == State::Ready => (&game.status, Tone::Good),
        Page::Queue => (&game.status, Tone::Plain),
        Page::Covers if missing => ("Faltante", Tone::Bad),
        Page::Covers => ("Listo", Tone::Plain),
        _ if game.on_usb => ("En USB", Tone::Plain),
        Page::Usb if ticked => ("Se copiará", Tone::Good),
        Page::Library if missing => ("Sin portada", Tone::Bad),
        Page::Library => ("Listo para copiar", Tone::Plain),
        _ => ("No seleccionado", Tone::Plain),
    }
}

fn progress(game: &Game, page: Page) -> f32 {
    if page == Page::Queue { game.progress } else { -1.0 }
}

fn row(game: &Game, page: Page, ticked: bool, current: bool) -> Row {
    let (status, tone) = status(game, page, ticked);
    Row {
        name: (&game.name).into(),
        detected: !game.title_id.is_empty(),
        thumb: game.thumb.clone(),
        size: game.size,
        status: status.into(),
        tone,
        progress: progress(game, page),
        ticked,
        current,
    }
}

fn detail(game: &Game, page: Page) -> Detail {
    let page = if page == Page::Usb { Page::Library } else { page };
    let (status, tone) = status(game, page, false);
    let size = format!("{:.1} GB", game.size);
    let facts = [
        ("Speed", game.speed),
        ("Time left", game.time_left),
        ("Size", &size),
        ("Format", game.format),
        ("TitleID", &game.title_id),
        ("From", game.source),
    ];
    let facts = facts.iter().filter(|(_, value)| !value.is_empty());
    Detail {
        name: (&game.name).into(),
        status: status.into(),
        tone,
        progress: progress(game, page),
        step: if page == Page::Queue { game.step } else { -1 },
        facts: model(
            facts
                .map(|&(label, value)| Fact { label: label.into(), value: value.into() })
                .collect(),
        ),
    }
}

/// Slint reads this setting only on Windows, so ask the desktop portal on Linux.
#[cfg(target_os = "linux")]
fn system_reduces_motion() -> bool {
    let read = || -> zbus::Result<bool> {
        let reply = zbus::blocking::Connection::session()?.call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.Settings"),
            "ReadOne",
            &("org.freedesktop.appearance", "reduced-motion"),
        )?;
        let value: zbus::zvariant::OwnedValue = reply.body().deserialize()?;
        Ok(u32::try_from(value)? == 1)
    };
    read().unwrap_or(false)
}

#[cfg(not(target_os = "linux"))]
fn system_reduces_motion() -> bool {
    false
}
