/* =============================================================================================
 * Window
 * ---------------------------------------------------------------------------------------------
 * Builds the Slint window, joins it to the engine and turns its state into what is shown.
 * =========================================================================================== */

mod demo;
mod engine;
mod games;
mod i18n;
mod link;
mod portal;
mod table;

use crate::i18n::t;
use engine::Engine;
pub use link::{SCHEME, start};
use slint::{
    CloseRequestResponse, ComponentHandle, Global, Image, Model, ModelRc, Timer, TimerMode,
    VecModel,
};
use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc, time::Duration};
use table::{Game, Table};

slint::include_modules!();

/* =============================================================================================
 * Building the window
 * ---------------------------------------------------------------------------------------------
 * With a number of rows it shows made-up games; without it, the real queue. The Slint backend
 * has to be set before any other call to it. Every input changes the table and then updates the
 * screen.
 * =========================================================================================== */

pub fn window(demo: Option<usize>) -> Result<App, slint::PlatformError> {
    let backend = i_slint_backend_winit::Backend::new()?;
    slint::platform::set_platform(Box::new(backend))
        .map_err(slint::PlatformError::SetPlatformError)?;
    slint::set_xdg_app_id("io.github.gabialonso.polaris360")?;
    let app = App::new()?;
    i18n::select("es").map_err(|err| slint::PlatformError::Other(err.to_string()))?;
    Theme::get(&app).set_reduce_motion(system_reduces_motion());

    let table = if let Some(demo) = demo {
        let mut t = Table::new(demo::games(demo));
        t.ticked.extend(8..12);
        app.set_folder("~/Games".into());
        app.set_drives(model(demo::drives()));
        app.set_drive_index(0);
        app.set_activity(i18n::t("Downloading at 19.6 MB/s, converting 1 game").into());
        app.set_disk(i18n::fill("{} GB free on this computer", &[&212]).into());
        t
    } else {
        Table::new(Vec::new())
    };

    let screen = Rc::new(RefCell::new(Screen {
        table,
        rows: Rc::default(),
        filters: vec![],
        case: None,
        covers: HashMap::new(),
        drives: vec![],
        device: None,
    }));
    app.set_rows(ModelRc::from(screen.borrow().rows.clone()));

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
    on!(on_click, |t, row, ctrl, shift| t.click(
        row as usize,
        ctrl,
        shift
    ));
    on!(on_tick, |t, row| t.tick(row as usize));
    on!(on_context, |t, row| t.click(row as usize, false, false));
    on!(on_move, |t, delta, shift| t.step(delta as isize, shift));
    on!(on_tick_all, |t| t.tick_all());
    on!(on_ask_remove, |t, menu| t.ask_remove(menu));
    on!(on_cancel_remove, |t| t.removing.clear());

    app.on_is_text(|data| data.has_plain_text());
    app.on_dropped_text(|data| data.plain_text().unwrap_or_default());

    if demo.is_none() {
        connect(&app, &screen, polaris_core::data_dir())?;
    }
    screen.borrow_mut().show(&app);
    Ok(app)
}

/* =============================================================================================
 * Joining it to the engine
 * ---------------------------------------------------------------------------------------------
 * Every action runs in the engine, says what went wrong and shows the result right away.
 * Closing during a copy asks first, and only a second close with the warning in sight stops it.
 * =========================================================================================== */

fn connect(
    app: &App,
    screen: &Rc<RefCell<Screen>>,
    data_dir: anyhow::Result<PathBuf>,
) -> Result<(), slint::PlatformError> {
    let engine = match data_dir.and_then(Engine::open) {
        Ok(engine) => Rc::new(RefCell::new(engine)),
        Err(err) => {
            app.set_notice(
                i18n::fill("Could not open the game list: {}", &[&format!("{err:#}")]).into(),
            );
            app.set_notice_bad(true);
            return Ok(());
        }
    };
    let saved = |key| engine.borrow().queue.setting(key).ok().flatten();
    let language = if saved("language").as_deref() == Some("en") {
        "en"
    } else {
        "es"
    };
    i18n::select(language).map_err(|err| slint::PlatformError::Other(err.to_string()))?;
    app.set_options(Options {
        downloads: saved("downloads").and_then(|n| n.parse().ok()).unwrap_or(2),
        iso_to_god: saved("iso").as_deref() != Some("xex"),
        language: language.into(),
    });

    let run = {
        let (weak, screen, engine) = (app.as_weak(), screen.clone(), engine.clone());
        move |action: &dyn Fn(&mut Engine, &mut Screen, &App) -> anyhow::Result<()>| {
            let app = weak.unwrap();
            let (mut engine, mut screen) = (engine.borrow_mut(), screen.borrow_mut());
            let result = action(&mut engine, &mut screen, &app)
                .and_then(|()| engine.tick())
                .and_then(|()| screen.read(&engine, &app));
            if let Err(err) = result {
                engine.say(games::friendly(&format!("{err:#}")), true);
            }
            screen.show(&app);
        }
    };
    run(&|_, _, _| Ok(()));

    let timer = Timer::default();
    let tick = run.clone();
    timer.start(TimerMode::Repeated, Duration::from_millis(500), move || {
        tick(&|_, _, _| Ok(()));
    });

    let go = run.clone();
    app.on_action(move |action| {
        go(&|engine, screen, app| {
            match action {
                Action::Pause if engine.paused => engine.paused = false,
                Action::Pause => engine.pause(),
                Action::Retry => engine.retry()?,
                Action::Remove | Action::DeleteFiles => {
                    let delete = action == Action::DeleteFiles;
                    for dir in &std::mem::take(&mut screen.table.removing) {
                        engine.remove(dir, delete)?;
                    }
                    if !delete {
                        let text =
                            t("Removed from the list. The files stay in the download folder");
                        engine.say(text, false);
                    }
                }
                Action::ChangeImage => {
                    if let Some(game) = screen.table.current() {
                        let id = u32::from_str_radix(&screen.table.games[game].title_id, 16)?;
                        engine.choose_cover(id);
                    }
                }
                Action::Copy => {
                    let games: Vec<_> = screen.table.to_copy().collect();
                    if let Some(drive) = screen.drive() {
                        engine.copy(&games, drive.clone())?;
                    }
                }
                Action::CancelCopy => engine.cancel_copy(),
                Action::Eject => {
                    if let Some(drive) = screen.drive() {
                        engine.eject(drive.clone());
                    }
                }
                Action::ChangeFolder => engine.choose_folder()?,
                Action::OpenFolder => {
                    let folder = engine.queue.folder()?;
                    std::fs::create_dir_all(&folder)?;
                    open(&folder)?;
                }
                Action::OpenGame => {
                    if let Some(game) = screen.table.current() {
                        open(&screen.table.games[game].dir)?;
                    }
                }
                Action::SaveOptions => {
                    let options = app.get_options();
                    let iso = if options.iso_to_god { "god" } else { "xex" };
                    engine.queue.set_setting("iso", iso)?;
                    let downloads = options.downloads.to_string();
                    engine.queue.set_setting("downloads", &downloads)?;
                    let language = options.language.to_string();
                    engine.queue.set_setting("language", &language)?;
                    i18n::select(&language)?;
                }
            }
            Ok(())
        });
    });
    let go = run.clone();
    app.on_add_links(move |text| go(&|engine, _, _| engine.add_links(&text)));
    let (go, weak) = (run.clone(), app.as_weak());
    app.on_accept_offers(move || {
        let offers = weak.unwrap().get_offers();
        let links: Vec<_> = offers.iter().map(|offer| offer.link).collect();
        go(&|engine, _, _| engine.add_links(&links.join(" ")));
    });
    let go = run.clone();
    app.on_unlock(move |password| {
        go(&|engine, screen, _| {
            if let Some(game) = screen.table.games.iter().find(|game| game.locked) {
                engine.queue.set_password(&game.dir, &password)?;
                engine.paused = false;
            }
            Ok(())
        });
    });
    let go = run;
    app.on_pick_drive(move |i| {
        go(&|engine, screen, _| {
            let drive = &screen.drives[i as usize];
            screen.device = Some(drive.device.clone());
            if drive.mount.is_none() {
                engine.mount(drive.clone());
            }
            Ok(())
        });
    });

    let weak = app.as_weak();
    app.window().on_close_requested(move || {
        let _ = &timer;
        let mut engine = engine.borrow_mut();
        let app = weak.unwrap();
        let warning = t("Copying to the USB. Close again to stop the copy");
        if engine.copying() && app.get_notice() != warning {
            app.set_notice(warning.into());
            app.set_notice_bad(true);
            return CloseRequestResponse::KeepWindowShown;
        }
        engine.close();
        CloseRequestResponse::HideWindow
    });
    Ok(())
}

fn open(folder: &std::path::Path) -> std::io::Result<()> {
    let opener = if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    std::process::Command::new(opener)
        .arg(folder)
        .spawn()
        .map(drop)
}

fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::from(Rc::new(VecModel::from(items)))
}

/* =============================================================================================
 * What is on screen
 * ---------------------------------------------------------------------------------------------
 * Models are changed in place, because replacing one would lose a click halfway. A picture is
 * empty until it is drawn.
 * =========================================================================================== */

struct Screen {
    table: Table,
    rows: Rc<VecModel<Row>>,
    filters: Vec<FilterChip>,
    case: Option<(usize, Image)>,
    covers: HashMap<String, (Image, Image)>,
    drives: Vec<polaris_usb::Drive>,
    device: Option<String>,
}

impl Screen {
    fn show(&mut self, app: &App) {
        let table = &self.table;
        let current = table.current();
        let new: Vec<_> = table
            .rows
            .iter()
            .map(|&g| {
                let ticked = table.ticked.contains(&g);
                row(&table.games[g], table.page, ticked, Some(g) == current)
            })
            .collect();
        if new.len() == self.rows.row_count() {
            for (i, row) in new.into_iter().enumerate() {
                if self.rows.row_data(i).as_ref() != Some(&row) {
                    self.rows.set_row_data(i, row);
                }
            }
        } else {
            self.rows.set_vec(new);
        }

        app.set_current_row(table.current_row().map_or(-1, |row| row as i32));
        app.set_ticked_here(table.ticked_here() as i32);
        app.set_page_total(table.count(table.page, Filter::All) as i32);
        let names: Vec<_> = table.to_remove().map(|g| &*g.name).collect();
        app.set_remove_count(names.len() as i32);
        app.set_remove_names(names.join("\n").into());
        app.set_copy_count(table.to_copy().count() as i32);
        app.set_copy_size(table.to_copy().map(|g| g.size).sum());
        app.set_queue_count(table.count(Page::Queue, Filter::All) as i32);
        app.set_library_count(table.count(Page::Library, Filter::All) as i32);
        app.set_missing_count(table.count(Page::Covers, Filter::NoCover) as i32);
        app.set_problem_count(table.count(Page::Queue, Filter::Problems) as i32);
        app.set_active_count(table.count(Page::Queue, Filter::Active) as i32);
        let locked = table.games.iter().find(|game| game.locked);
        app.set_locked_name(locked.map_or("", |game| &game.name).into());
        app.set_locked_status(locked.map_or("", |game| &game.status).into());
        let filters = filters(table);
        if filters != self.filters {
            app.set_filters(model(filters.clone()));
            self.filters = filters;
        }
        app.set_current_filter(table.filter());
        app.set_has_sort(table.sort().is_some());
        if let Some((column, ascending)) = table.sort() {
            app.set_sorted(column);
            app.set_ascending(ascending);
        }
        if let Some(game) = current {
            app.set_detail(detail(&table.games[game], table.page));
        }
        let case = current.map(|g| (g, table.games[g].case.clone()));
        if case.is_some() && case != self.case {
            let image = case
                .as_ref()
                .map(|(_, image)| image.clone())
                .unwrap_or_default();
            self.case = case;
            let show_b = !app.get_show_b();
            if show_b {
                app.set_case_b(image)
            } else {
                app.set_case_a(image)
            }
            app.set_show_b(show_b);
        }
    }

    fn read(&mut self, engine: &Engine, app: &App) -> anyhow::Result<()> {
        let (files, groups) = (engine.queue.list()?, engine.queue.groups()?);
        let mut live = engine.live();
        let mut games = games::games(files, groups, &live, engine.paused);
        for (id, (thumb, case)) in live.covers.drain(..) {
            let pictures = (Image::from_rgba8(thumb), Image::from_rgba8(case));
            self.covers.insert(id, pictures);
        }
        let mut new = Vec::new();
        for game in games.iter_mut().filter(|game| game.in_library) {
            let covers = self.covers.entry(game.title_id.clone()).or_insert_with(|| {
                new.extend(u32::from_str_radix(&game.title_id, 16));
                Default::default()
            });
            (game.thumb, game.case) = covers.clone();
        }
        if !new.is_empty() {
            engine.load_covers(new);
        }

        if live.drives != self.drives {
            self.drives.clone_from(&live.drives);
            app.set_drives(model(self.drives.iter().map(drive).collect()));
        }
        if self.drive().is_none() {
            let usable = self
                .drives
                .iter()
                .find(|d| problem(d).is_empty() && d.mount.is_some());
            self.device = usable.map(|drive| drive.device.clone());
        }
        let chosen = self.drive().map(|drive| drive.device.clone());
        let index = self
            .drives
            .iter()
            .position(|d| Some(&d.device) == chosen.as_ref());
        app.set_drive_index(index.map_or(-1, |i| i as i32));
        live.chosen = self.drive().and_then(|drive| drive.mount.clone());

        let copying = live.copying.clone();
        app.set_copying(copying.is_some());
        let (part, doing) = copying.unwrap_or_default();
        app.set_copy_progress(part);
        app.set_copy_text(doing.clone().into());
        app.set_paused(engine.paused);
        app.set_folder(engine.queue.folder()?.to_string_lossy().as_ref().into());
        let speed: u64 = live.active.values().map(|&(_, speed)| speed).sum();
        let activity = if live.looking_up > 0 {
            t("Looking up the file in the link…").into()
        } else if !doing.is_empty() {
            format!("{doing}: {:.0}%", part * 100.0)
        } else if engine.paused && games.iter().any(|game| game.state == State::Paused) {
            t("Paused").into()
        } else if speed > 0 {
            i18n::fill(
                "Downloading at {} MB/s",
                &[&format!("{:.1}", speed as f32 / 1e6)],
            )
        } else {
            let working = games.iter().find(|game| game.state == State::Working);
            working.map_or(String::new(), |game| {
                format!("{}: {}", game.status, game.name)
            })
        };
        app.set_activity(activity.into());
        let free =
            |bytes: u64| i18n::fill("{} GB free on this computer", &[&(bytes / 1_000_000_000)]);
        app.set_disk(live.disk_free.map_or(String::new(), free).into());
        if let Some((notice, bad)) = live.notice.take() {
            app.set_notice(notice.into());
            app.set_notice_bad(bad);
        }
        drop(live);
        self.table.set_games(games);
        Ok(())
    }

    fn drive(&self) -> Option<&polaris_usb::Drive> {
        let usable = |d: &&polaris_usb::Drive| problem(d).is_empty() && d.mount.is_some();
        let chosen = |d: &&polaris_usb::Drive| Some(&d.device) == self.device.as_ref();
        self.drives.iter().filter(usable).find(chosen)
    }
}

fn problem(drive: &polaris_usb::Drive) -> &'static str {
    if !matches!(drive.fs.as_str(), "FAT32" | "vfat") {
        t("Must be FAT32")
    } else if drive.read_only {
        t("Write-protected")
    } else {
        ""
    }
}

fn drive(drive: &polaris_usb::Drive) -> Drive {
    Drive {
        name: drive.label.as_deref().unwrap_or("USB").into(),
        capacity: drive.size as f32 / 1e9,
        free: drive.free.unwrap_or(0) as f32 / 1e9,
        problem: problem(drive).into(),
        mounted: drive.mount.is_some(),
    }
}

fn filters(table: &Table) -> Vec<FilterChip> {
    let filters: &[(Filter, &str)] = match table.page {
        Page::Queue => &[
            (Filter::All, t("All")),
            (Filter::Active, t("In progress")),
            (Filter::Ready, t("Ready")),
            (Filter::Problems, t("With problems")),
        ],
        Page::Covers => &[(Filter::All, t("All")), (Filter::NoCover, t("No cover"))],
        _ => &[
            (Filter::All, t("All")),
            (Filter::NotOnUsb, t("Not on the USB")),
        ],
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
        Page::Covers if missing => (t("No cover"), Tone::Plain),
        Page::Covers => (t("Has cover"), Tone::Good),
        _ if game.on_usb => (t("Already on the USB"), Tone::Good),
        Page::Usb if ticked => (t("Will be copied"), Tone::Good),
        Page::Library => (t("Ready to copy"), Tone::Plain),
        _ => (t("Tick it to copy it"), Tone::Plain),
    }
}

fn mark(game: &Game, page: Page, ticked: bool) -> Mark {
    match game.state {
        _ if game.locked => Mark::Lock,
        State::Failed => Mark::Alert,
        State::Paused => Mark::Pause,
        State::Waiting => Mark::Wait,
        State::Ready if page == Page::Covers && game.thumb.size().width == 0 => Mark::Alert,
        State::Ready if page == Page::Covers => Mark::Ready,
        State::Ready if game.on_usb && page != Page::Queue => Mark::Usb,
        State::Ready if page == Page::Usb && !ticked => Mark::None,
        State::Ready => Mark::Ready,
        State::Working => match game.step {
            2 => Mark::Extract,
            3 => Mark::Detect,
            4 => Mark::Convert,
            _ => Mark::Download,
        },
    }
}

fn progress(game: &Game, page: Page) -> f32 {
    if page == Page::Queue {
        game.progress
    } else {
        -1.0
    }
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
        mark: mark(game, page, ticked),
        progress: progress(game, page),
        ticked,
        current,
    }
}

fn detail(game: &Game, page: Page) -> Detail {
    let page = if page == Page::Usb {
        Page::Library
    } else {
        page
    };
    let (status, tone) = status(game, page, false);
    let size = match game.size {
        0.0 => String::new(),
        size if size < 0.1 => format!("{:.0} MB", (size * 1000.0).max(1.0)),
        size => format!("{size:.1} GB"),
    };
    let facts = [
        (t("Speed"), &*game.speed),
        (t("Time left"), &game.time_left),
        (t("Size"), &size),
        (t("Format"), game.format),
        ("TitleID", &game.title_id),
        (t("Source"), &game.source),
    ];
    let facts = facts.iter().filter(|(_, value)| !value.is_empty());
    Detail {
        name: (&game.name).into(),
        status: status.into(),
        tone,
        mark: mark(game, page, false),
        progress: progress(game, page),
        step: if page == Page::Queue { game.step } else { -1 },
        message: (&game.message).into(),
        facts: model(
            facts
                .map(|&(label, value)| Fact {
                    label: label.into(),
                    value: value.into(),
                })
                .collect(),
        ),
    }
}

/* =============================================================================================
 * Reduced motion
 * ---------------------------------------------------------------------------------------------
 * Slint reads this setting only on Windows, so on Linux the desktop portal is asked.
 * =========================================================================================== */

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
