use super::super::{Apartment, Compositor, OutputWindow, share::pump};
use crate::{
    AppError,
    native::{desktop::Desktop, enumeration::CaptureTarget},
};
use multiwindowshare_core::grid_layout::SourceSize;
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::{
    Win32::Foundation::E_FAIL,
    core::{Error, Result},
};

pub(super) const COLORS: [[f32; 4]; 4] = [
    [0.8, 0.2, 0.1, 1.0],
    [0.1, 0.7, 0.2, 1.0],
    [0.2, 0.3, 0.9, 1.0],
    [0.8, 0.7, 0.1, 1.0],
];

enum Command {
    Resize(usize, SourceSize),
    Close(usize, Sender<()>),
    Stop,
}

pub(super) struct Sources {
    windows: Vec<OutputWindow>,
    commands: Sender<Command>,
    thread: Option<JoinHandle<Result<()>>>,
    presents: Arc<AtomicU64>,
}

impl Sources {
    pub(super) fn close(&mut self, index: usize) -> Result<()> {
        let (send, receive) = mpsc::channel();
        self.commands
            .send(Command::Close(index, send))
            .map_err(|error| Error::new(E_FAIL, error.to_string()))?;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match receive.try_recv() {
                Ok(()) => {
                    self.windows.remove(index);
                    return Ok(());
                }
                Err(TryRecvError::Disconnected) => return Err(Error::from_hresult(E_FAIL)),
                Err(TryRecvError::Empty) => {}
            }
            if Instant::now() >= deadline {
                return Err(Error::from_hresult(E_FAIL));
            }
            pump();
        }
    }
    pub(super) fn new() -> Result<Self> {
        let mut windows = Vec::new();
        for (index, size) in [
            SourceSize::new(640, 360),
            SourceSize::new(360, 640),
            SourceSize::new(480, 480),
            SourceSize::new(800, 450),
        ]
        .into_iter()
        .enumerate()
        {
            let window = OutputWindow::new(size)?;
            window
                .window()
                .set_text(&format!("MultiWindowShare smoke source {}", index + 1))?;
            windows.push(window);
        }
        let specifications: Vec<_> = windows
            .iter()
            .map(|window| (window.window(), window.canvas()))
            .collect();
        let desktop = Desktop::current_name()?;
        let presents = Arc::new(AtomicU64::new(0));
        let counter = Arc::clone(&presents);
        let (commands, receiver) = mpsc::channel();
        let (ready, initialized) = mpsc::sync_channel(1);
        let thread = thread::spawn(move || {
            let desktop = Desktop::open(&desktop)?;
            desktop.attach()?;
            let _apartment = Apartment::new()?;
            let renderers = specifications
                .iter()
                .map(|(window, size)| Compositor::new(*window, *size))
                .collect::<Result<Vec<_>>>();
            let renderers = match renderers {
                Ok(renderers) => {
                    let _ = ready.send(Ok(()));
                    renderers
                }
                Err(error) => {
                    let _ = ready.send(Err(error));
                    return Ok(());
                }
            };
            animate(renderers, &receiver, &counter)
        });
        let sources = Self {
            windows,
            commands,
            thread: Some(thread),
            presents,
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match initialized.try_recv() {
                Ok(result) => {
                    result?;
                    return Ok(sources);
                }
                Err(TryRecvError::Disconnected) => return Err(Error::from_hresult(E_FAIL)),
                Err(TryRecvError::Empty) => {}
            }
            if Instant::now() >= deadline {
                return Err(Error::from_hresult(E_FAIL));
            }
            pump();
        }
    }

    pub(super) fn targets(&self) -> Vec<CaptureTarget> {
        self.windows
            .iter()
            .map(|window| CaptureTarget {
                window: window.window(),
                title: window.window().text(),
            })
            .collect()
    }
    pub(super) fn presents(&self) -> u64 {
        self.presents.load(Ordering::Acquire)
    }
    pub(super) fn resize(&self, index: usize, size: SourceSize) -> Result<()> {
        if let Some(window) = self.windows.get(index) {
            window.set_canvas(size);
        }
        self.commands
            .send(Command::Resize(index, size))
            .map_err(|error| Error::new(E_FAIL, error.to_string()))
    }
    pub(super) fn finish(mut self) -> std::result::Result<(), AppError> {
        self.stop();
        if let Some(thread) = self.thread.take() {
            if !thread.is_finished() {
                return Err(AppError::Smoke("synthetic source did not stop"));
            }
            thread.join().map_err(|panic| {
                Error::new(E_FAIL, format!("Synthetic source stopped: {panic:?}"))
            })??;
        }
        Ok(())
    }
    fn stop(&self) {
        let _ = self.commands.send(Command::Stop);
        if let Some(thread) = &self.thread {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !thread.is_finished() && Instant::now() < deadline {
                pump();
            }
        }
    }
}

impl Drop for Sources {
    fn drop(&mut self) {
        self.stop();
    }
}

fn animate(
    mut renderers: Vec<Compositor>,
    commands: &Receiver<Command>,
    presents: &AtomicU64,
) -> Result<()> {
    let interval = Duration::from_nanos(1_000_000_000 / 60);
    let mut next_frame = Instant::now();
    loop {
        for (renderer, color) in renderers.iter().zip(&COLORS) {
            renderer.present_solid(color)?;
        }
        presents.fetch_add(1, Ordering::Release);
        next_frame += interval;
        loop {
            let Some(remaining) = next_frame.checked_duration_since(Instant::now()) else {
                next_frame = Instant::now();
                break;
            };
            match commands.recv_timeout(remaining) {
                Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Ok(Command::Resize(index, size)) => {
                    if let Some(renderer) = renderers.get_mut(index) {
                        renderer.resize_synthetic(size)?;
                    }
                }
                Ok(Command::Close(index, response)) => {
                    renderers.remove(index);
                    let _ = response.send(());
                }
                Err(RecvTimeoutError::Timeout) => break,
            }
        }
    }
}
