use num_traits::ToPrimitive;

#[derive(Debug, Clone)]
pub struct StereoResampler {
    source_rate: u32,
    target_rate: u32,
    position: f64,
    pending: Vec<f32>,
    last_frame: [f32; 2],
}

impl StereoResampler {
    #[must_use]
    pub fn new(source_rate: u32, target_rate: u32) -> Self {
        Self {
            source_rate: source_rate.max(1),
            target_rate: target_rate.max(1),
            position: 0.0,
            pending: Vec::new(),
            last_frame: [0.0, 0.0],
        }
    }

    #[must_use]
    pub fn target_rate(&self) -> u32 {
        self.target_rate
    }

    pub fn reset(&mut self, source_rate: u32, target_rate: u32) {
        self.source_rate = source_rate.max(1);
        self.target_rate = target_rate.max(1);
        self.position = 0.0;
        self.pending.clear();
        self.last_frame = [0.0, 0.0];
    }

    pub fn fill_frames<Reader>(&mut self, output: &mut [[f32; 2]], mut read_source: Reader)
    where
        Reader: FnMut(&mut [f32]),
    {
        if output.is_empty() {
            return;
        }
        if self.source_rate == self.target_rate {
            let needed_samples = output.len().saturating_mul(2);
            self.pending.resize(needed_samples, 0.0);
            read_source(&mut self.pending);
            for (dst, chunk) in output.iter_mut().zip(self.pending.as_chunks::<2>().0) {
                *dst = *chunk;
            }
            if let Some(&tail) = output.last() {
                self.last_frame = tail;
            }
            return;
        }

        let step = f64::from(self.source_rate) / f64::from(self.target_rate);
        let max_pos = self.position + step * output.len().to_f64().unwrap_or(0.0);
        let required_frames = max_pos.ceil().to_usize().unwrap_or(0).saturating_add(2);
        let current_frames = self.pending.len() / 2;
        if current_frames < required_frames {
            let missing_frames = required_frames - current_frames;
            let old_len = self.pending.len();
            self.pending.resize(old_len + missing_frames * 2, 0.0);
            read_source(&mut self.pending[old_len..]);
        }

        let total_frames = self.pending.len() / 2;
        for dst in output.iter_mut() {
            let base = self.position.floor().to_usize().unwrap_or(0);
            let frac = (self.position - self.position.floor())
                .to_f32()
                .unwrap_or(0.0);
            let f0 = frame_at(&self.pending, total_frames, base, self.last_frame);
            let f1 = frame_at(&self.pending, total_frames, base + 1, f0);
            dst[0] = (f0[0] + (f1[0] - f0[0]) * frac).clamp(-1.0, 1.0);
            dst[1] = (f0[1] + (f1[1] - f0[1]) * frac).clamp(-1.0, 1.0);
            self.position += step;
        }

        let consumed = self
            .position
            .floor()
            .to_usize()
            .unwrap_or(0)
            .min(total_frames);
        if consumed > 0 {
            self.last_frame = frame_at(&self.pending, total_frames, consumed - 1, self.last_frame);
            self.pending.drain(..consumed * 2);
            self.position -= consumed.to_f64().unwrap_or(0.0);
        }
    }
}

fn frame_at(samples: &[f32], total_frames: usize, index: usize, fallback: [f32; 2]) -> [f32; 2] {
    if index < total_frames {
        let base = index * 2;
        [samples[base], samples[base + 1]]
    } else {
        fallback
    }
}
