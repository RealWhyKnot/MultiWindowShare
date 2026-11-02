mod output;
mod sources;

use super::{Apartment, Compositor, OutputWindow, share::pump};
use crate::AppError;
use multiwindowshare_core::grid_layout::{self, SourceSize};
use num_traits::ToPrimitive;
use std::{
    io::{self, Write},
    time::{Duration, Instant},
};

const MINIMUM_FPS: f64 = 30.0;
const MEASURE: Duration = Duration::from_secs(2);
const SETTLE: Duration = Duration::from_millis(700);

pub(crate) fn run() -> Result<(), AppError> {
    let _apartment = Apartment::new()?;
    let mut sources = sources::Sources::new()?;
    let targets = sources.targets();
    let output = OutputWindow::new(SourceSize::new(1920, 1080))?;
    let mut compositor = Compositor::new(output.window(), SourceSize::new(1920, 1080))?;
    for target in &targets[..3] {
        compositor.add_source(target.clone())?;
        writeln!(io::stdout().lock(), "source: {}", target.title)?;
    }
    for _ in 0..120 {
        render(&mut compositor)?;
    }
    let size = compositor.canvas();
    writeln!(
        io::stdout().lock(),
        "presented 120 frames at {}x{}",
        size.width,
        size.height
    )?;
    let statuses = compositor.statuses();
    let live = statuses
        .iter()
        .filter(|status| status.has_frame && status.frames_arrived > 0)
        .count();
    for status in &statuses {
        writeln!(
            io::stdout().lock(),
            "  {}x{}  arrived={}  {}",
            status.size.width,
            status.size.height,
            status.frames_arrived,
            status.title
        )?;
    }
    writeln!(io::stdout().lock(), "all {live} sources delivered frames")?;
    require(live == 3, "not every synthetic source delivered frames")?;
    let colors = compositor.tile_colors()?;
    require(
        colors.len() == 3
            && colors
                .iter()
                .zip(&sources::COLORS)
                .all(|(actual, expected)| {
                    (0..3).all(|channel| {
                        (f32::from(actual[channel]) - expected[channel] * 255.0).abs() <= 3.0
                    })
                }),
        "composited tile colors differ",
    )?;
    writeln!(io::stdout().lock(), "composited tile colors ok")?;
    compositor.add_source(targets[3].clone())?;
    for _ in 0..30 {
        render(&mut compositor)?;
    }
    require(compositor.statuses().len() == 4, "runtime add failed")?;
    compositor.remove_source(targets[3].window);
    for _ in 0..30 {
        render(&mut compositor)?;
    }
    require(compositor.statuses().len() == 3, "runtime remove failed")?;
    writeln!(io::stdout().lock(), "runtime add/remove ok")?;
    check_fit(&mut compositor, SourceSize::new(1920, 1080))?;
    compositor.set_stream_box(SourceSize::new(1280, 720));
    check_fit(&mut compositor, SourceSize::new(1280, 720))?;
    for target in &targets[1..3] {
        compositor.remove_source(target.window);
    }
    render_for(&mut compositor, SETTLE)?;
    let before = compositor.statuses()[0].frames_arrived;
    let presented = sources.presents();
    let measured = Instant::now();
    render_for(&mut compositor, MEASURE)?;
    let elapsed = measured.elapsed().as_secs_f64();
    let fps = (compositor.statuses()[0].frames_arrived - before)
        .to_f64()
        .unwrap_or_default()
        / elapsed;
    let source_fps = (sources.presents() - presented)
        .to_f64()
        .unwrap_or_default()
        / elapsed;
    writeln!(
        io::stdout().lock(),
        "{}: {} fps from a {} fps window",
        if fps >= MINIMUM_FPS {
            "source frame rate ok"
        } else {
            "source frame rate too low"
        },
        number(fps),
        number(source_fps)
    )?;
    require(fps >= MINIMUM_FPS, "source frame rate below 30 fps")?;
    sources.resize(0, SourceSize::new(800, 450))?;
    let deadline = Instant::now() + MEASURE;
    while compositor.statuses()[0].size != SourceSize::new(800, 450) && Instant::now() < deadline {
        render(&mut compositor)?;
    }
    let before = compositor.statuses()[0].frames_arrived;
    render_for(&mut compositor, SETTLE)?;
    require(
        compositor.statuses()[0].size == SourceSize::new(800, 450)
            && compositor.statuses()[0].frames_arrived > before,
        "capture did not follow source resize",
    )?;
    writeln!(
        io::stdout().lock(),
        "source resize ok: capture follows 640x360 -> 800x450 and keeps delivering"
    )?;
    compositor.add_source(targets[3].clone())?;
    render_for(&mut compositor, SETTLE)?;
    sources.close(3)?;
    let deadline = Instant::now() + MEASURE;
    while compositor
        .statuses()
        .iter()
        .any(|status| status.window == targets[3].window)
        && Instant::now() < deadline
    {
        render(&mut compositor)?;
    }
    require(
        compositor.statuses().len() == 1,
        "closed source stayed in the compositor",
    )?;
    writeln!(io::stdout().lock(), "source close ok")?;
    drop(compositor);
    drop(output);
    let mut scratch = None;
    let previews = targets[..3]
        .iter()
        .filter(|target| crate::preview::snapshot(target.window, &mut scratch).is_some())
        .count();
    require(previews > 0, "preview thumbs failed for every window")?;
    writeln!(
        io::stdout().lock(),
        "preview thumbs ok for {previews} of 3 windows"
    )?;
    output::check(&targets[..3])?;
    sources.finish()?;
    Ok(())
}

fn check_fit(compositor: &mut Compositor, size: SourceSize) -> Result<(), AppError> {
    let deadline = Instant::now() + SETTLE * 4;
    loop {
        render(compositor)?;
        let sizes: Vec<_> = compositor
            .statuses()
            .iter()
            .map(|status| status.size)
            .collect();
        let fit = grid_layout::fit(&sizes, size.width, size.height);
        if compositor.canvas() == SourceSize::new(fit.width, fit.height) {
            writeln!(
                io::stdout().lock(),
                "canvas fits the {}x{} box at {}x{}",
                size.width,
                size.height,
                fit.width,
                fit.height
            )?;
            return Ok(());
        }
        require(Instant::now() < deadline, "canvas fit did not settle")?;
    }
}

fn render(compositor: &mut Compositor) -> Result<(), AppError> {
    compositor.wait_for_frame(Duration::from_millis(100));
    compositor.render()?;
    pump();
    Ok(())
}
fn render_for(compositor: &mut Compositor, duration: Duration) -> Result<(), AppError> {
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        render(compositor)?;
    }
    Ok(())
}
fn require(is_ok: bool, description: &'static str) -> Result<(), AppError> {
    if is_ok {
        Ok(())
    } else {
        Err(AppError::Smoke(description))
    }
}
fn number(value: f64) -> String {
    format!("{value:.1}").trim_end_matches(".0").to_owned()
}
