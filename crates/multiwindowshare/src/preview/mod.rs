mod capture;

use crate::native::{
    WindowId,
    desktop::Desktop,
    enumeration::{CaptureTarget, top_level_windows},
    graphics::Surface,
};
use multiwindowshare_core::process_tree::ProcessId;
use std::{
    collections::HashMap,
    sync::{
        Arc, Condvar, Mutex,
        mpsc::{self, Receiver},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

pub const WIDTH: i32 = 96;
pub const HEIGHT: i32 = 54;

pub(crate) fn snapshot(window: WindowId, scratch: &mut Option<Surface>) -> Option<Thumbnail> {
    capture::snapshot(window, scratch).or_else(|| capture::icon(window))
}

#[derive(Clone, Debug)]
pub struct Thumbnail {
    pub pixels: Vec<u8>,
}

pub struct Sweep {
    pub windows: Vec<CaptureTarget>,
    pub thumbnails: HashMap<WindowId, Thumbnail>,
}

struct Wake {
    is_stopped: Mutex<bool>,
    changed: Condvar,
}

pub struct PreviewWorker {
    receiver: Receiver<Sweep>,
    wake: Arc<Wake>,
    thread: Option<JoinHandle<()>>,
}

impl PreviewWorker {
    pub fn start(excluded: ProcessId) -> Result<Self, crate::AppError> {
        let desktop_name = Desktop::current_name()?;
        let (sender, receiver) = mpsc::sync_channel(1);
        let wake = Arc::new(Wake {
            is_stopped: Mutex::new(false),
            changed: Condvar::new(),
        });
        let worker_wake = Arc::clone(&wake);
        let thread = thread::Builder::new()
            .name("preview-capture".to_owned())
            .spawn(move || {
                let desktop = match Desktop::open(&desktop_name).and_then(|desktop| {
                    desktop.attach()?;
                    Ok(desktop)
                }) {
                    Ok(desktop) => desktop,
                    Err(error) => {
                        tracing::debug!(%error, "Could not open preview desktop");
                        return;
                    }
                };
                let mut scratch: Option<Surface> = None;
                loop {
                    if *worker_wake
                        .is_stopped
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                    {
                        break;
                    }
                    let windows = match top_level_windows(excluded) {
                        Ok(windows) => windows,
                        Err(error) => {
                            tracing::debug!(%error, "Could not list windows");
                            Vec::new()
                        }
                    };
                    let mut thumbnails = HashMap::with_capacity(windows.len());
                    for window in &windows {
                        if *worker_wake
                            .is_stopped
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                        {
                            break;
                        }
                        if let Some(thumbnail) = snapshot(window.window, &mut scratch) {
                            thumbnails.insert(window.window, thumbnail);
                        }
                    }
                    match sender.try_send(Sweep {
                        windows,
                        thumbnails,
                    }) {
                        Ok(()) | Err(mpsc::TrySendError::Full(_)) => (),
                        Err(mpsc::TrySendError::Disconnected(_)) => break,
                    }
                    let (guard, _) = worker_wake
                        .changed
                        .wait_timeout_while(
                            worker_wake
                                .is_stopped
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner),
                            Duration::from_secs(1),
                            |is_stopped| !*is_stopped,
                        )
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let is_stopped = *guard;
                    drop(guard);
                    if is_stopped {
                        break;
                    }
                }
                drop(scratch);
                drop(desktop);
            })?;
        Ok(Self {
            receiver,
            wake,
            thread: Some(thread),
        })
    }

    pub fn poll(&self) -> Option<Sweep> {
        self.receiver.try_recv().ok()
    }
}

impl Drop for PreviewWorker {
    fn drop(&mut self) {
        *self
            .wake
            .is_stopped
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
        self.wake.changed.notify_all();
        if let Some(thread) = self.thread.take().filter(JoinHandle::is_finished)
            && thread.join().is_err()
        {
            tracing::debug!("Preview worker stopped unexpectedly");
        }
    }
}
