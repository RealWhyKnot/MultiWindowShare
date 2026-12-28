#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HdrDisplayMeta {
    pub is_hdr: bool,
    pub max_luminance_nits: f32,
    pub sdr_white_nits: f32,
}

impl Default for HdrDisplayMeta {
    fn default() -> Self {
        Self {
            is_hdr: false,
            max_luminance_nits: 1000.0,
            sdr_white_nits: 200.0,
        }
    }
}

impl HdrDisplayMeta {
    #[must_use]
    pub fn hdr(max_luminance_nits: f32, sdr_white_nits: f32) -> Self {
        let clamped_sdr = if sdr_white_nits.is_finite() {
            sdr_white_nits.clamp(80.0, 480.0)
        } else {
            200.0
        };
        let clamped_max = if max_luminance_nits.is_finite() && max_luminance_nits > clamped_sdr {
            max_luminance_nits.clamp(clamped_sdr, 10_000.0)
        } else {
            1000.0_f32.max(clamped_sdr * 2.0)
        };
        Self {
            is_hdr: true,
            max_luminance_nits: clamped_max,
            sdr_white_nits: clamped_sdr,
        }
    }

    #[must_use]
    pub fn sdr_white_scale(self) -> f32 {
        80.0 / self.sdr_white_nits.clamp(80.0, 480.0)
    }

    #[must_use]
    pub fn peak_ratio(self) -> f32 {
        (self.max_luminance_nits / self.sdr_white_nits.clamp(80.0, 480.0)).clamp(1.25, 50.0)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ToneMapTracker {
    smoothed_peak: f32,
    tau_seconds: f32,
}

impl ToneMapTracker {
    #[must_use]
    pub fn new(initial_peak_ratio: f32) -> Self {
        Self {
            smoothed_peak: initial_peak_ratio.clamp(1.25, 50.0),
            tau_seconds: 1.5,
        }
    }

    pub fn update(&mut self, target_peak_ratio: f32, dt_seconds: f32) -> f32 {
        let clamped_target = if target_peak_ratio.is_finite() {
            target_peak_ratio.clamp(1.25, 50.0)
        } else {
            self.smoothed_peak
        };
        let dt = if dt_seconds.is_finite() && dt_seconds > 0.0 {
            dt_seconds.min(5.0)
        } else {
            0.0
        };
        let alpha = dt / (self.tau_seconds + dt);
        self.smoothed_peak += (clamped_target - self.smoothed_peak) * alpha;
        self.smoothed_peak
    }

    #[must_use]
    pub fn current_peak_ratio(self) -> f32 {
        self.smoothed_peak
    }
}

#[must_use]
pub fn linear_to_srgb_channel(linear: f32) -> f32 {
    let clamped = if linear.is_finite() {
        linear.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if clamped <= 0.003_130_8 {
        clamped * 12.92
    } else {
        1.055 * clamped.powf(1.0 / 2.4) - 0.055
    }
}

#[must_use]
pub fn tonemap_scrgb_to_srgb(rgb: [f32; 3], sdr_white_scale: f32, peak_ratio: f32) -> [f32; 3] {
    let scale = if sdr_white_scale.is_finite() && sdr_white_scale > 0.0 {
        sdr_white_scale
    } else {
        1.0
    };
    let peak = if peak_ratio.is_finite() {
        peak_ratio.clamp(1.25, 50.0)
    } else {
        5.0
    };
    let lin = [
        if rgb[0].is_finite() {
            (rgb[0] * scale).max(0.0)
        } else {
            0.0
        },
        if rgb[1].is_finite() {
            (rgb[1] * scale).max(0.0)
        } else {
            0.0
        },
        if rgb[2].is_finite() {
            (rgb[2] * scale).max(0.0)
        } else {
            0.0
        },
    ];
    let luma = 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2];
    if luma <= 1.0e-6 {
        return [0.0, 0.0, 0.0];
    }
    let mapped_luma = (luma * (1.0 + luma / (peak * peak))) / (1.0 + luma);
    let gain = mapped_luma / luma;
    [
        linear_to_srgb_channel(lin[0] * gain),
        linear_to_srgb_channel(lin[1] * gain),
        linear_to_srgb_channel(lin[2] * gain),
    ]
}
