use super::protocol::{HostCommand, HostEvent};
use crate::{
    AppError,
    audio::{cancel_render::run_child_audio_loop, shm::SharedAudioChannel},
    native::enumeration::CaptureTarget,
    ui::{ShareBackend, ShareEvent},
    video::{VideoShare, pump},
};
use std::{
    io::{self, BufRead, Write},
    sync::{
        Arc,
        mpsc::{self, TryRecvError},
    },
    thread,
    time::Duration,
};

pub(crate) fn run(shm_name: &str) -> Result<(), AppError> {
    let channel = Arc::new(SharedAudioChannel::open(shm_name)?);
    let audio_channel = Arc::clone(&channel);
    let audio_thread = thread::Builder::new()
        .name("host-audio-plus".to_owned())
        .spawn(move || run_child_audio_loop(&audio_channel))?;

    let (cmd_tx, cmd_rx) = mpsc::channel::<HostCommand>();
    thread::Builder::new()
        .name("host-stdin".to_owned())
        .spawn(move || {
            let stdin = io::stdin();
            for line in stdin.lock().lines() {
                let Ok(line) = line else {
                    break;
                };
                if line.trim().is_empty() {
                    continue;
                }
                match serde_json::from_str::<HostCommand>(&line) {
                    Ok(command) => {
                        let is_stop = matches!(command, HostCommand::Stop);
                        if cmd_tx.send(command).is_err() || is_stop {
                            break;
                        }
                    }
                    Err(error) => {
                        tracing::debug!(%error, "Ignored malformed host command");
                    }
                }
            }
            let _ = cmd_tx.send(HostCommand::Stop);
        })?;

    let mut video = VideoShare::default();
    let mut is_running = true;
    while is_running {
        loop {
            match cmd_rx.try_recv() {
                Ok(HostCommand::Start { sources, canvas }) => {
                    let targets: Vec<CaptureTarget> =
                        sources.into_iter().map(CaptureTarget::from).collect();
                    match video.start(&targets, canvas.into()) {
                        Ok(failed) => {
                            let window = video.window().map_or(0, |win| win.value());
                            emit(&HostEvent::Ready {
                                window,
                                pid: std::process::id(),
                                failed,
                            });
                        }
                        Err(error) => {
                            emit(&HostEvent::Error {
                                message: error.to_string(),
                            });
                        }
                    }
                }
                Ok(HostCommand::ReplaceSources { sources }) => {
                    let targets: Vec<CaptureTarget> =
                        sources.into_iter().map(CaptureTarget::from).collect();
                    let error = video
                        .replace_sources(&targets)
                        .err()
                        .map(|err| err.to_string());
                    emit(&HostEvent::ReplaceResult { error });
                }
                Ok(HostCommand::SetCanvas { canvas }) => {
                    video.set_canvas(canvas.into());
                }
                Ok(HostCommand::RequestRebuild) => {
                    if let Err(error) = video.request_rebuild() {
                        tracing::debug!(%error, "Host video rebuild request failed");
                    }
                }
                Ok(HostCommand::Stop) => {
                    is_running = false;
                    break;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    is_running = false;
                    break;
                }
            }
        }

        if !is_running {
            break;
        }
        pump();
        while let Some(event) = video.poll() {
            match event {
                ShareEvent::Canvas => {
                    emit(&HostEvent::CanvasChanged {
                        canvas: video.canvas().into(),
                    });
                }
                ShareEvent::SourceClosed(window) => {
                    emit(&HostEvent::SourceClosed {
                        window: window.value(),
                    });
                }
                ShareEvent::Closed(reason) => {
                    emit(&HostEvent::Closed { reason });
                }
            }
        }
        thread::sleep(Duration::from_millis(4));
    }

    channel.request_stop();
    video.stop();
    if let Err(panic) = audio_thread.join() {
        tracing::error!(?panic, "Host audio thread stopped unexpectedly");
    }
    emit(&HostEvent::Stopped);
    Ok(())
}

fn emit(event: &HostEvent) {
    if let Ok(line) = serde_json::to_string(event) {
        let mut stdout = io::stdout().lock();
        let _ = writeln!(stdout, "{line}");
        let _ = stdout.flush();
    }
}
