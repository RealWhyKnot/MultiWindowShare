pub use super::worker::Status;
use super::{
    processes,
    worker::{self, Command},
};
use crate::native::{
    WindowId,
    enumeration::{CaptureTarget, audio_process, is_discord_process, process_name},
};
use multiwindowshare_core::process_tree::{AudioPlan, ProcessId};
use std::{
    collections::HashMap,
    sync::mpsc::{self, Receiver, Sender, SyncSender},
    thread::{self, JoinHandle},
    time::Duration,
};
use windows::{
    Win32::Foundation::E_FAIL,
    core::{Error, Result},
};

pub struct AudioShare {
    commands: Sender<Command>,
    done: Receiver<()>,
    thread: Option<JoinHandle<()>>,
    hosted: HashMap<WindowId, ProcessId>,
    planned: Vec<ProcessId>,
    plan: Option<AudioPlan>,
}
impl AudioShare {
    pub fn new(id: &str) -> Result<Self> {
        Self::start(id, None)
    }
    pub(super) fn smoke(id: &str) -> Result<(Self, SyncSender<()>)> {
        let (send, receive) = mpsc::sync_channel(1);
        Ok((Self::start(id, Some(receive))?, send))
    }
    fn start(id: &str, faults: Option<Receiver<()>>) -> Result<Self> {
        let (commands, receiver) = mpsc::channel();
        let (ready, response) = mpsc::sync_channel(1);
        let (finished, done) = mpsc::channel();
        let id = id.to_owned();
        let thread = thread::Builder::new()
            .name("audio-share".to_owned())
            .spawn(move || worker::run(id, receiver, faults, &ready, &finished))
            .map_err(|error| Error::new(E_FAIL, format!("Could not start audio: {error}")))?;
        let result = Self {
            commands,
            done,
            thread: Some(thread),
            hosted: HashMap::new(),
            planned: Vec::new(),
            plan: None,
        };
        response
            .recv_timeout(Duration::from_secs(5))
            .map_err(|error| {
                Error::new(E_FAIL, format!("audio capture did not start: {error}"))
            })??;
        Ok(result)
    }
    pub fn status(&self) -> Result<Status> {
        let (send, receive) = mpsc::sync_channel(1);
        self.commands
            .send(Command::Status(send))
            .map_err(|error| Error::new(E_FAIL, format!("Read audio status: {error}")))?;
        receive
            .recv_timeout(Duration::from_secs(10))
            .map_err(|error| Error::new(E_FAIL, format!("Read audio status: {error}")))
    }
    pub fn follow(&mut self, targets: &[CaptureTarget]) -> Result<HashMap<WindowId, String>> {
        let mut owners: HashMap<ProcessId, Vec<&CaptureTarget>> = HashMap::new();
        let mut problems = HashMap::new();
        self.hosted
            .retain(|window, _| targets.iter().any(|target| target.window == *window));
        for target in targets {
            let mut process = audio_process(target.window);
            if process_name(process).eq_ignore_ascii_case("ApplicationFrameHost") {
                if let Some(&last) = self.hosted.get(&target.window)
                    && !process_name(last).is_empty()
                {
                    process = last;
                }
            } else {
                self.hosted.insert(target.window, process);
            }
            if process.0 == 0 {
                continue;
            }
            if is_discord_process(process) {
                problems.insert(
                    target.window,
                    format!(
                        "{}: Discord's own sound is the call, and sending it back would echo",
                        target.title
                    ),
                );
            } else {
                owners.entry(process).or_default().push(target);
            }
        }
        let mut selected: Vec<_> = owners.keys().copied().collect();
        selected.sort_by_key(|process| process.0);
        if self.plan.is_none() || selected != self.planned {
            self.plan = Some(processes::snapshot().plan(&selected, ProcessId(std::process::id())));
            self.planned = selected;
        }
        let plan = self.plan.as_ref().expect("a plan is initialized above");
        for process in &plan.contains_self {
            for target in &owners[process] {
                problems.insert(target.window, format!("{}: MultiWindowShare was started from this app, and its sound would loop back into the mix", target.title));
            }
        }
        let (send, receive) = mpsc::sync_channel(1);
        self.commands
            .send(Command::Capture(plan.capture.clone(), send))
            .map_err(|error| Error::new(E_FAIL, format!("Follow audio sources: {error}")))?;
        let failures = receive
            .recv_timeout(Duration::from_secs(10))
            .map_err(|error| Error::new(E_FAIL, format!("Follow audio sources: {error}")))?;
        for (process, reason) in failures {
            for target in &owners[&process] {
                problems.insert(target.window, format!("{}: {reason}", target.title));
            }
        }
        Ok(problems)
    }
}
impl Drop for AudioShare {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
        if self.done.recv_timeout(Duration::from_secs(5)).is_ok() {
            if let Some(thread) = self.thread.take()
                && let Err(panic) = thread.join()
            {
                tracing::error!(?panic, "Audio thread stopped unexpectedly");
            }
        } else {
            tracing::warn!("Audio thread did not stop");
        }
    }
}
