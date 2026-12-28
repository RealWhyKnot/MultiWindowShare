pub use super::worker::Status;
use super::{
    hosted_worker::{self, HostedCommand},
    processes,
    shm::SharedAudioChannel,
    worker::{self, Command},
};
use crate::native::{
    WindowId,
    enumeration::{CaptureTarget, audio_process, is_discord_process, process_name},
};
use multiwindowshare_core::{
    cancel_sync::AudioRouting,
    process_tree::{AudioPlan, ProcessId},
};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender, SyncSender},
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use windows::{
    Win32::Foundation::E_FAIL,
    core::{Error, Result},
};

enum Commands {
    Direct(Sender<Command>),
    Hosted(Sender<HostedCommand>),
}

pub struct AudioShare {
    commands: Commands,
    done: Receiver<()>,
    thread: Option<JoinHandle<()>>,
    hosted: HashMap<WindowId, ProcessId>,
    planned: Vec<ProcessId>,
    plan: Option<AudioPlan>,
}

impl AudioShare {
    pub fn new(id: &str) -> Result<Self> {
        Self::start_direct(id, None)
    }

    pub fn hosted(channel: Arc<SharedAudioChannel>, routing: AudioRouting) -> Result<Self> {
        Self::start_hosted(channel, routing, None)
    }

    pub(super) fn smoke(id: &str) -> Result<(Self, SyncSender<()>)> {
        let (send, receive) = mpsc::sync_channel(1);
        Ok((Self::start_direct(id, Some(receive))?, send))
    }

    fn start_direct(id: &str, faults: Option<Receiver<()>>) -> Result<Self> {
        let (commands, receiver) = mpsc::channel();
        let (ready, response) = mpsc::sync_channel(1);
        let (finished, done) = mpsc::channel();
        let id = id.to_owned();
        let thread = thread::Builder::new()
            .name("audio-share".to_owned())
            .spawn(move || worker::run(id, receiver, faults, &ready, &finished))
            .map_err(|error| Error::new(E_FAIL, format!("Could not start audio: {error}")))?;
        match response
            .recv_timeout(Duration::from_secs(5))
            .map_err(|error| Error::new(E_FAIL, format!("audio capture did not start: {error}")))
            .and_then(|outcome| outcome)
        {
            Ok(()) => Ok(Self {
                commands: Commands::Direct(commands),
                done,
                thread: Some(thread),
                hosted: HashMap::new(),
                planned: Vec::new(),
                plan: None,
            }),
            Err(error) => {
                let _ = commands.send(Command::Stop);
                if done.recv_timeout(Duration::from_secs(5)).is_ok() {
                    let _ = thread.join();
                }
                Err(error)
            }
        }
    }

    fn start_hosted(
        channel: Arc<SharedAudioChannel>,
        routing: AudioRouting,
        faults: Option<Receiver<()>>,
    ) -> Result<Self> {
        let (commands, receiver) = mpsc::channel();
        let (ready, response) = mpsc::sync_channel(1);
        let (finished, done) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("audio-hosted".to_owned())
            .spawn(move || {
                hosted_worker::run(channel, routing, receiver, faults, &ready, &finished)
            })
            .map_err(|error| Error::new(E_FAIL, format!("Could not start audio: {error}")))?;
        match response
            .recv_timeout(Duration::from_secs(5))
            .map_err(|error| Error::new(E_FAIL, format!("audio capture did not start: {error}")))
            .and_then(|outcome| outcome)
        {
            Ok(()) => Ok(Self {
                commands: Commands::Hosted(commands),
                done,
                thread: Some(thread),
                hosted: HashMap::new(),
                planned: Vec::new(),
                plan: None,
            }),
            Err(error) => {
                let _ = commands.send(HostedCommand::Stop);
                if done.recv_timeout(Duration::from_secs(5)).is_ok() {
                    let _ = thread.join();
                }
                Err(error)
            }
        }
    }

    pub fn set_routing(&self, routing: AudioRouting) -> Result<()> {
        match &self.commands {
            Commands::Hosted(sender) => sender
                .send(HostedCommand::SetRouting(routing))
                .map_err(|error| Error::new(E_FAIL, format!("Update audio routing: {error}"))),
            Commands::Direct(_) => Ok(()),
        }
    }

    pub fn status(&self) -> Result<Status> {
        let (send, receive) = mpsc::sync_channel(1);
        match &self.commands {
            Commands::Direct(sender) => sender
                .send(Command::Status(send))
                .map_err(|error| Error::new(E_FAIL, format!("Read audio status: {error}")))?,
            Commands::Hosted(sender) => sender
                .send(HostedCommand::Status(send))
                .map_err(|error| Error::new(E_FAIL, format!("Read audio status: {error}")))?,
        }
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
                problems.insert(
                    target.window,
                    format!(
                        "{}: MultiWindowShare was started from this app, and its sound would loop back into the mix",
                        target.title
                    ),
                );
            }
        }
        let (send, receive) = mpsc::sync_channel(1);
        match &self.commands {
            Commands::Direct(sender) => {
                sender
                    .send(Command::Capture(plan.capture.clone(), send))
                    .map_err(|error| Error::new(E_FAIL, format!("Update audio sources: {error}")))?
            }
            Commands::Hosted(sender) => sender
                .send(HostedCommand::Capture(plan.capture.clone(), send))
                .map_err(|error| Error::new(E_FAIL, format!("Update audio sources: {error}")))?,
        }
        let failed = receive
            .recv_timeout(Duration::from_secs(10))
            .map_err(|error| Error::new(E_FAIL, format!("Update audio sources: {error}")))?;
        for (process, reason) in failed {
            if let Some(windows) = owners.get(&process) {
                for target in windows {
                    problems.insert(target.window, format!("{}: {reason}", target.title));
                }
            }
        }
        Ok(problems)
    }
}

impl Drop for AudioShare {
    fn drop(&mut self) {
        match &self.commands {
            Commands::Direct(sender) => {
                if let Err(error) = sender.send(Command::Stop) {
                    tracing::debug!(%error, "Audio thread already stopped");
                }
            }
            Commands::Hosted(sender) => {
                if let Err(error) = sender.send(HostedCommand::Stop) {
                    tracing::debug!(%error, "Hosted audio thread already stopped");
                }
            }
        }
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
