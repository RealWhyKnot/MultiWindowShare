use super::{sink, tone::Sine};
use crate::{
    AppError,
    audio::{capture::Capture, endpoints, output::Output},
    video::Apartment,
};
use multiwindowshare_core::process_tree::ProcessId;
use num_traits::ToPrimitive;
use std::{
    io::{self, Write},
    process::ExitCode,
    time::{Duration, Instant},
};
use windows::{
    Win32::{Media::Audio::*, System::Com::CLSCTX_ALL},
    core::{GUID, Interface, Result},
};

struct Session {
    volume: ISimpleAudioVolume,
    was_muted: bool,
}
impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: only this example process's own session is restored to the state read before the experiment.
        unsafe {
            if let Err(error) = self.volume.SetMute(self.was_muted, &GUID::zeroed()) {
                tracing::debug!(%error, "Could not restore spike session mute");
            }
        }
    }
}
fn sessions(id: &str) -> Result<Vec<Session>> {
    // SAFETY: all sessions are queried on the saved endpoint; only interfaces belonging to this example process are retained.
    unsafe {
        let manager: IAudioSessionManager2 = endpoints::device(id)?.Activate(CLSCTX_ALL, None)?;
        let enumerator = manager.GetSessionEnumerator()?;
        let mut result = Vec::new();
        for index in 0..enumerator.GetCount()? {
            let control = enumerator.GetSession(index)?;
            let details: IAudioSessionControl2 = control.cast()?;
            if details.GetProcessId()? == std::process::id() {
                let volume: ISimpleAudioVolume = control.cast()?;
                let was_muted = volume.GetMute()?.as_bool();
                result.push(Session { volume, was_muted });
            }
        }
        Ok(result)
    }
}
pub fn run() -> std::result::Result<ExitCode, AppError> {
    let Some(sink) = sink()? else {
        return Ok(ExitCode::SUCCESS);
    };
    let _apartment = Apartment::new()?;
    let mut output = Output::with_latency(&sink.id, Duration::from_millis(100))?;
    let mut sine = Sine::new();
    let mut output_text = io::stdout().lock();
    writeln!(
        output_text,
        "P0 endpoint spike -- pid {}",
        std::process::id()
    )?;
    writeln!(
        output_text,
        "Rendering a 440 Hz tone and capturing this process via WASAPI process-loopback."
    )?;
    writeln!(
        output_text,
        "Toggling this process's own session mute every 3 s; measuring captured RMS.\n"
    )?;
    let mut capture = match Capture::new(ProcessId(std::process::id())) {
        Ok(capture) => capture,
        Err(error) => {
            writeln!(output_text, "Process-loopback activation failed: {error}")?;
            writeln!(
                output_text,
                "Cannot run the no-install test on this machine."
            )?;
            return Ok(ExitCode::from(2));
        }
    };
    let deadline = Instant::now() + Duration::from_secs(3);
    let sessions = loop {
        let sessions = sessions(&sink.id)?;
        if !sessions.is_empty() || Instant::now() >= deadline {
            break sessions;
        }
        output.write(|samples| sine.fill(samples))?;
        output.wait(Duration::from_millis(20))?;
    };
    if sessions.is_empty() {
        writeln!(
            output_text,
            "warning: could not find this process's audio session; mute toggling may be a no-op.\n"
        )?;
    }
    let deadline = Instant::now() + Duration::from_millis(500);
    while Instant::now() < deadline {
        output.write(|samples| sine.fill(samples))?;
        capture.drain(|_| {})?;
        output.wait(Duration::from_millis(20))?;
    }
    let mut audible_sum = 0.0;
    let mut muted_sum = 0.0;
    writeln!(output_text, "  t(s)  state    capturedRMS")?;
    for step in 0..24 {
        let is_muted = step / 4 % 2 == 0;
        if step % 4 == 0 {
            for session in &sessions {
                // SAFETY: these interfaces refer only to this explicitly launched example's own session, with original mute restored by Drop.
                unsafe {
                    session.volume.SetMute(is_muted, &GUID::zeroed())?;
                }
            }
        }
        let deadline = Instant::now() + Duration::from_millis(750);
        let mut squares = 0.0;
        let mut count = 0_u64;
        while Instant::now() < deadline {
            output.write(|samples| sine.fill(samples))?;
            capture.drain(|samples| {
                for sample in samples {
                    squares += f64::from(*sample).powi(2);
                    count += 1;
                }
            })?;
            capture.wait(Duration::from_millis(10))?;
        }
        let rms = (squares / count.max(1).to_f64().expect("sample count fits f64")).sqrt();
        writeln!(
            output_text,
            "  {:4.1}  {}  {rms:.5}",
            f64::from(step) * 0.75,
            if is_muted { "MUTED  " } else { "audible" }
        )?;
        if is_muted {
            muted_sum += rms;
        } else {
            audible_sum += rms;
        }
    }
    drop(sessions);
    drop(output);
    let audible = audible_sum / 12.0;
    let muted = muted_sum / 12.0;
    writeln!(
        output_text,
        "\naverage captured RMS while audible: {audible:.5}"
    )?;
    writeln!(
        output_text,
        "average captured RMS while muted:   {muted:.5}\n"
    )?;
    if audible < 1e-4 {
        writeln!(
            output_text,
            "INCONCLUSIVE: no signal captured even while audible. Confirm the tone plays and the loopback targets this pid."
        )?;
    } else {
        let ratio = muted / audible;
        if ratio > 0.5 {
            writeln!(
                output_text,
                "RESULT: capture SURVIVES session mute (muted/audible = {:.0}%). The no-install silence path is viable.",
                ratio * 100.0
            )?;
        } else {
            writeln!(
                output_text,
                "RESULT: capture DIES on session mute (muted/audible = {:.0}%). The no-install path can't silence locally; fall back to VB-CABLE.",
                ratio * 100.0
            )?;
        }
        writeln!(
            output_text,
            "\nManual half (Discord): with a second account, share THIS window with sound while a row reads MUTED,"
        )?;
        writeln!(
            output_text,
            "and confirm the viewer hears the tone while your own speakers are silent."
        )?;
    }
    Ok(ExitCode::SUCCESS)
}
