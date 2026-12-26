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

use crate::{App, Screen};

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

    /// Drains the group channel and refreshes the screen. Returns true if anything changed.
    pub fn process_events(&mut self, screen: &mut Screen, app: &App) -> bool {
        let mut changed = false;
        while let Ok(group) = self.rx.try_recv() {
            changed = true;
            screen.table_changed(&group);
            screen.show(app);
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
