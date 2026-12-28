use super::{
    SAMPLE_RATE,
    cancel_render::NativeRenderStream,
    shm::{MODE_CANCEL_PAIR, RING_FRAMES, SharedAudioChannel},
};
use multiwindowshare_core::{
    audio_mix::AudioMix,
    cancel_sync::{
        LOCK_FADE_FRAMES, RenderPolarity, SyncDecision, SyncSample, evaluate_sync, lock_fade_gain,
    },
    resampler::StereoResampler,
};
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use windows::{
    Win32::Foundation::E_FAIL,
    core::{Error, HRESULT, Result},
};

const SETTLE_DELAY: Duration = Duration::from_millis(90);
const CHILD_STALE_TIMEOUT: Duration = Duration::from_millis(200);
const READY_TIMEOUT: Duration = Duration::from_secs(3);
const SETTLE_TIMEOUT: Duration = Duration::from_secs(3);
const SYNC_ATTEMPT_TIMEOUT: Duration = Duration::from_millis(1500);
const MAX_SYNC_ATTEMPTS: u32 = 30;

enum CancelState {
    WaitingChildReady {
        expected_generation: u32,
        started_at: Instant,
    },
    Settling {
        until: Instant,
        started_at: Instant,
    },
    Syncing {
        sequence: u32,
        parent_done: bool,
        started_at: Instant,
        attempts: u32,
    },
    Locked {
        desync_baseline: u32,
        start_frame: u64,
        ring_cursor: u64,
    },
}

pub(super) struct CancelStep {
    pub(super) is_locked: bool,
    pub(super) peak: f32,
}

pub(super) struct ActiveCancel {
    stream: NativeRenderStream,
    total_written: u64,
    origin: Option<u64>,
    state: CancelState,
    resampler: StereoResampler,
    scratch: Vec<[f32; 2]>,
    last_child_hb: u64,
    last_child_seen: Instant,
    sync_counter: u32,
}

impl ActiveCancel {
    pub(super) fn open(endpoint_id: &str, channel: &SharedAudioChannel) -> Result<Self> {
        let session_guid = channel.session_guid();
        let stream = NativeRenderStream::open(endpoint_id, &session_guid)?;
        let rate = stream.sample_rate();
        let period = stream.period_frames();
        let total_written = u64::from(stream.buffer_frames());
        let generation =
            channel.configure_endpoint(stream.device_id(), MODE_CANCEL_PAIR, rate, period)?;
        let child_hb = channel.block().child_heartbeat.load(Ordering::Relaxed);
        Ok(Self {
            stream,
            total_written,
            origin: None,
            state: CancelState::WaitingChildReady {
                expected_generation: generation,
                started_at: Instant::now(),
            },
            resampler: StereoResampler::new(SAMPLE_RATE, rate),
            scratch: Vec::new(),
            last_child_hb: child_hb,
            last_child_seen: Instant::now(),
            sync_counter: 0,
        })
    }

    pub(super) fn device_id(&self) -> &str {
        self.stream.device_id()
    }

    pub(super) fn step(
        &mut self,
        channel: &SharedAudioChannel,
        mix: &mut AudioMix,
    ) -> Result<CancelStep> {
        self.stream.wait(Duration::from_millis(30))?;

        let block = channel.block();
        let child_fault = block.child_fault_code.load(Ordering::Acquire);
        if child_fault != 0 {
            return Err(Error::from_hresult(HRESULT(child_fault.cast_signed())));
        }

        let child_hb = block.child_heartbeat.load(Ordering::Relaxed);
        if child_hb != self.last_child_hb {
            self.last_child_hb = child_hb;
            self.last_child_seen = Instant::now();
        }
        let child_alive = self.last_child_seen.elapsed() <= CHILD_STALE_TIMEOUT;

        let pad = self.stream.padding()?;
        let avail = self.stream.buffer_frames().saturating_sub(pad);

        if pad == 0 && matches!(self.state, CancelState::Locked { .. }) {
            block.desync_count.fetch_add(1, Ordering::AcqRel);
            block.locked_seq.store(0, Ordering::Release);
            let now = Instant::now();
            self.state = CancelState::Settling {
                until: now + SETTLE_DELAY,
                started_at: now,
            };
            self.stream.write_silence(self.stream.buffer_frames())?;
            self.total_written += u64::from(self.stream.buffer_frames());
            return Ok(CancelStep {
                is_locked: false,
                peak: 0.0,
            });
        }

        match &mut self.state {
            CancelState::WaitingChildReady {
                expected_generation,
                started_at,
            } => {
                if block.child_ready_generation.load(Ordering::Acquire) >= *expected_generation {
                    let now = Instant::now();
                    self.last_child_hb = child_hb;
                    self.last_child_seen = now;
                    self.state = CancelState::Settling {
                        until: now + SETTLE_DELAY,
                        started_at: now,
                    };
                } else if started_at.elapsed() > READY_TIMEOUT {
                    return Err(Error::new(
                        E_FAIL,
                        "output audio host did not open the audio device",
                    ));
                }
                self.stream.write_silence(avail)?;
                self.total_written += u64::from(avail);
                Ok(CancelStep {
                    is_locked: false,
                    peak: 0.0,
                })
            }
            CancelState::Settling { until, started_at } => {
                self.stream.write_silence(avail)?;
                self.total_written += u64::from(avail);
                if Instant::now() >= *until && child_alive {
                    self.sync_counter = self.sync_counter.wrapping_add(1).max(1);
                    let seq = self.sync_counter;
                    block.locked_seq.store(0, Ordering::Release);
                    block.sync_seq.store(seq, Ordering::Release);
                    self.state = CancelState::Syncing {
                        sequence: seq,
                        parent_done: false,
                        started_at: Instant::now(),
                        attempts: 1,
                    };
                } else if started_at.elapsed() > SETTLE_TIMEOUT {
                    return Err(Error::new(
                        E_FAIL,
                        "output audio host became unresponsive while settling",
                    ));
                }
                Ok(CancelStep {
                    is_locked: false,
                    peak: 0.0,
                })
            }
            CancelState::Syncing {
                sequence,
                parent_done,
                started_at,
                attempts,
            } => {
                let seq = *sequence;
                if !*parent_done {
                    let qpc = self.stream.clock_qpc()?;
                    self.origin = Some(self.total_written.saturating_sub(u64::from(pad)));
                    block.parent_qpc.store(qpc, Ordering::Relaxed);
                    block.parent_pad_at_sync.store(pad, Ordering::Relaxed);
                    block.parent_sync_done.store(seq, Ordering::Release);
                    *parent_done = true;
                }
                self.stream.write_silence(avail)?;
                self.total_written += u64::from(avail);

                if *parent_done && block.child_sync_done.load(Ordering::Acquire) == seq {
                    let decision = evaluate_sync(SyncSample {
                        parent_qpc: block.parent_qpc.load(Ordering::Relaxed),
                        child_qpc: block.child_qpc.load(Ordering::Relaxed),
                        parent_pad: block.parent_pad_at_sync.load(Ordering::Relaxed),
                        child_pad: block.child_pad_at_sync.load(Ordering::Relaxed),
                        period_frames: self.stream.period_frames(),
                    });
                    match decision {
                        SyncDecision::RetryStraddled { qpc_delta_hns } => {
                            if *attempts >= MAX_SYNC_ATTEMPTS {
                                return Err(Error::new(
                                    E_FAIL,
                                    "zero-sink audio streams could not align",
                                ));
                            }
                            tracing::debug!(
                                qpc_delta_hns,
                                attempt = *attempts,
                                "Zero-sink sync straddled audio quantum; retrying"
                            );
                            let next_attempts = *attempts + 1;
                            self.sync_counter = self.sync_counter.wrapping_add(1).max(1);
                            let next_seq = self.sync_counter;
                            block.sync_seq.store(next_seq, Ordering::Release);
                            self.state = CancelState::Syncing {
                                sequence: next_seq,
                                parent_done: false,
                                started_at: Instant::now(),
                                attempts: next_attempts,
                            };
                        }
                        SyncDecision::Locked {
                            start_frame,
                            qpc_delta_hns,
                        } => {
                            tracing::info!(
                                qpc_delta_hns,
                                start_frame,
                                rate = self.stream.sample_rate(),
                                device = self.stream.device_name(),
                                "Zero-sink audio phase cancellation locked"
                            );
                            let desync_baseline = block.desync_count.load(Ordering::Acquire);
                            block.start_frame.store(start_frame, Ordering::Release);
                            block.published_frame.store(start_frame, Ordering::Release);
                            block.locked_seq.store(seq, Ordering::Release);
                            channel.signal_data_ready();
                            self.state = CancelState::Locked {
                                desync_baseline,
                                start_frame,
                                ring_cursor: start_frame,
                            };
                            return Ok(CancelStep {
                                is_locked: true,
                                peak: 0.0,
                            });
                        }
                    }
                } else if started_at.elapsed() > SYNC_ATTEMPT_TIMEOUT {
                    return Err(Error::new(
                        E_FAIL,
                        "output audio host did not finish sync in time",
                    ));
                }
                Ok(CancelStep {
                    is_locked: false,
                    peak: 0.0,
                })
            }
            CancelState::Locked {
                desync_baseline,
                start_frame,
                ring_cursor,
            } => {
                let current_desync = block.desync_count.load(Ordering::Acquire);
                if current_desync != *desync_baseline || !child_alive {
                    block.locked_seq.store(0, Ordering::Release);
                    let now = Instant::now();
                    self.state = CancelState::Settling {
                        until: now + SETTLE_DELAY,
                        started_at: now,
                    };
                    self.stream.write_silence(avail)?;
                    self.total_written += u64::from(avail);
                    return Ok(CancelStep {
                        is_locked: false,
                        peak: 0.0,
                    });
                }

                let Some(base) = self.origin else {
                    self.stream.write_silence(avail)?;
                    self.total_written += u64::from(avail);
                    return Ok(CancelStep {
                        is_locked: false,
                        peak: 0.0,
                    });
                };
                if avail == 0 {
                    return Ok(CancelStep {
                        is_locked: true,
                        peak: 0.0,
                    });
                }

                let first_t = self.total_written.saturating_sub(base);
                let end_t = first_t + u64::from(avail);
                let start_at = *start_frame;
                let produce_target = end_t.saturating_add(u64::from(self.stream.period_frames()));
                let half_ring =
                    u64::try_from(RING_FRAMES / 2).expect("half ring buffer frames fit in u64");

                if produce_target.saturating_sub(*ring_cursor) > half_ring {
                    block.desync_count.fetch_add(1, Ordering::AcqRel);
                    block.locked_seq.store(0, Ordering::Release);
                    let now = Instant::now();
                    self.state = CancelState::Settling {
                        until: now + SETTLE_DELAY,
                        started_at: now,
                    };
                    self.stream.write_silence(avail)?;
                    self.total_written += u64::from(avail);
                    return Ok(CancelStep {
                        is_locked: false,
                        peak: 0.0,
                    });
                }

                if produce_target > *ring_cursor {
                    let produce = usize::try_from(produce_target - *ring_cursor)
                        .expect("ring produce frame count fits usize");
                    self.scratch.resize(produce, [0.0, 0.0]);
                    self.resampler
                        .fill_frames(&mut self.scratch, |samples| mix.read(samples));
                    let cursor_base = *ring_cursor;
                    for (offset, raw) in self.scratch.iter().enumerate() {
                        let frame = cursor_base
                            + u64::try_from(offset).expect("frame offset index fits in u64");
                        let gain = lock_fade_gain(frame, start_at, LOCK_FADE_FRAMES);
                        channel.write_ring_frame(frame, [raw[0] * gain, raw[1] * gain]);
                    }
                    *ring_cursor = produce_target;
                    block
                        .published_frame
                        .store(produce_target, Ordering::Release);
                    channel.signal_data_ready();
                }

                let peak = self
                    .stream
                    .write_frames(avail, RenderPolarity::Negative, |index| {
                        let frame =
                            first_t + u64::try_from(index).expect("frame offset index fits in u64");
                        if frame < start_at {
                            [0.0, 0.0]
                        } else {
                            channel.read_ring_frame(frame)
                        }
                    })?;
                self.total_written += u64::from(avail);
                Ok(CancelStep {
                    is_locked: true,
                    peak,
                })
            }
        }
    }
}
