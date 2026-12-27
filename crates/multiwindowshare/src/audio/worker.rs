use super::{capture::Capture, describe, output::Output};
use crate::video::Apartment;
use multiwindowshare_core::{audio_mix::AudioMix, process_tree::ProcessId};
use std::{
    collections::HashMap,
    sync::mpsc::{Receiver, Sender, SyncSender, TryRecvError},
    time::{Duration, Instant},
};
use windows::{
    Win32::Media::Audio::AUDCLNT_E_DEVICE_INVALIDATED,
    core::{Error, Result},
};

pub(super) enum Command {
    Capture(Vec<ProcessId>, SyncSender<HashMap<ProcessId, String>>),
    Status(SyncSender<Status>),
    Stop,
}
#[derive(Clone, Debug)]
pub struct Status {
    pub device_name: String,
    pub source_count: usize,
    pub peak: f32,
    pub fault: Option<String>,
    pub generation: u32,
    pub is_zero_sink: bool,
    pub is_locked: bool,
}
struct Worker {
    id: String,
    output: Option<Output>,
    mix: AudioMix,
    captures: HashMap<ProcessId, Capture>,
    failed: HashMap<ProcessId, (Instant, String)>,
    commands: Receiver<Command>,
    faults: Option<Receiver<()>>,
    status: Status,
    retry_at: Instant,
    is_running: bool,
}

pub(super) fn run(
    id: String,
    commands: Receiver<Command>,
    faults: Option<Receiver<()>>,
    ready: &SyncSender<Result<()>>,
    done: &Sender<()>,
) {
    let initialized = (|| {
        let apartment = Apartment::new()?;
        let output = Output::new(&id)?;
        Ok((apartment, output))
    })();
    if let Ok((apartment, output)) = initialized {
        let mut worker = Worker {
            id,
            status: Status {
                device_name: output.name.clone(),
                source_count: 0,
                peak: 0.0,
                fault: None,
                generation: 1,
                is_zero_sink: false,
                is_locked: true,
            },
            output: Some(output),
            mix: AudioMix::new(40 * 96, 200 * 96)
                .expect("prime and cap match the fixed 48 kHz stereo format"),
            captures: HashMap::new(),
            failed: HashMap::new(),
            commands,
            faults,
            retry_at: Instant::now(),
            is_running: true,
        };
        if ready.send(Ok(())).is_ok() {
            worker.run();
        }
        drop(worker);
        drop(apartment);
    } else if let Err(error) = initialized {
        let _ = ready.send(Err(error));
    }
    let _ = done.send(());
}
impl Worker {
    fn capture(&mut self, processes: &[ProcessId]) -> HashMap<ProcessId, String> {
        self.captures.retain(|process, _| {
            if processes.contains(process) {
                true
            } else {
                self.mix.remove(*process);
                false
            }
        });
        self.failed.retain(|process, _| processes.contains(process));
        let mut problems = HashMap::new();
        for &process in processes {
            if self.captures.contains_key(&process) {
                continue;
            }
            if let Some((retry, reason)) = self.failed.get(&process)
                && Instant::now() < *retry
            {
                problems.insert(process, reason.clone());
                continue;
            }
            match Capture::new(process) {
                Ok(capture) => {
                    self.mix.add(process);
                    self.captures.insert(process, capture);
                    self.failed.remove(&process);
                }
                Err(error) => {
                    let reason = format!("sound capture failed: {}", describe(&error));
                    self.failed.insert(
                        process,
                        (Instant::now() + Duration::from_secs(10), reason.clone()),
                    );
                    problems.insert(process, reason);
                }
            }
        }
        self.status.source_count = self.captures.len();
        problems
    }
    fn command(&mut self, command: Command) {
        match command {
            Command::Capture(processes, response) => {
                let problems = self.capture(&processes);
                let _ = response.send(problems);
            }
            Command::Status(response) => {
                let _ = response.send(self.status.clone());
                self.status.peak = 0.0;
            }
            Command::Stop => self.is_running = false,
        }
    }
    fn run(&mut self) {
        while self.is_running {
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
            if !self.is_running {
                break;
            }
            self.captures.retain(|process, capture| {
                if let Err(error) = capture.drain(|samples| self.mix.write(*process, samples)) {
                    self.mix.remove(*process);
                    self.failed.insert(
                        *process,
                        (
                            Instant::now() + Duration::from_secs(10),
                            format!("sound capture stopped: {}", describe(&error)),
                        ),
                    );
                    false
                } else {
                    true
                }
            });
            self.status.source_count = self.captures.len();
            if let Some(output) = &mut self.output {
                let rendered = if self
                    .faults
                    .as_ref()
                    .is_some_and(|faults| faults.try_recv().is_ok())
                {
                    Err(Error::from_hresult(AUDCLNT_E_DEVICE_INVALIDATED))
                } else {
                    output.write(|samples| self.mix.read(samples))
                }
                .and_then(|peak| {
                    output.wait(Duration::from_millis(20))?;
                    Ok(peak)
                });
                match rendered {
                    Ok(peak) => self.status.peak = self.status.peak.max(peak),
                    Err(error) => {
                        self.status.fault = Some(describe(&error));
                        self.output = None;
                        self.retry_at = Instant::now() + Duration::from_secs(2);
                    }
                }
            } else {
                if Instant::now() >= self.retry_at {
                    match Output::new(&self.id) {
                        Ok(output) => {
                            self.status.device_name.clone_from(&output.name);
                            self.status.fault = None;
                            self.status.generation += 1;
                            self.output = Some(output);
                        }
                        Err(error) => self.status.fault = Some(describe(&error)),
                    }
                    self.retry_at = Instant::now() + Duration::from_secs(2);
                }
                match self.commands.recv_timeout(Duration::from_millis(20)) {
                    Ok(command) => self.command(command),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => self.is_running = false,
                }
            }
        }
    }
}
