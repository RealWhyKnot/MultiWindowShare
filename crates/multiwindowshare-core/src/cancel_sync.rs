use num_traits::ToPrimitive;

pub const QPC_LOCK_TOLERANCE_HNS: u64 = 25_000;
pub const LOCK_FADE_FRAMES: u32 = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyncSample {
    pub parent_qpc: u64,
    pub child_qpc: u64,
    pub parent_pad: u32,
    pub child_pad: u32,
    pub period_frames: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncDecision {
    RetryStraddled {
        qpc_delta_hns: u64,
    },
    Locked {
        start_frame: u64,
        qpc_delta_hns: u64,
    },
}

#[must_use]
pub fn evaluate_sync(sample: SyncSample) -> SyncDecision {
    if sample.parent_qpc == 0 || sample.child_qpc == 0 {
        return SyncDecision::RetryStraddled {
            qpc_delta_hns: u64::MAX,
        };
    }
    let qpc_delta_hns = sample.parent_qpc.abs_diff(sample.child_qpc);
    if qpc_delta_hns >= QPC_LOCK_TOLERANCE_HNS {
        return SyncDecision::RetryStraddled { qpc_delta_hns };
    }
    let margin = u64::from(sample.period_frames.max(480)).saturating_mul(2);
    let max_pad = u64::from(sample.parent_pad.max(sample.child_pad));
    SyncDecision::Locked {
        start_frame: max_pad.saturating_add(margin),
        qpc_delta_hns,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DirectPacer {
    sample_rate: u32,
    cushion_frames: u64,
    max_batch_frames: u64,
    nanos_remainder: u128,
}

impl DirectPacer {
    #[must_use]
    pub fn new(sample_rate: u32, period_frames: u32) -> Self {
        let rate = sample_rate.max(1);
        let min_cushion = u64::from((rate / 50).max(1));
        let cushion_frames = u64::from(period_frames.max(1))
            .saturating_mul(2)
            .max(min_cushion);
        let max_batch_frames = u64::from((rate / 25).max(1)).max(cushion_frames);
        Self {
            sample_rate: rate,
            cushion_frames,
            max_batch_frames,
            nanos_remainder: 0,
        }
    }

    #[must_use]
    pub fn cushion_frames(&self) -> u64 {
        self.cushion_frames
    }

    #[must_use]
    pub fn frames_to_produce(
        &mut self,
        elapsed_nanos: u128,
        published_frame: u64,
        child_consumed_frame: u64,
    ) -> usize {
        if child_consumed_frame > 0 {
            self.nanos_remainder = 0;
            let target = child_consumed_frame.saturating_add(self.cushion_frames);
            let needed = target
                .saturating_sub(published_frame)
                .min(self.max_batch_frames);
            return usize::try_from(needed).unwrap_or(usize::MAX);
        }
        let capped_nanos = elapsed_nanos.min(40_000_000);
        let scaled = capped_nanos
            .saturating_mul(u128::from(self.sample_rate))
            .saturating_add(self.nanos_remainder);
        let frames = scaled / 1_000_000_000;
        self.nanos_remainder = scaled % 1_000_000_000;
        let clamped = u64::try_from(frames)
            .unwrap_or(self.max_batch_frames)
            .min(self.max_batch_frames);
        usize::try_from(clamped).unwrap_or(usize::MAX)
    }
}

#[must_use]
pub fn lock_fade_gain(frame: u64, start_frame: u64, fade_frames: u32) -> f32 {
    if frame < start_frame {
        return 0.0;
    }
    if fade_frames == 0 {
        return 1.0;
    }
    let elapsed = frame - start_frame;
    let total = u64::from(fade_frames);
    if elapsed >= total {
        return 1.0;
    }
    (elapsed.to_f64().unwrap_or(0.0) / total.to_f64().unwrap_or(1.0))
        .to_f32()
        .unwrap_or(1.0)
        .clamp(0.0, 1.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderPolarity {
    Positive,
    Negative,
}

impl RenderPolarity {
    #[must_use]
    pub fn apply(self, sample: f32) -> f32 {
        match self {
            Self::Positive => sample,
            Self::Negative => -sample,
        }
    }
}

pub fn write_frame_channels(
    left: f32,
    right: f32,
    polarity: RenderPolarity,
    destination: &mut [f32],
) {
    destination.fill(0.0);
    match destination.len() {
        0 => {}
        1 => {
            let mono = ((left + right) * 0.5).clamp(-1.0, 1.0);
            destination[0] = polarity.apply(mono);
        }
        _ => {
            destination[0] = polarity.apply(left);
            destination[1] = polarity.apply(right);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AudioRouting {
    Automatic,
    CancelOnDevice(String),
    VirtualSink(String),
    Off,
}

#[must_use]
pub fn routing_from_setting(
    sink_device_id: Option<&str>,
    is_audio_enabled: bool,
    endpoint_is_virtual: Option<bool>,
) -> AudioRouting {
    if !is_audio_enabled {
        return AudioRouting::Off;
    }
    let Some(id) = sink_device_id.filter(|id| !id.trim().is_empty()) else {
        return AudioRouting::Automatic;
    };
    match endpoint_is_virtual {
        Some(true) => AudioRouting::VirtualSink(id.to_owned()),
        Some(false) | None => AudioRouting::CancelOnDevice(id.to_owned()),
    }
}
