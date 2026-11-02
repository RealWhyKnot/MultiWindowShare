use super::{MEASURE, MINIMUM_FPS, SETTLE, number, require};
use crate::{
    AppError,
    native::{WindowId, enumeration::CaptureTarget},
    ui::{ShareBackend, ShareEvent},
    video::{Capture, Device, VideoShare, share::pump},
};
use multiwindowshare_core::{discord_picker, grid_layout::SourceSize};
use num_traits::ToPrimitive;
use std::{
    io::{self, Write},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{LPARAM, RECT, WPARAM},
    Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
    UI::WindowsAndMessaging::*,
};

pub(super) fn check(targets: &[CaptureTarget]) -> Result<(), AppError> {
    let mut output = VideoShare::default();
    require(
        output
            .start(targets, SourceSize::new(1920, 1080))?
            .is_empty(),
        "output source did not open",
    )?;
    wait(&mut output, SETTLE)?;
    let window = output
        .window()
        .ok_or(AppError::Smoke("output window did not open"))?;
    let canvas = output.canvas();
    let mut rectangle = RECT::default();
    let mut cloaked: u32 = 0;
    // SAFETY: only our synthetic output HWND is queried; no display settings or input state are changed.
    let (desktop_right, is_listable, is_background) = unsafe {
        GetWindowRect(window.handle(), &mut rectangle)?;
        DwmGetWindowAttribute(
            window.handle(),
            DWMWA_CLOAKED,
            std::ptr::from_mut(&mut cloaked).cast(),
            4,
        )?;
        let style = GetWindowLongPtrW(window.handle(), GWL_EXSTYLE);
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN) + GetSystemMetrics(SM_CXVIRTUALSCREEN),
            IsWindowVisible(window.handle()).as_bool()
                && !IsIconic(window.handle()).as_bool()
                && cloaked == 0
                && discord_picker::lists_window(style.cast_unsigned().to_u32().unwrap_or_default())
                && GetWindow(window.handle(), GW_OWNER).is_err(),
            GetForegroundWindow() != window.handle(),
        )
    };
    require(rectangle.left > desktop_right, "output overlaps a monitor")?;
    writeln!(io::stdout().lock(), "output window is off every monitor")?;
    let client = window.client_rect()?;
    require(
        SourceSize::new(client.right, client.bottom) == canvas
            && output.snapshot()?.canvas == canvas,
        "output dimensions differ from canvas",
    )?;
    writeln!(io::stdout().lock(), "output window matches the canvas")?;
    require(is_listable, "output fails screen-share picker filters")?;
    writeln!(
        io::stdout().lock(),
        "output window passes the screen-share picker filters"
    )?;
    require(is_background, "output took focus")?;
    writeln!(
        io::stdout().lock(),
        "output window opened without taking focus"
    )?;
    external(&mut output, window)?;
    let generation = output.snapshot()?.generation;
    output.request_rebuild()?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while output.snapshot()?.generation == generation && Instant::now() < deadline {
        wait(&mut output, Duration::from_millis(20))?;
    }
    require(
        output.snapshot()?.generation > generation
            && output.snapshot()?.sources.len() == targets.len(),
        "compositor rebuild failed",
    )?;
    writeln!(
        io::stdout().lock(),
        "compositor rebuilt with {} sources",
        targets.len()
    )?;
    external(&mut output, window)?;
    // SAFETY: these semantic messages target only our off-screen output and simulate minimize/display notifications without input or device changes.
    unsafe {
        SendMessageW(
            window.handle(),
            WM_SYSCOMMAND,
            Some(WPARAM(usize::try_from(SC_MINIMIZE).unwrap_or_default())),
            None,
        );
        SendMessageW(
            window.handle(),
            WM_DISPLAYCHANGE,
            Some(WPARAM(32)),
            Some(LPARAM(0)),
        );
    }
    wait(&mut output, Duration::from_millis(200))?;
    // SAFETY: this only checks the state of our still-owned output HWND.
    let is_minimized = unsafe { IsIconic(window.handle()).as_bool() };
    require(!is_minimized, "output minimized")?;
    writeln!(io::stdout().lock(), "output window refuses to minimize")?;
    output.stop();
    // SAFETY: checking the previously owned handle does not dereference application memory.
    let is_open = unsafe { IsWindow(Some(window.handle())).as_bool() };
    require(!is_open, "output did not close")?;
    writeln!(io::stdout().lock(), "output window open/close ok")?;
    Ok(())
}

fn external(output: &mut VideoShare, window: WindowId) -> Result<(), AppError> {
    let device = Device::new()?;
    let mut capture = Capture::new(
        CaptureTarget {
            window,
            title: crate::video::TITLE.to_owned(),
        },
        &device,
    )?;
    let deadline = Instant::now() + SETTLE;
    while Instant::now() < deadline {
        capture.poll(&device)?;
        wait(output, Duration::from_millis(5))?;
    }
    let before = capture.status().frames_arrived;
    let started = Instant::now();
    while started.elapsed() < MEASURE {
        capture.poll(&device)?;
        wait(output, Duration::from_millis(5))?;
    }
    let status = capture.status();
    let fps = (status.frames_arrived - before)
        .to_f64()
        .unwrap_or_default()
        / started.elapsed().as_secs_f64();
    let is_ok = fps >= MINIMUM_FPS && status.size == output.canvas();
    writeln!(
        io::stdout().lock(),
        "{}: {} fps at {}x{}",
        if is_ok {
            "external capture ok"
        } else {
            "external capture failed"
        },
        number(fps),
        status.size.width,
        status.size.height
    )?;
    require(is_ok, "external capture frame rate or dimensions differ")
}

fn wait(output: &mut VideoShare, duration: Duration) -> Result<(), AppError> {
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        while let Some(event) = output.poll() {
            if matches!(event, ShareEvent::Closed(_)) {
                return Err(AppError::Smoke("output closed during smoke"));
            }
        }
        pump();
    }
    Ok(())
}
