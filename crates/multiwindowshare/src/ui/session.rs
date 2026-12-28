use super::{Feedback, Request, ShareBackend, ShareEvent};
use crate::{
    audio::{Status, controller::AudioControl},
    host::HostedShare,
};
use multiwindowshare_core::cancel_sync::AudioRouting;
use std::{
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread::{self, JoinHandle},
    time::Duration,
};

pub(super) struct Session {
    input: Option<Sender<Request>>,
    pub events: Receiver<Feedback>,
    worker: Option<JoinHandle<()>>,
}

impl Session {
    pub(super) fn start(initial: Request) -> std::io::Result<Self> {
        let (input, requests) = mpsc::channel();
        let (events, receiver) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("share-session".to_owned())
            .spawn(move || {
                let error = run(initial, &requests, &events).err();
                let _ = events.send(Feedback::Stopped(error));
            })?;
        Ok(Self {
            input: Some(input),
            events: receiver,
            worker: Some(worker),
        })
    }

    pub(super) fn update(&mut self, request: Option<Request>) {
        if let Some(request) = request {
            if let Some(sender) = &self.input {
                let _ = sender.send(request);
            }
        } else {
            self.input.take();
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.input.take();
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            tracing::error!("Sharing worker exited unexpectedly");
        }
    }
}

fn run(
    mut current: Request,
    requests: &Receiver<Request>,
    events: &Sender<Feedback>,
) -> Result<(), String> {
    let mut host = HostedShare::default();
    let mut audio = AudioControl::new();
    let failed = host
        .start(&current.targets, current.canvas)
        .map_err(|error| format!("Couldn't start sharing. {error}"))?;
    let _ = events.send(Feedback::Started);
    if !failed.is_empty() {
        let _ = events.send(Feedback::Failure(format!(
            "Couldn't share {}",
            failed.join(", ")
        )));
    }
    let mut sync = true;
    loop {
        while let Some(event) = host.poll() {
            match event {
                ShareEvent::Closed(reason) => return reason.map_or(Ok(()), Err),
                ShareEvent::Canvas => {
                    let _ = events.send(Feedback::Canvas(host.canvas()));
                }
                ShareEvent::SourceClosed(window) => {
                    current.targets.retain(|target| target.window != window);
                    let _ = events.send(Feedback::ClosedSource(window));
                    if current.targets.is_empty() {
                        return Ok(());
                    }
                    sync = true;
                }
            }
        }
        match requests.recv_timeout(Duration::from_millis(50)) {
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
            Ok(first) => {
                let mut next = requests.try_iter().last().unwrap_or(first);
                if next.targets != current.targets {
                    if let Err(error) = host.replace_sources(&next.targets) {
                        let survivors: std::collections::HashSet<_> =
                            next.targets.iter().map(|target| target.window).collect();
                        current
                            .targets
                            .retain(|target| survivors.contains(&target.window));
                        if current.targets.is_empty()
                            || host.replace_sources(&current.targets).is_err()
                        {
                            return Err(format!(
                                "Sharing stopped. Couldn't change windows. {error}"
                            ));
                        }
                        let active: std::collections::HashSet<_> =
                            current.targets.iter().map(|target| target.window).collect();
                        for target in &next.targets {
                            if !active.contains(&target.window) {
                                let _ = events.send(Feedback::ClosedSource(target.window));
                            }
                        }
                        let _ = events
                            .send(Feedback::Failure(format!("Couldn't add windows. {error}")));
                        next.targets.clone_from(&current.targets);
                    }
                    sync = true;
                }
                if next.canvas != current.canvas {
                    host.set_canvas(next.canvas);
                }
                sync |= current.routing != next.routing;
                current = next;
            }
        }
        let mut polled_status = None;
        if sync || audio.due() {
            sync = false;
            let channel = host
                .audio_channel()
                .ok_or_else(|| "The output closed.".to_owned())?;
            let (warnings, status) =
                audio.update_hosted(channel, &current.routing, &current.targets);
            if !warnings.is_empty() {
                let _ = events.send(Feedback::Failure(warnings.join(" · ")));
            }
            if let Some(status) = status {
                polled_status = Some(status);
            } else if current.routing != AudioRouting::Off && audio.share_mut().is_none() {
                let _ = events.send(Feedback::Audio(fault(audio.status.clone())));
            }
        }
        if let Some(status) = polled_status {
            if events.send(Feedback::Audio(status)).is_err() {
                break;
            }
        } else if let Some(share) = audio.share_mut() {
            let status = share
                .status()
                .unwrap_or_else(|error| fault(error.to_string()));
            if events.send(Feedback::Audio(status)).is_err() {
                break;
            }
        }
    }
    audio.stop();
    host.stop();
    Ok(())
}

fn fault(message: String) -> Status {
    Status {
        device_name: String::new(),
        source_count: 0,
        peak: 0.0,
        fault: Some(message),
        generation: 0,
        is_zero_sink: true,
        is_locked: false,
    }
}
