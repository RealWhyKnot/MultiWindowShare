use super::{Feedback, LOGO, SUPPORT_URL, Studio, catalog::Catalog, session::Session};
use crate::{
    AppError, VERSION,
    settings::{Settings, SettingsStore},
    updater::{Application, Config, Launch, Updater},
};
use pageframe::{Page, Ui, render::VelloWindowRenderer};
use pageframe_shell::{
    PageframeApplication, PageframeShellProxy, WindowConfig, create_default_event_loop,
};
use std::{
    io,
    sync::mpsc::{self, SyncSender, TryRecvError},
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow},
    icon::RgbaIcon,
    window::{Theme, WindowAttributes, WindowId},
};

pub fn run() -> Result<(), AppError> {
    let store = SettingsStore::application()?;
    let settings = store.load();
    let data = store
        .path()
        .parent()
        .expect("settings path has a parent directory");
    let updater = Updater::new(Config::for_process(data, VERSION)?);
    let mut page = Studio::page(settings.clone(), updater, 1100, 720)
        .map_err(|error| io::Error::other(error.to_string()))?;
    page.update(Studio::startup);
    let event_loop = create_default_event_loop();
    let (proxy, queue) = PageframeShellProxy::new(event_loop.create_proxy());
    let (launch, receiver) = mpsc::sync_channel(1);
    let desktop = Desktop {
        shell: PageframeApplication::new(proxy, queue),
        page: Some(page),
        runtime: Runtime {
            catalog: Catalog::new()?,
            store,
            saved: settings,
            session: None,
            rescan: Instant::now(),
        },
        launch,
        next: Instant::now(),
    };
    event_loop
        .run_app(Box::new(desktop))
        .map_err(io::Error::other)?;
    if let Ok(launch) = receiver.try_recv() {
        launch.start()?;
    }
    Ok(())
}

struct Desktop {
    shell: PageframeApplication<VelloWindowRenderer>,
    page: Option<Page<Studio>>,
    runtime: Runtime,
    launch: SyncSender<Launch>,
    next: Instant,
}

struct Runtime {
    catalog: Catalog,
    session: Option<Session>,
    store: SettingsStore,
    saved: Settings,
    rescan: Instant,
}

impl Runtime {
    fn save(&mut self, settings: &Settings) {
        if &self.saved == settings {
            return;
        }
        match self.store.save(settings) {
            Ok(()) => self.saved = settings.clone(),
            Err(error) => tracing::warn!(%error,"Could not save preferences"),
        }
    }

    fn poll(&mut self, studio: &mut Studio, ui: &mut Ui<'_>) {
        if studio.settings.sink_device_id.is_some()
            && studio.device().is_none()
            && Instant::now() >= self.rescan
        {
            self.rescan = Instant::now() + Duration::from_secs(1);
            studio.scan_devices = true;
        }
        self.catalog.tick(studio, ui);
        if studio.take_support() {
            open_support();
        }
        while let Some(session) = &self.session {
            let event = match session.events.try_recv() {
                Ok(event) => event,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    Feedback::Stopped(Some("Sharing stopped unexpectedly.".to_owned()))
                }
            };
            if matches!(event, Feedback::Stopped(_)) {
                self.session = None;
            }
            studio.feedback(ui, event);
        }
        if std::mem::take(&mut studio.changed) {
            let request = studio.request();
            if let Some(session) = &mut self.session {
                session.update(request);
            } else if let Some(request) = request {
                match Session::start(request) {
                    Ok(session) => self.session = Some(session),
                    Err(error) => studio.feedback(
                        ui,
                        Feedback::Stopped(Some(format!("Couldn't start sharing. {error}"))),
                    ),
                }
            } else if studio.phase == super::Phase::Stopping {
                studio.feedback(ui, Feedback::Stopped(None));
            }
        }
        studio.poll_updates(ui);
        self.save(&studio.settings);
    }
}

impl ApplicationHandler for Desktop {
    fn can_create_surfaces(&mut self, events: &dyn ActiveEventLoop) {
        if let Some(page) = self.page.take() {
            let attributes = attributes(events, page.state().settings());
            self.shell.add_window(WindowConfig::with_attributes(
                Box::new(page),
                VelloWindowRenderer::new(),
                attributes,
            ));
        }
        self.shell.can_create_surfaces(events);
    }

    fn destroy_surfaces(&mut self, events: &dyn ActiveEventLoop) {
        self.shell.destroy_surfaces(events);
    }

    fn window_event(&mut self, events: &dyn ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if matches!(event, WindowEvent::CloseRequested)
            && let Some(view) = self.shell.windows.get_mut(&id)
        {
            if view
                .downcast_doc_mut::<Page<Studio>>()
                .state()
                .updates
                .applying()
            {
                return;
            }
            let window = &view.window;
            if !window.is_maximized()
                && window.is_minimized() != Some(true)
                && let Ok(position) = window.outer_position()
            {
                let size = window.surface_size();
                let settings = &mut view.downcast_doc_mut::<Page<Studio>>().state_mut().settings;
                settings.main_window_x = position.x;
                settings.main_window_y = position.y;
                settings.main_window_width = size.width.cast_signed();
                settings.main_window_height = size.height.cast_signed();
            }
            self.runtime
                .save(view.downcast_doc_mut::<Page<Studio>>().state().settings());
            self.runtime.session.take();
        }
        self.shell.window_event(events, id, event);
    }

    fn proxy_wake_up(&mut self, events: &dyn ActiveEventLoop) {
        self.shell.proxy_wake_up(events);
    }

    fn about_to_wait(&mut self, events: &dyn ActiveEventLoop) {
        let now = Instant::now();
        if now >= self.next {
            self.next = now + Duration::from_millis(50);
            if let Some((&id, view)) = self.shell.windows.iter_mut().next() {
                self.runtime
                    .catalog
                    .set_paused(view.window.is_minimized() == Some(true));
                let page = view.downcast_doc_mut::<Page<Studio>>();
                page.update(|studio, ui| self.runtime.poll(studio, ui));
                if let Some(launch) = page.state_mut().take_application() {
                    match launch {
                        Application::Setup(setup) => {
                            if let Err(error) = setup.start() {
                                page.update(|studio, ui| {
                                    studio.update_error(ui, &error.to_string())
                                });
                                return;
                            }
                        }
                        Application::Portable(portable) => {
                            let _ = self.launch.send(portable);
                        }
                    }
                    self.window_event(events, id, WindowEvent::CloseRequested);
                    return;
                }
            }
        }
        self.shell.about_to_wait(events);
        let next = match events.control_flow() {
            ControlFlow::WaitUntil(deadline) => self.next.min(deadline),
            ControlFlow::Wait => self.next,
            ControlFlow::Poll => return,
        };
        events.set_control_flow(ControlFlow::WaitUntil(next));
    }
}

fn attributes(events: &dyn ActiveEventLoop, settings: &Settings) -> WindowAttributes {
    let icon = image::load_from_memory(LOGO).ok().and_then(|image| {
        let pixels = image.thumbnail(64, 64).into_rgba8();
        let (width, height) = pixels.dimensions();
        RgbaIcon::new(pixels.into_raw(), width, height)
            .ok()
            .map(Into::into)
    });
    let base = WindowAttributes::default()
        .with_title("MultiWindowShare")
        .with_theme(Some(Theme::Dark))
        .with_window_icon(icon)
        .with_min_surface_size(LogicalSize::new(760, 540))
        .with_surface_size(LogicalSize::new(1100, 720));
    let width = settings.main_window_width;
    let height = settings.main_window_height;
    let left = settings.main_window_x;
    let top = settings.main_window_y;
    if width < 760 || height < 540 {
        return base;
    }
    for monitor in events.available_monitors() {
        let (Some(origin), Some(mode)) = (monitor.position(), monitor.current_video_mode()) else {
            continue;
        };
        let size = mode.size();
        if width <= size.width.cast_signed()
            && height <= size.height.cast_signed()
            && left.saturating_add(96) < origin.x.saturating_add(size.width.cast_signed())
            && left.saturating_add(width).saturating_sub(96) > origin.x
            && top >= origin.y
            && top.saturating_add(48) < origin.y.saturating_add(size.height.cast_signed())
        {
            return base
                .with_surface_size(PhysicalSize::new(
                    width.cast_unsigned(),
                    height.cast_unsigned(),
                ))
                .with_position(PhysicalPosition::new(left, top));
        }
    }
    base
}

fn open_support() {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::PCWSTR;

    let verb: Vec<u16> = OsStr::new("open").encode_wide().chain([0]).collect();
    let target: Vec<u16> = OsStr::new(SUPPORT_URL).encode_wide().chain([0]).collect();
    // SAFETY: `verb` and `target` are NUL-terminated UTF-16 strings kept alive for the call.
    let handle = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(target.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    if handle.0.addr() <= 32 {
        tracing::warn!("Could not open browser for support link");
    }
}
