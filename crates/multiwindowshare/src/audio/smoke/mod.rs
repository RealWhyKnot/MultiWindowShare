mod child;
mod exclusive;
mod recovery;
pub mod spike;
mod tone;
mod zero_sink;

use super::{AudioShare, processes, render_endpoints, saved_sink};
use crate::{
    AppError,
    native::enumeration::CaptureTarget,
    ui::Endpoint,
    video::{Apartment, OutputWindow, pump},
};
use multiwindowshare_core::{grid_layout::SourceSize, process_tree::ProcessId};
use std::{
    io::{self, Write},
    time::{Duration, Instant},
};

const SKIPPED: &str =
    "audio skipped: no audio sink saved in settings, and the test tone must not reach speakers";

pub fn list_devices() -> Result<(), AppError> {
    for endpoint in render_endpoints()? {
        writeln!(
            io::stdout().lock(),
            "{}  {}",
            if endpoint.is_virtual {
                "virtual"
            } else {
                "speaker"
            },
            endpoint.name
        )?;
    }
    Ok(())
}
fn sink() -> Result<Option<Endpoint>, AppError> {
    let original = crate::settings::SettingsStore::user()?;
    let saved = match saved_sink(&original) {
        Ok(sink) => sink,
        Err(error) => {
            tracing::debug!(%error, "Could not resolve saved audio sink");
            None
        }
    };
    if saved.is_none() {
        writeln!(io::stdout().lock(), "{SKIPPED}")?;
    }
    Ok(saved)
}
pub fn play_tone(requested: &str) -> Result<(), AppError> {
    let Some(sink) = sink()? else {
        return Ok(());
    };
    if sink.id != requested {
        writeln!(
            io::stdout().lock(),
            "audio skipped: the requested device is not the saved audio sink"
        )?;
        return Ok(());
    }
    tone::play(&sink.id)
}
pub fn run() -> Result<(), AppError> {
    let Some(sink) = sink()? else {
        return Ok(());
    };
    let _apartment = Apartment::new()?;
    exclusive::check(&sink)?;
    let own = OutputWindow::new(SourceSize::new(320, 180))?;
    let child = child::ToneChild::start(&sink.id)?;
    let target = CaptureTarget {
        window: child.window,
        title: "MultiWindowShare smoke tone".to_owned(),
    };
    let tree = processes::snapshot();
    require(
        tree.is_ancestor(ProcessId(std::process::id()), child.process())
            && !tree.is_ancestor(child.process(), ProcessId(std::process::id())),
        "process tree lost the tone process's parent",
    )?;
    writeln!(
        io::stdout().lock(),
        "process tree ok: the tone process is a child of this one"
    )?;
    let mut audio = AudioShare::new(&sink.id)?;
    let refused = audio.follow(&[CaptureTarget {
        window: own.window(),
        title: "MultiWindowShare smoke source".to_owned(),
    }])?;
    require(
        refused.contains_key(&own.window()) && audio.status()?.source_count == 0,
        "echo guard captured this process's own sound",
    )?;
    writeln!(
        io::stdout().lock(),
        "echo guard ok: refused sound from this process's own window"
    )?;
    check_mix(&mut audio, &target, "audio mix")?;
    audio.follow(&[])?;
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let status = audio.status()?;
        if status.peak < 0.001 && status.source_count == 0 {
            break;
        }
        require(
            Instant::now() < deadline,
            "audio source removal left samples in the mix",
        )?;
        pump();
    }
    writeln!(io::stdout().lock(), "audio source removal ok")?;
    drop(audio);
    let mut audio = AudioShare::new(&sink.id)?;
    check_mix(&mut audio, &target, "audio restart")?;
    drop(audio);
    recovery::check(&sink.id, &target)?;
    zero_sink::check(&sink.id, &target)?;
    Ok(())
}
fn check_mix(audio: &mut AudioShare, source: &CaptureTarget, name: &str) -> Result<(), AppError> {
    let started = Instant::now();
    let problems = audio.follow(std::slice::from_ref(source))?;
    let follow_ms = started.elapsed().as_millis();
    for problem in problems.values() {
        writeln!(io::stdout().lock(), "  {problem}")?;
    }
    require(problems.is_empty(), "sound capture failed")?;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let status = audio.status()?;
        if status.source_count == 1 && (status.peak - 0.25).abs() < 0.02 {
            writeln!(
                io::stdout().lock(),
                "{name} ok: peak {:.3} from a 0.25 tone in another process's window, played into {}, capture started in {follow_ms} ms",
                status.peak,
                status.device_name
            )?;
            return Ok(());
        }
        require(
            Instant::now() < deadline,
            "audio peak did not match the test tone",
        )?;
        pump();
    }
}
fn require(is_ok: bool, description: &'static str) -> Result<(), AppError> {
    if is_ok {
        Ok(())
    } else {
        Err(AppError::AudioSmoke(description))
    }
}
