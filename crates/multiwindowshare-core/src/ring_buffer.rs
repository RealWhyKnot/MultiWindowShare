use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RingBufferError {
    #[error("capacity must be positive")]
    InvalidCapacity,
    #[error("capacity is too large")]
    CapacityOverflow,
}

#[derive(Debug)]
pub struct RingBuffer {
    samples: Vec<f32>,
    read_at: usize,
    count: usize,
}

impl RingBuffer {
    pub fn new(capacity: usize) -> Result<Self, RingBufferError> {
        if capacity == 0 {
            return Err(RingBufferError::InvalidCapacity);
        }
        if capacity > isize::MAX.cast_unsigned() / size_of::<f32>() {
            return Err(RingBufferError::CapacityOverflow);
        }
        Ok(Self {
            samples: vec![0.0; capacity],
            read_at: 0,
            count: 0,
        })
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.count
    }

    #[must_use]
    pub fn capacity(&self) -> usize {
        self.samples.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn write(&mut self, samples: &[f32]) {
        for &sample in samples {
            let write_at = (self.read_at + self.count) % self.samples.len();
            self.samples[write_at] = sample;
            if self.count == self.samples.len() {
                self.read_at = (self.read_at + 1) % self.samples.len();
            } else {
                self.count += 1;
            }
        }
    }

    pub fn read(&mut self, destination: &mut [f32]) -> usize {
        let count = destination.len().min(self.count);
        for (offset, sample) in destination[..count].iter_mut().enumerate() {
            *sample = self.samples[(self.read_at + offset) % self.samples.len()];
        }
        self.discard(count);
        count
    }

    pub fn discard(&mut self, count: usize) {
        let count = count.min(self.count);
        self.read_at = (self.read_at + count) % self.samples.len();
        self.count -= count;
    }
}
