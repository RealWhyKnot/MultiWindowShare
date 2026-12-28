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
    time::{Duration, Instant},
};
use windows::{Win32::Foundation::E_FAIL, core::Error};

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

struct WakeState {
    is_stopped: bool,
    is_paused: bool,
}

struct Wake {
    state: Mutex<WakeState>,
    changed: Condvar,
}

impl Wake {
    fn is_stopped(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_stopped
    }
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
        let (ready_tx, ready_rx) = mpsc::sync_channel::<windows::core::Result<()>>(1);
        let wake = Arc::new(Wake {
            state: Mutex::new(WakeState {
                is_stopped: false,
                is_paused: false,
            }),
            changed: Condvar::new(),
        });
        let worker_wake = Arc::clone(&wake);
        let thread = thread::Builder::new()
            .name("preview-capture".to_owned())
            .spawn(move || {
                let desktop = match Desktop::attach_if_needed(&desktop_name) {
                    Ok(desktop) => {
                        let _ = ready_tx.send(Ok(()));
                        desktop
                    }
                    Err(error) => {
                        tracing::debug!(%error, "Could not open preview desktop");
                        let _ = ready_tx.send(Err(error));
                        return;
                    }
                };
                let mut scratch: Option<Surface> = None;
                loop {
                    {
                        let guard = worker_wake
                            .changed
                            .wait_while(
                                worker_wake
                                    .state
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner),
                                |state| state.is_paused && !state.is_stopped,
                            )
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        if guard.is_stopped {
                            break;
                        }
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
                        if worker_wake.is_stopped() {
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
                    let is_stopped = {
                        let (guard, _) = worker_wake
                            .changed
                            .wait_timeout_while(
                                worker_wake
                                    .state
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner),
                                Duration::from_secs(1),
                                |state| !state.is_stopped && !state.is_paused,
                            )
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        guard.is_stopped
                    };
                    if is_stopped {
                        break;
                    }
                }
                drop(scratch);
                drop(desktop);
            })?;
        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(Self {
                receiver,
                wake,
                thread: Some(thread),
            }),
            Ok(Err(error)) => {
                let _ = thread.join();
                Err(error.into())
            }
            Err(_) => Err(Error::new(E_FAIL, "preview worker did not start in time").into()),
        }
    }

    pub fn set_paused(&self, paused: bool) {
        let notify = {
            let mut state = self
                .wake
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.is_paused == paused {
                false
            } else {
                state.is_paused = paused;
                true
            }
        };
        if notify {
            self.wake.changed.notify_all();
        }
    }

    pub fn poll(&self) -> Option<Sweep> {
        self.receiver.try_recv().ok()
    }
}

impl Drop for PreviewWorker {
    fn drop(&mut self) {
        {
            let mut state = self
                .wake
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.is_stopped = true;
            state.is_paused = false;
        }
        self.wake.changed.notify_all();
        if let Some(thread) = self.thread.take() {
            let deadline = Instant::now() + Duration::from_millis(200);
            while !thread.is_finished() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(10));
            }
            if thread.is_finished() && thread.join().is_err() {
                tracing::debug!("Preview worker stopped unexpectedly");
            }
        }
    }
}
