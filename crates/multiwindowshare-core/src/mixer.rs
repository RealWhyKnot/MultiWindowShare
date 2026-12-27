use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum MixError {
    #[error("one gain per source is required")]
    GainCountMismatch,
    #[error("each source must cover the output buffer")]
    SourceTooShort,
}

pub fn mix_into(
    destination: &mut [f32],
    sources: &[&[f32]],
    gains: &[f32],
) -> Result<(), MixError> {
    if sources.len() != gains.len() {
        return Err(MixError::GainCountMismatch);
    }
    if sources
        .iter()
        .any(|source| source.len() < destination.len())
    {
        return Err(MixError::SourceTooShort);
    }
    for (index, sample) in destination.iter_mut().enumerate() {
        let mut sum = 0.0;
        for (source, gain) in sources.iter().zip(gains) {
            sum += source[index] * gain;
        }
        *sample = sum.clamp(-1.0, 1.0);
    }
    Ok(())
}
