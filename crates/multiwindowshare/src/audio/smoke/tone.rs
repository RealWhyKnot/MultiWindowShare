use super::super::{SAMPLE_RATE, output::Output};
use crate::{
    AppError,
    video::{Apartment, OutputWindow, pump},
};
use multiwindowshare_core::grid_layout::SourceSize;
use num_traits::ToPrimitive;
use std::{
    io::{self, Write},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

pub(super) struct Sine {
    phase: f64,
}
impl Sine {
    pub(super) fn new() -> Self {
        Self { phase: 0.0 }
    }
    pub(super) fn fill(&mut self, samples: &mut [f32]) {
        let step = std::f64::consts::TAU * 440.0 / f64::from(SAMPLE_RATE);
        for frame in samples.as_chunks_mut::<2>().0 {
            let value = (self.phase.sin() * 0.25)
                .to_f32()
                .expect("bounded sine fits f32");
            frame.fill(value);
            self.phase = (self.phase + step) % std::f64::consts::TAU;
        }
    }
}

pub(super) fn play(id: &str) -> Result<(), AppError> {
    let _apartment = Apartment::new()?;
    let mut output = Some(Output::with_latency(id, Duration::from_millis(50))?);
    let mut sine = Sine::new();
    let window = OutputWindow::new(SourceSize::new(320, 180))?;
    window.window().set_text("MultiWindowShare smoke tone")?;
    writeln!(io::stdout().lock(), "{}", window.window().value())?;
    io::stdout().lock().flush()?;
    let (stop, stopped) = mpsc::channel();
    thread::spawn(move || {
        let mut command = String::new();
        match io::stdin().read_line(&mut command) {
            Ok(_) if command.trim() == "stop" => {
                let _ = stop.send(());
            }
            Ok(_) => {}
            Err(error) => tracing::debug!(%error, "Could not read tone stop signal"),
        }
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut retry_at = Instant::now();
    while Instant::now() < deadline && stopped.try_recv().is_err() && !window.is_closed() {
        if let Some(stream) = &mut output {
            if let Err(error) = stream
                .write(|samples| sine.fill(samples))
                .and_then(|_| stream.wait(Duration::from_millis(20)))
            {
                tracing::debug!(%error, "Tone output stopped");
                output = None;
                retry_at = Instant::now() + Duration::from_secs(2);
            }
        } else if Instant::now() >= retry_at {
            match Output::with_latency(id, Duration::from_millis(50)) {
                Ok(stream) => output = Some(stream),
                Err(error) => tracing::debug!(%error, "Could not reopen tone output"),
            }
            retry_at = Instant::now() + Duration::from_secs(2);
        }
        pump();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tone_is_stereo_and_preserves_phase_across_packets() {
        let mut continuous = Sine::new();
        let mut split = Sine::new();
        let mut whole = [0.0; 960];
        let mut packets = [0.0; 960];
        continuous.fill(&mut whole);
        for packet in packets.chunks_mut(96) {
            split.fill(packet);
        }
        assert_eq!(whole, packets);
        assert!(
            whole
                .as_chunks::<2>()
                .0
                .iter()
                .all(|frame| frame[0] == frame[1] && frame[0].abs() <= 0.25)
        );
        assert!(whole.iter().any(|sample| sample.abs() > 0.249));
    }
}
