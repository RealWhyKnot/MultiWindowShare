use super::{
    SAMPLE_RATE,
    cancel_render::raise_audio_thread_priority,
    cancel_session::ActiveCancel,
    capture::Capture,
    describe,
    endpoints::{self, DefaultDeviceWatcher},
    shm::{MODE_DIRECT_CHILD, SharedAudioChannel},
    worker::Status,
};
use crate::video::Apartment;
use multiwindowshare_core::{
    audio_mix::AudioMix,
    cancel_sync::{AudioRouting, DirectPacer},
    process_tree::ProcessId,
    resampler::StereoResampler,
};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::Ordering,
        mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError},
    },
    time::{Duration, Instant},
};
use windows::{
    Win32::{Foundation::E_FAIL, Media::Audio::AUDCLNT_E_DEVICE_INVALIDATED},
    core::{Error, HRESULT, Result},
};

const PRIME_SAMPLES: usize = 3840;
const MAX_SAMPLES: usize = 19200;
const RETRY_DELAY: Duration = Duration::from_secs(2);
const DIRECT_READY_TIMEOUT: Duration = Duration::from_secs(3);
const DIRECT_CHILD_STALE_TIMEOUT: Duration = Duration::from_millis(200);

pub(super) enum HostedCommand {
    Capture(Vec<ProcessId>, SyncSender<HashMap<ProcessId, String>>),
    SetRouting(AudioRouting),
    Status(SyncSender<Status>),
    Stop,
}

struct ActiveDirect {
    expected_generation: u32,
    started_at: Instant,
    child_ready: bool,
    resampler: StereoResampler,
    pacer: DirectPacer,
    ring_cursor: u64,
    scratch: Vec<[f32; 2]>,
    last_tick: Instant,
    last_child_hb: u64,
    last_child_seen: Instant,
}

enum OutputModeState {
    Inactive,
    Cancel(ActiveCancel),
    Direct(ActiveDirect),
}

struct HostedWorker {
    channel: Arc<SharedAudioChannel>,
    routing: AudioRouting,
    commands: Receiver<HostedCommand>,
    faults: Option<Receiver<()>>,
    watcher: Option<DefaultDeviceWatcher>,
    watcher_epoch: u64,
    captures: HashMap<ProcessId, Capture>,
    failed: HashMap<ProcessId, (Instant, String)>,
    mix: AudioMix,
    output: OutputModeState,
    status: Status,
    retry_at: Instant,
    is_running: bool,
}

pub(super) fn run(
    channel: Arc<SharedAudioChannel>,
    routing: AudioRouting,
    commands: Receiver<HostedCommand>,
    faults: Option<Receiver<()>>,
    ready: &SyncSender<Result<()>>,
    finished: &Sender<()>,
) {
    let _apartment = match Apartment::new() {
        Ok(apartment) => apartment,
        Err(error) => {
            let _ = ready.send(Err(error));
            let _ = finished.send(());
            return;
        }
    };
    raise_audio_thread_priority();

    let watcher = DefaultDeviceWatcher::new().ok();
    let watcher_epoch = watcher.as_ref().map_or(0, DefaultDeviceWatcher::epoch);
    let mix = AudioMix::new(PRIME_SAMPLES, MAX_SAMPLES)
        .expect("validated audio mix buffer levels are positive");
    let mut worker = HostedWorker {
        channel,
        routing,
        commands,
        faults,
        watcher,
        watcher_epoch,
        captures: HashMap::new(),
        failed: HashMap::new(),
        mix,
        output: OutputModeState::Inactive,
        status: Status {
            device_name: String::new(),
            source_count: 0,
            peak: 0.0,
            fault: None,
            generation: 0,
            is_zero_sink: false,
            is_locked: false,
        },
        retry_at: Instant::now(),
        is_running: true,
    };
    worker.try_open_output();
    let _ = ready.send(Ok(()));
    worker.run();
    worker.channel.set_off();
    let _ = finished.send(());
}

impl HostedWorker {
    fn resolve_target(&self) -> Result<Option<(String, String, bool)>> {
        match &self.routing {
            AudioRouting::Off => Ok(None),
            AudioRouting::Automatic => {
                let device = endpoints::default_device()?;
                let id = endpoints::device_id(&device)?;
                let name = endpoints::name(&device)?;
                Ok(Some((id, name, true)))
            }
            AudioRouting::CancelOnDevice(id) => {
                let device = endpoints::device(id)?;
                let name = endpoints::name(&device)?;
                Ok(Some((id.clone(), name, true)))
            }
            AudioRouting::VirtualSink(id) => {
                let device = endpoints::device(id)?;
                let name = endpoints::name(&device)?;
                Ok(Some((id.clone(), name, false)))
            }
        }
    }

    fn try_open_output(&mut self) {
        self.output = OutputModeState::Inactive;
        self.status.is_locked = false;
        let target = match self.resolve_target() {
            Ok(Some(target)) => target,
            Ok(None) => {
                self.channel.set_off();
                self.status.device_name.clear();
                self.status.fault = None;
                self.status.is_zero_sink = false;
                return;
            }
            Err(error) => {
                self.channel.set_off();
                self.status.fault = Some(describe(&error));
                self.retry_at = Instant::now() + RETRY_DELAY;
                return;
            }
        };

        let (endpoint_id, endpoint_name, use_cancel) = target;
        self.status.device_name = endpoint_name;
        self.status.is_zero_sink = use_cancel;

        if use_cancel {
            match ActiveCancel::open(&endpoint_id, &self.channel) {
                Ok(active) => {
                    self.status.fault = None;
                    self.status.generation += 1;
                    self.output = OutputModeState::Cancel(active);
                }
                Err(error) => {
                    self.channel.set_off();
                    self.status.fault = Some(describe(&error));
                    self.retry_at = Instant::now() + RETRY_DELAY;
                }
            }
        } else {
            let rate = probe_endpoint_rate(&endpoint_id).unwrap_or(SAMPLE_RATE);
            let period = (rate / 100).max(1);
            match self
                .channel
                .configure_endpoint(&endpoint_id, MODE_DIRECT_CHILD, rate, period)
            {
                Ok(generation) => {
                    let now = Instant::now();
                    let child_hb = self.channel.block().child_heartbeat.load(Ordering::Relaxed);
                    self.status.fault = None;
                    self.status.generation += 1;
                    self.status.is_locked = false;
                    self.output = OutputModeState::Direct(ActiveDirect {
                        expected_generation: generation,
                        started_at: now,
                        child_ready: false,
                        resampler: StereoResampler::new(SAMPLE_RATE, rate),
                        pacer: DirectPacer::new(rate, period),
                        ring_cursor: 0,
                        scratch: Vec::new(),
                        last_tick: now,
                        last_child_hb: child_hb,
                        last_child_seen: now,
                    });
                }
                Err(error) => {
                    self.status.fault = Some(describe(&error));
                    self.retry_at = Instant::now() + RETRY_DELAY;
                }
            }
        }
    }

    fn capture(&mut self, wanted: &[ProcessId]) -> HashMap<ProcessId, String> {
        self.captures.retain(|process, _| {
            let keep = wanted.contains(process);
            if !keep {
                self.mix.remove(*process);
            }
            keep
        });
        self.failed.retain(|process, _| wanted.contains(process));
        let mut problems = HashMap::new();
        for &process in wanted {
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

    fn handle_command(&mut self, command: HostedCommand) {
        match command {
            HostedCommand::Capture(processes, response) => {
                let problems = self.capture(&processes);
                let _ = response.send(problems);
            }
            HostedCommand::SetRouting(routing) => {
                if self.routing != routing {
                    self.routing = routing;
                    self.try_open_output();
                }
            }
            HostedCommand::Status(response) => {
                let child_peak = self.channel.take_child_peak();
                self.status.peak = self.status.peak.max(child_peak);
                let _ = response.send(self.status.clone());
                self.status.peak = 0.0;
            }
            HostedCommand::Stop => self.is_running = false,
        }
    }

    fn drain_captures(&mut self) {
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
    }

    fn check_default_device_change(&mut self) {
        let Some(watcher) = &self.watcher else {
            return;
        };
        let epoch = watcher.epoch();
        if epoch == self.watcher_epoch {
            return;
        }
        self.watcher_epoch = epoch;
        if self.routing != AudioRouting::Automatic {
            return;
        }
        let current_default = endpoints::default_device()
            .and_then(|device| endpoints::device_id(&device))
            .ok();
        let active_id = match &self.output {
            OutputModeState::Cancel(active) => Some(active.device_id()),
            OutputModeState::Inactive | OutputModeState::Direct(_) => None,
        };
        if current_default.as_deref() != active_id {
            tracing::info!("Default audio output changed; re-locking zero-sink audio");
            self.try_open_output();
        }
    }

    fn run(&mut self) {
        while self.is_running {
            loop {
                match self.commands.try_recv() {
                    Ok(command) => self.handle_command(command),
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

            self.channel
                .block()
                .parent_heartbeat
                .fetch_add(1, Ordering::Relaxed);
            self.check_default_device_change();
            self.drain_captures();

            let injected_fault = self
                .faults
                .as_ref()
                .is_some_and(|faults| faults.try_recv().is_ok());

            let step_result = if injected_fault {
                Err(Error::from_hresult(AUDCLNT_E_DEVICE_INVALIDATED))
            } else {
                match &mut self.output {
                    OutputModeState::Cancel(active) => {
                        active.step(&self.channel, &mut self.mix).map(|step| {
                            self.status.is_locked = step.is_locked;
                            self.status.peak = self.status.peak.max(step.peak);
                        })
                    }
                    OutputModeState::Direct(_) => self.step_direct(),
                    OutputModeState::Inactive => {
                        if self.routing != AudioRouting::Off && Instant::now() >= self.retry_at {
                            self.try_open_output();
                        }
                        match self.commands.recv_timeout(Duration::from_millis(20)) {
                            Ok(command) => self.handle_command(command),
                            Err(RecvTimeoutError::Timeout) => {}
                            Err(RecvTimeoutError::Disconnected) => self.is_running = false,
                        }
                        Ok(())
                    }
                }
            };

            if let Err(error) = step_result {
                self.status.fault = Some(describe(&error));
                self.status.is_locked = false;
                self.output = OutputModeState::Inactive;
                self.channel.set_off();
                self.retry_at = Instant::now() + RETRY_DELAY;
            }
        }
    }

    fn step_direct(&mut self) -> Result<()> {
        let OutputModeState::Direct(active) = &mut self.output else {
            return Ok(());
        };
        let block = self.channel.block();
        let child_fault = block.child_fault_code.load(Ordering::Acquire);
        if child_fault != 0 {
            return Err(Error::from_hresult(HRESULT(child_fault.cast_signed())));
        }
        let child_hb = block.child_heartbeat.load(Ordering::Relaxed);
        if child_hb != active.last_child_hb {
            active.last_child_hb = child_hb;
            active.last_child_seen = Instant::now();
        }
        let ready =
            block.child_ready_generation.load(Ordering::Acquire) >= active.expected_generation;
        if !ready {
            self.status.is_locked = false;
            if active.started_at.elapsed() > DIRECT_READY_TIMEOUT {
                return Err(Error::new(
                    E_FAIL,
                    "output audio host did not open the audio device",
                ));
            }
            active.last_tick = Instant::now();
            std::thread::sleep(Duration::from_millis(4));
            return Ok(());
        }
        if !active.child_ready {
            active.child_ready = true;
            active.last_child_hb = child_hb;
            active.last_child_seen = Instant::now();
            active.last_tick = Instant::now();
        }
        if active.last_child_seen.elapsed() > DIRECT_CHILD_STALE_TIMEOUT {
            self.status.is_locked = false;
            return Err(Error::new(E_FAIL, "output audio host became unresponsive"));
        }
        self.status.is_locked = true;

        let now = Instant::now();
        let elapsed_nanos = now.duration_since(active.last_tick).as_nanos();
        active.last_tick = now;
        let child_consumed = block.child_consumed_frame.load(Ordering::Acquire);
        let frames =
            active
                .pacer
                .frames_to_produce(elapsed_nanos, active.ring_cursor, child_consumed);
        if frames == 0 {
            std::thread::sleep(Duration::from_millis(4));
            return Ok(());
        }
        active.scratch.resize(frames, [0.0, 0.0]);
        let mix = &mut self.mix;
        active
            .resampler
            .fill_frames(&mut active.scratch, |samples| mix.read(samples));
        let mut peak = 0.0_f32;
        for sample in &active.scratch {
            peak = peak.max(sample[0].abs()).max(sample[1].abs());
            self.channel.write_ring_frame(active.ring_cursor, *sample);
            active.ring_cursor += 1;
        }
        self.status.peak = self.status.peak.max(peak);
        block
            .published_frame
            .store(active.ring_cursor, Ordering::Release);
        self.channel.signal_data_ready();
        Ok(())
    }
}

fn probe_endpoint_rate(device_id: &str) -> Result<u32> {
    let device = endpoints::device(device_id)?;
    // SAFETY: activates a temporary IAudioClient solely to read its native mix sample rate.
    unsafe {
        let client: windows::Win32::Media::Audio::IAudioClient =
            device.Activate(windows::Win32::System::Com::CLSCTX_ALL, None)?;
        let mix_ptr = client.GetMixFormat()?;
        let rate = (*mix_ptr).nSamplesPerSec;
        windows::Win32::System::Com::CoTaskMemFree(Some(mix_ptr.cast()));
        Ok(rate)
    }
}
