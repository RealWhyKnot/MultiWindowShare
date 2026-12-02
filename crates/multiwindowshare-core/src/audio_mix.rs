use crate::process_tree::ProcessId;
use crate::ring_buffer::RingBuffer;
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AudioMixError {
    #[error("prime level must be positive and no greater than the cap")]
    InvalidLevels,
}

#[derive(Debug)]
struct Source {
    id: ProcessId,
    ring: RingBuffer,
    buffer: Vec<f32>,
    is_primed: bool,
}

#[derive(Debug)]
pub struct AudioMix {
    prime_samples: usize,
    max_samples: usize,
    capacity: usize,
    sources: Vec<Source>,
}

impl AudioMix {
    pub fn new(prime_samples: usize, max_samples: usize) -> Result<Self, AudioMixError> {
        let capacity = max_samples.checked_mul(2).filter(|capacity| {
            *capacity
                <= usize::try_from(isize::MAX).expect("isize::MAX always fits in usize")
                    / size_of::<f32>()
        });
        match capacity {
            Some(capacity) if prime_samples > 0 && prime_samples <= max_samples => Ok(Self {
                prime_samples,
                max_samples,
                capacity,
                sources: Vec::new(),
            }),
            Some(_) | None => Err(AudioMixError::InvalidLevels),
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.sources.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }

    pub fn add(&mut self, id: ProcessId) {
        if self.sources.iter().any(|source| source.id == id) {
            return;
        }
        self.sources.push(Source {
            id,
            ring: RingBuffer::new(self.capacity).expect("validated audio capacity is positive"),
            buffer: Vec::new(),
            is_primed: false,
        });
    }

    pub fn remove(&mut self, id: ProcessId) {
        self.sources.retain(|source| source.id != id);
    }

    pub fn write(&mut self, id: ProcessId, samples: &[f32]) {
        let Some(source) = self.sources.iter_mut().find(|source| source.id == id) else {
            return;
        };
        source.ring.write(samples);
        if source.ring.len() > self.max_samples {
            source.ring.discard(source.ring.len() - self.prime_samples);
        }
    }

    pub fn read(&mut self, destination: &mut [f32]) {
        destination.fill(0.0);
        for source in &mut self.sources {
            source.buffer.resize(destination.len(), 0.0);
            source.buffer.fill(0.0);
            if !source.is_primed && source.ring.len() >= self.prime_samples {
                source.is_primed = true;
            }
            if source.is_primed && source.ring.read(&mut source.buffer) < destination.len() {
                source.is_primed = false;
            }
            for (sample, value) in destination.iter_mut().zip(&source.buffer) {
                *sample += value;
            }
        }
        for sample in destination {
            *sample = sample.clamp(-1.0, 1.0);
        }
    }
}
