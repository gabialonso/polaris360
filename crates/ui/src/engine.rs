/* =============================================================================================
 * Engine
 * ---------------------------------------------------------------------------------------------
 * Runs the slow work on its own threads. The window only reads `Live` and the queue.
 * =========================================================================================== */

use crate::i18n::{self, t};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use polaris_core::{Event, Queue, destinations, is_on};
use polaris_usb::Drive;

use crate::{games::friendly, portal, table::Game};

/* =============================================================================================
 * What the window reads
 * ---------------------------------------------------------------------------------------------
 * Speeds, notices, drives, progress and covers just drawn. In a full cover the back and the
 * spine come before the front.
 * =========================================================================================== */

const FULL_COVER: (u32, u32) = (900, 600);
const FRONT: u32 = 475;

#[derive(Default)]
pub struct Live {
    pub active: HashMap<i64, (u64, u64)>,
    pub looking_up: usize,
    pub notice: Option<(String, bool)>,
    pub drives: Vec<Drive>,
    pub found: HashMap<PathBuf, Found>,
    pub on_usb: HashSet<PathBuf>,
    pub chosen: Option<PathBuf>,
    pub disk_free: Option<u64>,
    pub copying: Option<(f32, String)>,
    pub changes: usize,
    pub covers: Vec<(String, Pictures)>,
}

pub struct Found {
    pub size: u64,
    pub usable: bool,
}

type Pixels = slint::SharedPixelBuffer<slint::Rgba8Pixel>;
pub type Pictures = (Pixels, Pixels);

type Shared = Arc<Mutex<Live>>;

fn lock(live: &Shared) -> MutexGuard<'_, Live> {
    live.lock().unwrap_or_else(PoisonError::into_inner)
}

fn say(live: &Shared, text: impl Into<String>, bad: bool) {
    lock(live).notice = Some((text.into(), bad));
}

pub struct Engine {
    pub queue: Queue,
    live: Shared,
    data_dir: PathBuf,
    pub paused: bool,
    stop: Arc<AtomicBool>,
    download: Option<JoinHandle<Result<()>>>,
    cancel: Arc<AtomicBool>,
    copy: Option<JoinHandle<()>>,
}

impl Engine {
    pub fn open(data_dir: PathBuf) -> Result<Self> {
        let queue = Queue::open(&data_dir)?;
        let live = Shared::default();
        let (other, shared) = (queue.reopen()?, live.clone());
        thread::spawn(move || watch(&other, &shared));
        Ok(Self {
            queue,
            live,
            data_dir,
            paused: false,
            stop: Arc::default(),
            download: None,
            cancel: Arc::default(),
            copy: None,
        })
    }

    pub fn live(&self) -> MutexGuard<'_, Live> {
        lock(&self.live)
    }

    pub fn say(&self, text: impl Into<String>, bad: bool) {
        say(&self.live, text, bad);
    }

    /* =========================================================================================
     * Downloads
     * -----------------------------------------------------------------------------------------
     * Whatever is pending is downloaded, extracted and converted; after a failure it does not
     * try again right away. Links are looked up without blocking the window. A download is
     * removed with the folder the queue made for it.
     * ======================================================================================= */

    pub fn tick(&mut self) -> Result<()> {
        if let Some(thread) = self.download.take_if(|thread| thread.is_finished()) {
            self.live().active.clear();
            let result = thread.join();
            if let Err(err) = result.unwrap_or_else(|_| bail!("the download thread crashed")) {
                self.paused = true;
                self.say(friendly(&format!("{err:#}")), true);
            }
        }
        if !self.paused && self.download.is_none() && self.queue.has_work()? {
            self.stop = Arc::default();
            let (queue, live, stop) = (self.queue.reopen()?, self.live.clone(), self.stop.clone());
            self.download = Some(thread::spawn(move || {
                queue.download(&stop, |event| match event {
                    Event::Progress(active) => {
                        let status = |item: &polaris_core::Active| {
                            (item.file.id, (item.status.done, item.status.speed))
                        };
                        lock(&live).active = active.iter().map(status).collect();
                    }
                    Event::Done(file) | Event::Failed(file, _) => {
                        lock(&live).active.remove(&file.id);
                    }
                    _ => {}
                })?;
                Ok(())
            }));
        }
        Ok(())
    }

    pub fn pause(&mut self) {
        self.paused = true;
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn add_links(&mut self, text: &str) -> Result<()> {
        let links = links(text);
        if links.is_empty() {
            self.say(
                t("That does not look like a link. Copy the address that starts with https://"),
                true,
            );
            return Ok(());
        }
        self.paused = false;
        self.live().looking_up += links.len();
        let (mut queue, live) = (self.queue.reopen()?, self.live.clone());
        thread::spawn(move || {
            let (mut new, mut known, mut errors) = (0, 0, Vec::new());
            for link in &links {
                match polaris_resolvers::list(link).and_then(|files| {
                    let added = queue.add(&files, None)?;
                    Ok((added.new + added.requeued, files.len()))
                }) {
                    Ok((added, total)) => {
                        new += added;
                        known += total - added;
                    }
                    Err(err) => errors.push(friendly(&format!("{err:#}"))),
                }
                lock(&live).looking_up -= 1;
            }
            if let Some(error) = errors.first() {
                let count = if links.len() > 1 {
                    i18n::fill(" ({} of {} links)", &[&errors.len(), &links.len()])
                } else {
                    String::new()
                };
                say(&live, format!("{error}{count}"), true);
            } else if new == 0 && known > 0 {
                say(&live, t("That was already in the list"), false);
            }
        });
        Ok(())
    }

    pub fn retry(&mut self) -> Result<()> {
        self.queue.discard_broken()?;
        self.queue.retry_failed()?;
        self.paused = false;
        Ok(())
    }

    pub fn remove(&self, dir: &Path, delete: bool) -> Result<()> {
        let groups = self.queue.groups()?;
        let busy = groups.iter().any(|g| g.dir == dir && g.state == "working")
            || self.copying()
            || self
                .queue
                .list()?
                .iter()
                .any(|f| f.dir == dir && f.state == "downloading");
        if delete && busy {
            self.say(
                t("Still in use. Pause it or wait for it to finish before deleting it"),
                true,
            );
            return Ok(());
        }
        self.queue.remove(dir)?;
        if delete && dir.exists() {
            let (dir, live) = (dir.to_owned(), self.live.clone());
            thread::spawn(move || match fs::remove_dir_all(&dir) {
                Ok(()) => say(&live, t("Files deleted from this computer"), false),
                Err(_) => say(&live, t("Could not delete all the files"), true),
            });
        }
        Ok(())
    }

    /* =========================================================================================
     * USB drives
     * -----------------------------------------------------------------------------------------
     * The copy is announced before its thread starts, so that the window never sees it halfway.
     * ======================================================================================= */

    pub fn copying(&self) -> bool {
        self.copy.as_ref().is_some_and(|copy| !copy.is_finished())
    }

    pub fn cancel_copy(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn copy(&mut self, games: &[&Game], drive: Drive) -> Result<()> {
        if self.copying() || games.is_empty() {
            return Ok(());
        }
        let mut jobs = Vec::new();
        for group in self.queue.groups()? {
            for game in &group.games {
                if games.iter().any(|row| row.path == game.path) {
                    let mut parts = destinations(game, &group.name())?;
                    let cover = cover_asset(&self.data_dir, game.title_id);
                    if cover.exists() {
                        parts.push((cover, polaris_core::cover_destination(game, &group.name())));
                    }
                    jobs.push((game.name.clone().unwrap_or_else(|| group.name()), parts));
                }
            }
        }
        self.cancel = Arc::default();
        let (live, cancel) = (self.live.clone(), self.cancel.clone());
        self.live().copying = Some((0.0, t("Preparing the copy").into()));
        self.copy = Some(thread::spawn(move || {
            let sizes = jobs
                .iter()
                .flat_map(|(_, parts)| parts)
                .map(|(from, _)| size(from));
            let total = sizes.sum::<u64>().max(1);
            let (mut before, mut copied) = (0, 0);
            let mut result = Ok(());
            'jobs: for (name, parts) in &jobs {
                for (from, to) in parts {
                    let mut size = 0;
                    result = polaris_usb::copy(from, &drive, to, &mut |progress| {
                        size = progress.total;
                        let part = (before + progress.done) as f32 / total as f32;
                        let doing = if progress.verifying {
                            t("Verifying")
                        } else {
                            t("Copying")
                        };
                        lock(&live).copying = Some((part, format!("{doing} {name}")));
                        !cancel.load(Ordering::Relaxed)
                    })
                    .map_err(|err| (name, err));
                    if result.is_err() {
                        break 'jobs;
                    }
                    before += size;
                }
                copied += 1;
            }
            let mut live = lock(&live);
            live.copying = None;
            live.changes += 1;
            live.notice = Some(match result {
                Ok(()) if copied == 1 => (t("Done: 1 game copied and verified").into(), false),
                Ok(()) => (
                    i18n::fill("Done: {} games copied and verified", &[&copied]),
                    false,
                ),
                Err((name, err)) => (format!("{name}: {}", friendly(&format!("{err:#}"))), true),
            });
        }));
        Ok(())
    }

    pub fn mount(&self, drive: Drive) {
        let live = self.live.clone();
        thread::spawn(move || {
            if polaris_usb::mount(&drive).is_err() {
                say(
                    &live,
                    t("Could not open the USB. Open it from the file manager"),
                    true,
                );
            }
        });
    }

    pub fn eject(&self, drive: Drive) {
        let live = self.live.clone();
        thread::spawn(move || match polaris_usb::eject(&drive) {
            Ok(()) => say(&live, t("You can remove the USB now"), false),
            Err(_) => say(
                &live,
                t("Could not eject: another program is using the USB"),
                true,
            ),
        });
    }

    /* =========================================================================================
     * Folder, covers and closing
     * -----------------------------------------------------------------------------------------
     * Closing gives the work a moment to save its progress and stop its helpers.
     * ======================================================================================= */

    pub fn choose_folder(&self) -> Result<()> {
        let (queue, live) = (self.queue.reopen()?, self.live.clone());
        thread::spawn(move || {
            let save = |folder: Option<PathBuf>| {
                let Some(folder) = folder else { return Ok(()) };
                let text = folder.to_str().context("the folder must be UTF-8")?;
                queue.set_setting("folder", text)
            };
            if portal::pick(t("Download folder"), true)
                .and_then(save)
                .is_err()
            {
                say(&live, t("Could not change the folder"), true);
            }
        });
        Ok(())
    }

    pub fn choose_cover(&self, title_id: u32) {
        let (dir, live) = (self.data_dir.clone(), self.live.clone());
        thread::spawn(move || match portal::pick(t("Cover image"), false) {
            Ok(None) => {}
            Ok(Some(image)) => match make_cover(&dir, title_id, &image) {
                Ok(()) => draw(&dir, title_id, &live),
                Err(_) => say(&live, t("That image could not be used"), true),
            },
            Err(_) => say(&live, t("Could not open the file picker"), true),
        });
    }

    pub fn load_covers(&self, title_ids: Vec<u32>) {
        let (dir, live) = (self.data_dir.clone(), self.live.clone());
        thread::spawn(move || title_ids.iter().for_each(|&id| draw(&dir, id, &live)));
    }

    pub fn close(&mut self) {
        self.pause();
        self.cancel_copy();
        let limit = Instant::now() + Duration::from_secs(5);
        let busy = |engine: &Self| {
            let download = engine.download.as_ref();
            engine.copying() || download.is_some_and(|thread| !thread.is_finished())
        };
        while busy(self) && Instant::now() < limit {
            thread::sleep(Duration::from_millis(50));
        }
    }
}

/* =============================================================================================
 * Watching the drives
 * ---------------------------------------------------------------------------------------------
 * Listing drives and measuring games is too slow for the window. The download folder may not
 * exist until the first download.
 * =========================================================================================== */

fn watch(queue: &Queue, live: &Shared) {
    let mut seen = None;
    loop {
        let drives = polaris_usb::drives().unwrap_or_default();
        let groups = queue.groups().unwrap_or_default();
        let (chosen, changes) = {
            let live = lock(live);
            (live.chosen.clone(), live.changes)
        };
        let paths: Vec<_> = groups
            .iter()
            .flat_map(|g| &g.games)
            .map(|g| g.path.clone())
            .collect();
        let now = Some((chosen.clone(), changes, paths));
        if now != seen {
            for group in &groups {
                for game in &group.games {
                    let parts = destinations(game, &group.name());
                    if !lock(live).found.contains_key(&game.path) {
                        let sizes = parts.iter().flatten().map(|(from, _)| size(from));
                        let found = Found {
                            size: sizes.sum(),
                            usable: parts.is_ok(),
                        };
                        lock(live).found.insert(game.path.clone(), found);
                    }
                    let on_usb = match (&parts, &chosen) {
                        (Ok(parts), Some(root)) => is_on(parts, root),
                        _ => false,
                    };
                    let mut live = lock(live);
                    if on_usb {
                        live.on_usb.insert(game.path.clone());
                    } else {
                        live.on_usb.remove(&game.path);
                    }
                }
            }
            seen = now;
        }
        let folder = queue.folder().unwrap_or_default();
        let disk_free = folder
            .ancestors()
            .find(|dir| dir.exists())
            .and_then(free_space);
        let mut shared = lock(live);
        shared.drives = drives;
        shared.disk_free = disk_free;
        drop(shared);
        thread::sleep(Duration::from_secs(1));
    }
}

fn free_space(dir: &Path) -> Option<u64> {
    polaris_core::free_space(dir).ok()
}

fn size(path: &Path) -> u64 {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => {
            let entries = fs::read_dir(path).into_iter().flatten().flatten();
            entries.map(|entry| size(&entry.path())).sum()
        }
        Ok(meta) => meta.len(),
        Err(_) => 0,
    }
}

/* =============================================================================================
 * Links in a pasted text
 * ---------------------------------------------------------------------------------------------
 * It may be a whole message.
 * =========================================================================================== */

fn links(text: &str) -> Vec<String> {
    let mut links = Vec::new();
    for word in text.split(|c: char| c.is_whitespace() || "<>\"".contains(c)) {
        let word = word.trim_matches(|c| "()[],;".contains(c));
        let link = if word.starts_with("http://") || word.starts_with("https://") {
            word.to_owned()
        } else if word.split_once('/').is_some_and(|(host, _)| {
            host.contains('.') && !host.starts_with('.') && !host.contains(':')
        }) {
            format!("https://{word}")
        } else {
            continue;
        };
        if !links.contains(&link) {
            links.push(link);
        }
    }
    links
}

/* =============================================================================================
 * Covers
 * ---------------------------------------------------------------------------------------------
 * A front goes on its side of a plain full cover. The details show it as a case seen from the
 * side: the far edge is shorter and the near one shows its thickness.
 * =========================================================================================== */

fn cover_dir(data_dir: &Path, title_id: u32) -> PathBuf {
    data_dir.join(format!("covers/{title_id:08X}"))
}

fn cover_asset(data_dir: &Path, title_id: u32) -> PathBuf {
    cover_dir(data_dir, title_id).join(format!("GC{title_id:08X}.asset"))
}

fn draw(data_dir: &Path, title_id: u32, live: &Shared) {
    let import = format!("User/Import/{title_id:08X}/cover.png");
    if let Some(pictures) = pictures(&cover_dir(data_dir, title_id).join(import)) {
        lock(live)
            .covers
            .push((format!("{title_id:08X}"), pictures));
    }
}

fn make_cover(data_dir: &Path, title_id: u32, image: &Path) -> Result<()> {
    let mut bytes = fs::read(image)?;
    let front = image::load_from_memory(&bytes)?;
    if front.width() < front.height() {
        let (width, height) = FULL_COVER;
        let mut full = image::RgbImage::from_pixel(width, height, image::Rgb([0x13, 0x17, 0x13]));
        let filter = image::imageops::FilterType::Lanczos3;
        let front = front.resize_exact(width - FRONT, height, filter).to_rgb8();
        image::imageops::replace(&mut full, &front, FRONT.into(), 0);
        bytes.clear();
        full.write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )?;
    }
    let dir = cover_dir(data_dir, title_id);
    let new = dir.with_extension("new");
    if new.exists() {
        fs::remove_dir_all(&new)?;
    }
    polaris_aurora::make_cover(&bytes, title_id, &new)?;
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    fs::rename(new, dir)?;
    Ok(())
}

fn pictures(cover: &Path) -> Option<Pictures> {
    let front = image::open(cover)
        .ok()?
        .crop_imm(FRONT, 0, FULL_COVER.0 - FRONT, FULL_COVER.1);
    let filter = image::imageops::FilterType::Triangle;
    let thumb = front.resize_exact(68, 92, filter).to_rgba8();
    let front = front.resize_exact(364, 580, filter).to_rgba8();
    Some((pixels(&thumb), pixels(&case(&front))))
}

fn pixels(image: &image::RgbaImage) -> Pixels {
    Pixels::clone_from_slice(image, image.width(), image.height())
}

fn case(front: &image::RgbaImage) -> image::RgbaImage {
    const EDGE: u32 = 12;
    const DEPTH: f32 = 0.05;
    let (width, height) = front.dimensions();
    image::RgbaImage::from_fn(width + EDGE, height, |x, y| {
        let scale = 1.0 - DEPTH * (1.0 - x.min(width) as f32 / width as f32);
        let middle = height as f32 / 2.0;
        let row = (y as f32 - middle) / scale + middle;
        if row < 0.0 || row >= height as f32 {
            image::Rgba([0; 4])
        } else if x >= width {
            let shade = 70 - 4 * (x - width) as u8;
            image::Rgba([shade, shade + 6, shade, 255])
        } else {
            *front.get_pixel(x, row as u32)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_found_in_a_message() {
        let text =
            "Bajalo (https://a.com/x.rar), o <b.com/y>\nhttps://a.com/x.rar  etc... 1/2 v1.0";
        assert_eq!(links(text), ["https://a.com/x.rar", "https://b.com/y"]);
        assert!(links("hola, C:/juegos y ../x").is_empty());
    }

    #[test]
    fn a_front_becomes_a_full_cover_and_can_be_replaced() {
        let dir = std::env::temp_dir().join(format!("polaris-cover-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let front = dir.join("front.png");
        for color in [[200, 0, 0], [0, 200, 0]] {
            image::RgbImage::from_pixel(30, 40, image::Rgb(color))
                .save(&front)
                .unwrap();
            make_cover(&dir, 0xFFED_0001, &front).unwrap();
            assert!(cover_asset(&dir, 0xFFED_0001).exists());
            let cover = cover_dir(&dir, 0xFFED_0001).join("User/Import/FFED0001/cover.png");
            let cover = image::open(cover).unwrap().to_rgb8();
            assert_eq!(cover.get_pixel(700, 300).0, color);
            assert_eq!(cover.get_pixel(100, 300).0, [0x13, 0x17, 0x13]);
        }
        let live = Shared::default();
        draw(&dir, 0xFFED_0001, &live);
        draw(&dir, 0xFFED_0002, &live);
        let covers = &lock(&live).covers;
        assert_eq!(covers.len(), 1);
        assert_eq!(covers[0].0, "FFED0001");
        fs::remove_dir_all(dir).unwrap();
    }
}
