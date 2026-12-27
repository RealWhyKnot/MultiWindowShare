use super::protocol::{HostCommand, HostEvent, WireTarget};
use crate::{
    audio::shm::SharedAudioChannel,
    native::{WindowId, enumeration::CaptureTarget},
    ui::{ShareBackend, ShareEvent},
};
use multiwindowshare_core::{grid_layout::SourceSize, process_tree::ProcessId};
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Write},
    os::windows::{io::AsRawHandle, process::CommandExt},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, E_FAIL, HANDLE, HWND},
        System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        },
    },
    core::{Error, Result},
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

struct KillOnCloseJob(HANDLE);

impl KillOnCloseJob {
    fn new() -> Result<Self> {
        // SAFETY: creates an unnamed Job Object configured to terminate assigned children on handle close.
        unsafe {
            let job = CreateJobObjectW(None, None)?;
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let result = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&info).cast(),
                u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
                    .expect("job limit struct fits u32"),
            );
            if let Err(error) = result {
                let _ = CloseHandle(job);
                return Err(error);
            }
            Ok(Self(job))
        }
    }

    fn assign(&self, child: &Child) -> Result<()> {
        let raw = HANDLE(child.as_raw_handle());
        // SAFETY: self.0 is a live job handle and raw is the live child process handle.
        unsafe { AssignProcessToJobObject(self.0, raw) }
    }
}

impl Drop for KillOnCloseJob {
    fn drop(&mut self) {
        // SAFETY: closes the owned job object handle once.
        unsafe {
            if let Err(error) = CloseHandle(self.0) {
                tracing::debug!(%error, "Could not close share-host job object");
            }
        }
    }
}

struct RunningHost {
    _job: KillOnCloseJob,
    child: Child,
    stdin: ChildStdin,
    events: Receiver<HostEvent>,
    reader: Option<JoinHandle<()>>,
    channel: Arc<SharedAudioChannel>,
    window: WindowId,
    pid: ProcessId,
}

#[derive(Default)]
pub struct HostedShare {
    running: Option<RunningHost>,
    canvas: SourceSize,
    pending_events: VecDeque<ShareEvent>,
}

impl HostedShare {
    #[must_use]
    pub fn child_pid(&self) -> Option<ProcessId> {
        self.running.as_ref().map(|host| host.pid)
    }

    #[must_use]
    pub fn output_window(&self) -> Option<WindowId> {
        self.running.as_ref().map(|host| host.window)
    }

    #[must_use]
    pub fn audio_channel(&self) -> Option<Arc<SharedAudioChannel>> {
        self.running.as_ref().map(|host| Arc::clone(&host.channel))
    }

    pub fn request_rebuild(&mut self) -> Result<()> {
        if let Some(host) = &mut self.running {
            send_command(&mut host.stdin, &HostCommand::RequestRebuild)?;
        }
        Ok(())
    }

    fn handle_event(&mut self, event: HostEvent) {
        match event {
            HostEvent::CanvasChanged { canvas } => {
                self.canvas = canvas.into();
                self.pending_events.push_back(ShareEvent::Canvas);
            }
            HostEvent::SourceClosed { window } => {
                let id = WindowId::from_handle(HWND(std::ptr::with_exposed_provenance_mut(window)));
                self.pending_events.push_back(ShareEvent::SourceClosed(id));
            }
            HostEvent::Closed { reason } => {
                self.pending_events.push_back(ShareEvent::Closed(reason));
            }
            HostEvent::Error { message } => {
                tracing::warn!(%message, "Share host reported an error");
            }
            HostEvent::Ready { .. } | HostEvent::ReplaceResult { .. } | HostEvent::Stopped => {}
        }
    }
}

impl ShareBackend for HostedShare {
    fn start(&mut self, sources: &[CaptureTarget], canvas: SourceSize) -> Result<Vec<String>> {
        self.stop();
        self.pending_events.clear();

        let job = KillOnCloseJob::new()?;
        let channel = Arc::new(SharedAudioChannel::create()?);
        let exe = std::env::current_exe().map_err(Error::from)?;
        let mut child = Command::new(exe)
            .args(["--share-host", channel.name()])
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(Error::from)?;
        if let Err(error) = job.assign(&child) {
            tracing::debug!(%error, "Could not assign share-host child to job object");
        }

        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| Error::new(E_FAIL, "share-host stdin unavailable"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| Error::new(E_FAIL, "share-host stdout unavailable"))?;

        let (tx, rx) = mpsc::channel();
        let reader = thread::Builder::new()
            .name("share-host-reader".to_owned())
            .spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else {
                        break;
                    };
                    if let Ok(event) = serde_json::from_str::<HostEvent>(&line)
                        && tx.send(event).is_err()
                    {
                        break;
                    }
                }
            })
            .map_err(Error::from)?;

        let wire_sources: Vec<WireTarget> = sources.iter().map(WireTarget::from).collect();
        send_command(
            &mut stdin,
            &HostCommand::Start {
                sources: wire_sources,
                canvas: canvas.into(),
            },
        )?;

        let deadline = Instant::now() + Duration::from_secs(10);
        let (window, pid, failed) = loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                channel.request_stop();
                let _ = child.kill();
                let _ = child.wait();
                return Err(Error::new(E_FAIL, "share host did not start in time"));
            }
            match rx.recv_timeout(remaining) {
                Ok(HostEvent::Ready {
                    window,
                    pid,
                    failed,
                }) => {
                    let hwnd = HWND(std::ptr::with_exposed_provenance_mut(window));
                    break (WindowId::from_handle(hwnd), ProcessId(pid), failed);
                }
                Ok(HostEvent::Error { message }) => {
                    channel.request_stop();
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(Error::new(E_FAIL, message));
                }
                Ok(event) => self.handle_event(event),
                Err(_) => {
                    channel.request_stop();
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(Error::new(E_FAIL, "share host closed before starting"));
                }
            }
        };

        self.canvas = canvas;
        self.running = Some(RunningHost {
            _job: job,
            child,
            stdin,
            events: rx,
            reader: Some(reader),
            channel,
            window,
            pid,
        });
        Ok(failed)
    }

    fn stop(&mut self) {
        if let Some(mut host) = self.running.take() {
            host.channel.request_stop();
            let _ = send_command(&mut host.stdin, &HostCommand::Stop);
            drop(host.stdin);
            let deadline = Instant::now() + Duration::from_secs(3);
            while Instant::now() < deadline {
                if matches!(host.child.try_wait(), Ok(Some(_))) {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
            if !matches!(host.child.try_wait(), Ok(Some(_))) {
                let _ = host.child.kill();
                let _ = host.child.wait();
            }
            if let Some(reader) = host.reader.take() {
                let _ = reader.join();
            }
        }
    }

    fn replace_sources(&mut self, sources: &[CaptureTarget]) -> Result<()> {
        let Some(host) = &mut self.running else {
            return Ok(());
        };
        let wire_sources: Vec<WireTarget> = sources.iter().map(WireTarget::from).collect();
        send_command(
            &mut host.stdin,
            &HostCommand::ReplaceSources {
                sources: wire_sources,
            },
        )?;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(Error::new(
                    E_FAIL,
                    "share host did not confirm source update",
                ));
            }
            let received = {
                let Some(host) = &self.running else {
                    return Err(Error::new(E_FAIL, "share host stopped unexpectedly"));
                };
                host.events.recv_timeout(remaining)
            };
            match received {
                Ok(HostEvent::ReplaceResult { error }) => {
                    return match error {
                        Some(message) => Err(Error::new(E_FAIL, message)),
                        None => Ok(()),
                    };
                }
                Ok(HostEvent::Error { message }) => return Err(Error::new(E_FAIL, message)),
                Ok(event) => self.handle_event(event),
                Err(_) => return Err(Error::new(E_FAIL, "share host stopped unexpectedly")),
            }
        }
    }

    fn set_canvas(&mut self, canvas: SourceSize) {
        if let Some(host) = &mut self.running
            && let Err(error) = send_command(
                &mut host.stdin,
                &HostCommand::SetCanvas {
                    canvas: canvas.into(),
                },
            )
        {
            tracing::debug!(%error, "Could not forward canvas resize to share host");
        }
    }

    fn canvas(&self) -> SourceSize {
        self.canvas
    }

    fn poll(&mut self) -> Option<ShareEvent> {
        let mut drained = Vec::new();
        if let Some(host) = &self.running {
            while let Ok(event) = host.events.try_recv() {
                drained.push(event);
            }
        }
        for event in drained {
            self.handle_event(event);
        }
        self.pending_events.pop_front()
    }

    fn audio_channel(&self) -> Option<Arc<SharedAudioChannel>> {
        self.running.as_ref().map(|host| Arc::clone(&host.channel))
    }

    fn host_process(&self) -> Option<ProcessId> {
        self.running.as_ref().map(|host| host.pid)
    }
}

impl Drop for HostedShare {
    fn drop(&mut self) {
        self.stop();
    }
}

fn send_command(stdin: &mut ChildStdin, command: &HostCommand) -> Result<()> {
    let line = serde_json::to_string(command)
        .map_err(|error| Error::new(E_FAIL, format!("serialize host command: {error}")))?;
    writeln!(stdin, "{line}").map_err(Error::from)?;
    stdin.flush().map_err(Error::from)
}
