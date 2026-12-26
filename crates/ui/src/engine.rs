//! Bridge between the Slint window and the Polaris core.
//! Holds the open queue, resolves links, downloads, and turns core events
//! into UI updates through an event channel drained by the window loop.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::sync::Arc;

use anyhow::Result;
use polaris_core::{Group, Queue};
use polaris_resolvers::list;
use slint::Weak;

use crate::{App, Screen, table::Table};

/// Holds the connection between the window and the core.
pub struct Engine {
    pub queue: Queue,
    pub stop: Arc<AtomicBool>,
    /// Groups coming from the download thread.
    pub rx: mpsc::Receiver<Group>,
    tx: mpsc::Sender<Group>,
}

impl Engine {
    /// Opens the queue and returns an engine not yet bound to a window.
    pub fn open() -> Result<Self> {
        let queue = Queue::open(&polaris_core::data_dir()?)?;
        let (tx, rx) = mpsc::channel();
        Ok(Self {
            queue,
            stop: Arc::new(AtomicBool::new(false)),
            rx,
            tx,
        })
    }

    /// Resolves pasted links and adds them to the queue. Returns how many were added or requeued.
    pub fn add_links(&mut self, links: &[String]) -> Result<usize> {
        let mut total_added = 0usize;
        for link in links {
            let files = list(link)?;
            let added = self.queue.add(&files, None)?;
            total_added += added.new + added.requeued;
        }
        Ok(total_added)
    }

    /// Puts every failed file and group back in the queue.
    pub fn retry_failed(&self) -> Result<usize> {
        self.queue.retry_failed()
    }

    /// Stops any in-progress download loop.
    pub fn pause(&self) -> Result<()> {
        self.stop.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// Removes the selected (ticked) queue files.
    pub fn remove_selected(&mut self, table: &mut Table) -> Result<usize> {
        let ticked: Vec<usize> = table.ticked.iter().copied().collect();
        let mut removed = 0usize;
        for idx in ticked {
            let game_idx = table.rows[idx];
            let game = &table.games[game_idx];
            // Find the matching file by name in the queue.
            if let Some(file) = self.queue.list()?.iter().find(|f| f.name == game.name) {
                self.queue.remove_file(file.id)?;
                removed += 1;
            }
        }
        table.untick_all();
        Ok(removed)
    }

    /// Copies the ticked library games to the first available FAT32 USB drive.
    pub fn copy_to_usb(&mut self, table: &mut Table) -> Result<usize> {
        use polaris_usb::{drives, copy};
        let ticked: Vec<usize> = table.ticked.iter().copied().collect();
        if ticked.is_empty() {
            return Ok(0);
        }
        let drive_list = drives()?;
        let drive = drive_list.into_iter().find(|d| d.fs == "FAT32")
            .ok_or_else(|| anyhow::anyhow!("no FAT32 USB drive found"))?;
        let mount = drive.mount.as_deref().unwrap_or(std::path::Path::new(""));
        let mut copied = 0usize;
        let mut progress = |_p: polaris_usb::Progress| true;
        for idx in ticked {
            let game_idx = table.rows[idx];
            let game = &table.games[game_idx];
            if game.on_usb {
                continue;
            }
            let src = std::path::Path::new(&game.name);
            if !src.exists() {
                continue;
            }
            let dest = mount.join(&game.name);
            copy(src, &drive, &dest, &mut progress)?;
            copied += 1;
        }
        table.untick_all();
        Ok(copied)
    }

    /// Drains the group channel and refreshes the screen. Returns true if anything changed.
    pub fn process_events(&mut self, screen: &mut Screen, app: &App) -> bool {
        let mut changed = false;
        while let Ok(group) = self.rx.try_recv() {
            changed = true;
            screen.table_changed(&group);
        }
        if changed {
            // Re-read the full queue state so UI reflects any group step/state change.
            let _ = self.refresh_screen(screen, app);
        }
        changed
    }

    /// Runs the download loop on its own thread, sending group events into the channel.
    pub fn download(&self, _app: Weak<App>) -> Result<()> {
        let stop = self.stop.clone();
        let tx = self.tx.clone();
        let data_dir = polaris_core::data_dir()?;
        thread::spawn(move || -> Result<()> {
            let queue = Queue::open(&data_dir)?;
            queue.download(&stop, |event| {
                if let polaris_core::Event::Group(g) = event {
                    let _ = tx.send(g.clone());
                }
            })?;
            Ok(())
        });
        Ok(())
    }

    /// Reads the current queue state into the screen's table.
    pub fn refresh_screen(&self, screen: &mut Screen, app: &App) -> Result<()> {
        let files = self.queue.list()?;
        let groups = self.queue.groups()?;
        screen.set_queue(files, groups);
        screen.show(app);
        Ok(())
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
