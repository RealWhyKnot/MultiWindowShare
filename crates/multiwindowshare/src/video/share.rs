use super::{
    OutputWindow, Snapshot,
    worker::{self, Command, Update},
};
use crate::{
    native::{WindowId, desktop::Desktop, enumeration::CaptureTarget},
    ui::{ShareBackend, ShareEvent},
};
use multiwindowshare_core::grid_layout::SourceSize;
use std::{
    collections::VecDeque,
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{E_FAIL, ERROR_TIMEOUT},
        UI::WindowsAndMessaging::*,
    },
    core::{Error, Result},
};

#[derive(Default)]
pub struct VideoShare {
    session: Option<Session>,
    canvas: SourceSize,
    events: VecDeque<ShareEvent>,
}

struct Session {
    output: OutputWindow,
    commands: Sender<Command>,
    updates: Receiver<Update>,
    thread: JoinHandle<()>,
    closed_emitted: bool,
}

impl VideoShare {
    pub fn window(&self) -> Option<WindowId> {
        self.session.as_ref().map(|session| session.output.window())
    }
    pub fn snapshot(&self) -> Result<Snapshot> {
        let session = self
            .session
            .as_ref()
            .ok_or_else(|| Error::from_hresult(E_FAIL))?;
        let (send, receive) = mpsc::sync_channel(1);
        session
            .commands
            .send(Command::Status(send))
            .map_err(|error| Error::new(E_FAIL, error.to_string()))?;
        receive_response(&receive)
    }
    pub fn request_rebuild(&self) -> Result<()> {
        if let Some(session) = &self.session {
            session
                .commands
                .send(Command::Rebuild)
                .map_err(|error| Error::new(E_FAIL, error.to_string()))?;
        }
        Ok(())
    }
}

impl ShareBackend for VideoShare {
    fn start(&mut self, sources: &[CaptureTarget], canvas: SourceSize) -> Result<Vec<String>> {
        self.stop();
        self.events.clear();
        let output = OutputWindow::new(canvas)?;
        let (commands, receiver) = mpsc::channel();
        let (updates, update_receiver) = mpsc::channel();
        let (ready, response) = mpsc::sync_channel(1);
        let start = worker::Start {
            window: output.window(),
            desktop: Desktop::current_name()?,
            targets: sources.to_vec(),
            canvas,
            ready,
            commands: receiver,
            updates,
        };
        let thread = thread::Builder::new()
            .name("compositor-render".to_owned())
            .spawn(move || worker::run(start))
            .map_err(|error| Error::new(E_FAIL, format!("Could not start capture: {error}")))?;
        self.session = Some(Session {
            output,
            commands,
            updates: update_receiver,
            thread,
            closed_emitted: false,
        });
        self.canvas = canvas;
        match receive_response(&response).and_then(|result| result) {
            Ok(failed) => Ok(failed),
            Err(error) => {
                self.stop();
                Err(error)
            }
        }
    }

    fn stop(&mut self) {
        if let Some(session) = self.session.take() {
            if let Err(error) = session.commands.send(Command::Stop) {
                tracing::debug!(%error, "Capture thread already stopped");
            }
            let deadline = Instant::now() + Duration::from_secs(5);
            while !session.thread.is_finished() && Instant::now() < deadline {
                pump();
            }
            if session.thread.is_finished() {
                if let Err(panic) = session.thread.join() {
                    tracing::error!(?panic, "Capture thread stopped unexpectedly");
                }
            } else {
                tracing::warn!("Capture thread did not stop");
            }
        }
    }

    fn replace_sources(&mut self, sources: &[CaptureTarget]) -> Result<()> {
        let Some(session) = &self.session else {
            return Ok(());
        };
        let (send, receive) = mpsc::sync_channel(1);
        session
            .commands
            .send(Command::Replace(sources.to_vec(), send))
            .map_err(|error| Error::new(E_FAIL, error.to_string()))?;
        let failed = receive_response(&receive)??;
        if failed.is_empty() {
            Ok(())
        } else {
            Err(Error::new(E_FAIL, failed.join("\n")))
        }
    }

    fn set_canvas(&mut self, canvas: SourceSize) {
        if let Some(session) = &self.session
            && let Err(error) = session.commands.send(Command::Canvas(canvas))
        {
            tracing::debug!(%error, "Could not resize output canvas");
        }
    }
    fn canvas(&self) -> SourceSize {
        self.canvas
    }
    fn poll(&mut self) -> Option<ShareEvent> {
        if let Some(session) = &mut self.session {
            while let Ok(update) = session.updates.try_recv() {
                match update {
                    Update::Canvas(canvas) => {
                        self.canvas = canvas;
                        session.output.set_canvas(canvas);
                        self.events.push_back(ShareEvent::Canvas);
                    }
                    Update::SourceClosed(window) => {
                        self.events.push_back(ShareEvent::SourceClosed(window))
                    }
                    Update::Failed(error) => {
                        if !session.closed_emitted {
                            session.closed_emitted = true;
                            self.events.push_back(ShareEvent::Closed(Some(error)));
                        }
                    }
                }
            }
            if !session.closed_emitted {
                if session.output.is_closed() {
                    session.closed_emitted = true;
                    self.events.push_back(ShareEvent::Closed(None));
                } else if session.thread.is_finished() {
                    session.closed_emitted = true;
                    self.events.push_back(ShareEvent::Closed(Some(
                        "Rendering stopped: Capture thread stopped unexpectedly".to_owned(),
                    )));
                }
            }
        }
        self.events.pop_front()
    }
}

impl Drop for VideoShare {
    fn drop(&mut self) {
        self.stop();
    }
}

fn receive_response<Response>(receiver: &Receiver<Response>) -> Result<Response> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match receiver.try_recv() {
            Ok(response) => return Ok(response),
            Err(TryRecvError::Disconnected) => return Err(Error::from_hresult(E_FAIL)),
            Err(TryRecvError::Empty) => {}
        }
        if Instant::now() >= deadline {
            return Err(Error::from_hresult(ERROR_TIMEOUT.to_hresult()));
        }
        pump();
    }
}

pub(crate) fn pump() {
    let mut message = MSG::default();
    // SAFETY: this thread dispatches only its own queued window messages while waiting for its render worker.
    unsafe {
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        MsgWaitForMultipleObjects(None, false, 10, QS_ALLINPUT);
    }
}
