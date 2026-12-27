use super::{check_mix, require};
use crate::{AppError, audio::AudioShare, native::enumeration::CaptureTarget, video::pump};
use std::{
    io::{self, Write},
    time::{Duration, Instant},
};

pub(super) fn check(id: &str, target: &CaptureTarget) -> Result<(), AppError> {
    let (mut audio, faults) = AudioShare::smoke(id)?;
    check_mix(&mut audio, target, "audio before simulated fault")?;
    let generation = audio.status()?.generation;
    faults.send(()).map_err(|error| {
        tracing::debug!(%error, "Could not inject audio fault");
        AppError::AudioSmoke("render fault was not sent")
    })?;
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let status = audio.status()?;
        if let Some(reason) = status.fault {
            require(
                reason == "the device was removed, disabled or reconfigured",
                "render fault status did not report device invalidation",
            )?;
            writeln!(
                io::stdout().lock(),
                "audio simulated fault observed: {reason}"
            )?;
            break;
        }
        require(
            Instant::now() < deadline,
            "render fault did not appear in status",
        )?;
        pump();
    }
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let status = audio.status()?;
        if status.generation > generation && status.fault.is_none() {
            writeln!(
                io::stdout().lock(),
                "audio recovery generation ok: {generation} -> {}",
                status.generation
            )?;
            break;
        }
        require(
            Instant::now() < deadline,
            "saved sink did not recover after simulated fault",
        )?;
        pump();
    }
    check_mix(&mut audio, target, "audio simulated recovery")
}
