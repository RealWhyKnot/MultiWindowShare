use super::{
    Apartment, Compositor, SourceStatus,
    recovery::{Recovery, RecoveryAction},
};
use crate::native::{WindowId, desktop::Desktop, enumeration::CaptureTarget};
use multiwindowshare_core::grid_layout::SourceSize;
use std::{
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError},
    time::{Duration, Instant},
};
use windows::core::Result;

pub(super) enum Command {
    Replace(Vec<CaptureTarget>, SyncSender<Result<Vec<String>>>),
    Canvas(SourceSize),
    Rebuild,
    Status(SyncSender<Snapshot>),
    Stop,
}

pub(super) enum Update {
    Canvas(SourceSize),
    SourceClosed(WindowId),
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub canvas: SourceSize,
    pub sources: Vec<SourceStatus>,
    pub presented: u64,
    pub generation: u32,
}

pub(super) struct Start {
    pub window: WindowId,
    pub desktop: String,
    pub targets: Vec<CaptureTarget>,
    pub canvas: SourceSize,
    pub ready: SyncSender<Result<Vec<String>>>,
    pub commands: Receiver<Command>,
    pub updates: Sender<Update>,
}

struct Renderer {
    window: WindowId,
    targets: Vec<CaptureTarget>,
    canvas: SourceSize,
    compositor: Option<Compositor>,
    commands: Receiver<Command>,
    updates: Sender<Update>,
    recovery: Recovery,
    presented: u64,
    generation: u32,
    is_running: bool,
    rebuild: Option<RecoveryAction>,
    last_error: String,
}

pub(super) fn run(start: Start) {
    let initialized = (|| -> Result<_> {
        let desktop = Desktop::open(&start.desktop)?;
        desktop.attach()?;
        let apartment = Apartment::new()?;
        let compositor = Compositor::new(start.window, start.canvas)?;
        Ok((desktop, apartment, compositor))
    })();
    let (desktop, apartment, compositor) = match initialized {
        Ok(result) => result,
        Err(error) => {
            let _ = start.ready.send(Err(error));
            return;
        }
    };
    let mut renderer = Renderer {
        window: start.window,
        targets: Vec::new(),
        canvas: start.canvas,
        compositor: Some(compositor),
        commands: start.commands,
        updates: start.updates,
        recovery: Recovery::default(),
        presented: 0,
        generation: 1,
        is_running: true,
        rebuild: None,
        last_error: "Rebuild requested".to_owned(),
    };
    let failed = renderer.replace(start.targets);
    if start.ready.send(failed).is_ok() {
        renderer.render_loop();
    }
    drop(renderer);
    drop(apartment);
    drop(desktop);
}

impl Renderer {
    fn replace(&mut self, targets: Vec<CaptureTarget>) -> Result<Vec<String>> {
        let mut failed = Vec::new();
        if let Some(compositor) = &mut self.compositor {
            for previous in &self.targets {
                if !targets
                    .iter()
                    .any(|target| target.window == previous.window)
                {
                    compositor.remove_source(previous.window);
                }
            }
            for target in &targets {
                if !self
                    .targets
                    .iter()
                    .any(|previous| previous.window == target.window)
                    && let Err(error) = compositor.add_source(target.clone())
                {
                    failed.push(format!("{}: {error}", target.title));
                    let _ = self.updates.send(Update::SourceClosed(target.window));
                }
            }
        }
        self.targets = targets;
        Ok(failed)
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Stop => self.is_running = false,
            Command::Canvas(size) => {
                self.canvas = size;
                if let Some(compositor) = &mut self.compositor {
                    compositor.set_stream_box(size);
                }
            }
            Command::Replace(targets, response) => {
                let result = self.replace(targets);
                let _ = response.send(result);
            }
            Command::Rebuild => {
                self.last_error = "Rebuild requested".to_owned();
                self.rebuild = Some(self.recovery.request_rebuild());
            }
            Command::Status(response) => {
                let snapshot = Snapshot {
                    canvas: self
                        .compositor
                        .as_ref()
                        .map_or(self.canvas, Compositor::canvas),
                    sources: self
                        .compositor
                        .as_ref()
                        .map_or_else(Vec::new, Compositor::statuses),
                    presented: self.presented,
                    generation: self.generation,
                };
                let _ = response.send(snapshot);
            }
        }
    }

    fn drain_commands(&mut self) {
        loop {
            match self.commands.try_recv() {
                Ok(command) => self.command(command),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.is_running = false;
                    break;
                }
            }
        }
    }

    fn wait(&mut self, duration: Duration) {
        let deadline = Instant::now() + duration;
        while self.is_running {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            match self.commands.recv_timeout(remaining) {
                Ok(command) => self.command(command),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => self.is_running = false,
            }
        }
    }

    fn render_loop(&mut self) {
        while self.is_running {
            self.drain_commands();
            if !self.is_running {
                break;
            }
            if let Some(action) = self.rebuild.take() {
                self.recover(action);
                continue;
            }
            let Some(compositor) = &mut self.compositor else {
                break;
            };
            compositor.wait_for_frame(Duration::from_millis(100));
            let previous = compositor.canvas();
            match compositor.render() {
                Ok(closed) => {
                    self.presented += 1;
                    self.recovery.frame_presented();
                    for window in closed {
                        self.targets.retain(|target| target.window != window);
                        let _ = self.updates.send(Update::SourceClosed(window));
                    }
                    if compositor.canvas() != previous {
                        let _ = self.updates.send(Update::Canvas(compositor.canvas()));
                    }
                }
                Err(error) => {
                    let message = error.to_string();
                    if self.last_error != message {
                        tracing::debug!(%error, "Could not render output frame");
                        self.last_error = message;
                    }
                    self.rebuild = Some(self.recovery.render_failed(compositor.is_device_lost()));
                }
            }
        }
    }

    fn recover(&mut self, action: RecoveryAction) {
        match action {
            RecoveryAction::Retry(duration) => self.wait(duration),
            RecoveryAction::Stop => {
                let _ = self.updates.send(Update::Failed(format!(
                    "Rendering stopped: {}",
                    self.last_error
                )));
                self.is_running = false;
            }
            RecoveryAction::Rebuild(duration) => {
                self.wait(duration);
                if !self.is_running {
                    return;
                }
                self.compositor = None;
                match Compositor::new(self.window, self.canvas) {
                    Ok(mut compositor) => {
                        let mut closed = Vec::new();
                        for target in &self.targets {
                            if let Err(error) = compositor.add_source(target.clone()) {
                                tracing::debug!(%error, window = target.window.value(), "Could not restore capture source");
                                closed.push(target.window);
                                let _ = self.updates.send(Update::SourceClosed(target.window));
                            }
                        }
                        self.targets
                            .retain(|target| !closed.contains(&target.window));
                        self.compositor = Some(compositor);
                        self.generation += 1;
                    }
                    Err(error) => {
                        self.last_error = error.to_string();
                        self.rebuild = Some(self.recovery.request_rebuild());
                    }
                }
            }
        }
    }
}
