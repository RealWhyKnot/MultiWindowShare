use super::{
    controls::{ControlId, Controls, Endpoint, replace_choices},
    events::{Event, ShareBackend},
    layout, painting,
    picker::Picker,
};
use crate::{
    VERSION,
    native::{WindowId, graphics::Font},
    preview::PreviewWorker,
    settings::{Settings, SettingsStore},
};
use multiwindowshare_core::process_tree::ProcessId;
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::*, HiDpi::*, WindowsAndMessaging::*},
    },
    core::{Result, w},
};

pub struct WindowOptions {
    pub store: SettingsStore,
    pub version: String,
    pub endpoints: Vec<Endpoint>,
    pub excluded_process: ProcessId,
    pub are_previews_enabled: bool,
    pub bounds: Option<RECT>,
    pub backend: Box<dyn ShareBackend>,
    pub audio: super::AudioMode,
}

impl WindowOptions {
    pub fn user() -> Result<Self> {
        Ok(Self {
            store: SettingsStore::application()?,
            version: VERSION.to_owned(),
            endpoints: crate::audio::render_endpoints()?,
            excluded_process: ProcessId(std::process::id()),
            are_previews_enabled: true,
            bounds: None,
            backend: Box::new(crate::video::VideoShare::default()),
            audio: super::AudioMode::Enabled,
        })
    }
}

pub(super) struct Host {
    pub controls: Cell<Option<Controls>>,
    pub font: Cell<HFONT>,
    pub dpi: Cell<u32>,
    pub events: RefCell<VecDeque<Event>>,
    pub picker: RefCell<Option<Picker>>,
    pub status: RefCell<String>,
    pub version: RefCell<String>,
    pub endpoint_names: RefCell<Vec<String>>,
    pub resolution_names: RefCell<Vec<String>>,
    pub is_closed: Cell<bool>,
}

pub struct MainWindow {
    pub(super) window: WindowId,
    pub(super) host: Box<Host>,
    font: Font,
    pub(super) store: SettingsStore,
    pub(super) settings: Settings,
    pub(super) endpoints: Vec<Endpoint>,
    pub(super) backend: Box<dyn ShareBackend>,
    pub(super) audio: Option<super::audio::AudioControl>,
    pub(super) is_sharing: bool,
    preview: Option<PreviewWorker>,
    pub(super) updates: super::updates::UpdateState,
    pub(super) pending_update: Option<super::updates::PendingUpdate>,
    pub(super) downloaded_update: Option<std::path::PathBuf>,
}

impl MainWindow {
    pub fn new(options: WindowOptions) -> std::result::Result<Self, crate::AppError> {
        register_classes()?;
        // SAFETY: this queries the DPI assigned to the process without changing any display settings.
        let dpi = unsafe { GetDpiForSystem() };
        let font = Font::new(dpi)?;
        let settings = options.store.load();
        let host = Box::new(Host {
            controls: Cell::new(None),
            font: Cell::new(font.handle()),
            dpi: Cell::new(dpi),
            events: RefCell::new(VecDeque::new()),
            picker: RefCell::new(None),
            status: RefCell::new(String::new()),
            version: RefCell::new(options.version),
            endpoint_names: RefCell::new(Vec::new()),
            resolution_names: RefCell::new(
                [
                    "720p (1280x720)",
                    "1080p (1920x1080)",
                    "1440p (2560x1440)",
                    "4K (3840x2160)",
                ]
                .map(str::to_owned)
                .to_vec(),
            ),
            is_closed: Cell::new(false),
        });
        let bounds = options
            .bounds
            .unwrap_or_else(|| initial_bounds(&settings, dpi));
        // SAFETY: host is boxed at a stable address until DestroyWindow; all class strings are static and terminated.
        let window = unsafe {
            WindowId::from_handle(CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("MultiWindowShareMain"),
                w!("MultiWindowShare"),
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                bounds.left,
                bounds.top,
                bounds.right - bounds.left,
                bounds.bottom - bounds.top,
                None,
                None,
                Some(HINSTANCE(GetModuleHandleW(None)?.0)),
                Some(std::ptr::from_ref(host.as_ref()).cast()),
            )?)
        };
        let mut result = Self {
            window,
            host,
            font,
            store: options.store,
            settings,
            endpoints: options.endpoints,
            backend: options.backend,
            audio: match options.audio {
                super::AudioMode::Enabled => Some(super::audio::AudioControl::new()),
                super::AudioMode::Disabled => None,
            },
            is_sharing: false,
            preview: None,
            updates: super::updates::UpdateState::default(),
            pending_update: None,
            downloaded_update: None,
        };
        let controls = Controls::new(window, result.font.handle(), dpi)?;
        result.host.controls.set(Some(controls));
        *result.host.picker.borrow_mut() = Some(Picker::new(controls.get(ControlId::Picker), dpi)?);
        let resolution_index = result.resolution_index();
        replace_choices(
            controls.get(ControlId::Resolution),
            &result.host.resolution_names.borrow(),
            Some(resolution_index),
        );
        result.populate_endpoints();
        result.show_status();
        result.arrange();
        if options.are_previews_enabled {
            result.preview = Some(PreviewWorker::start(options.excluded_process)?);
        }
        // SAFETY: a timer belongs to this live window and is removed by DestroyWindow.
        unsafe {
            SetTimer(Some(window.handle()), 1, 100, None);
        }
        Ok(result)
    }

    pub fn window(&self) -> WindowId {
        self.window
    }
    pub fn control(&self, id: ControlId) -> WindowId {
        self.host
            .controls
            .get()
            .expect("controls are created before MainWindow is returned")
            .get(id)
    }
    pub fn is_sharing(&self) -> bool {
        self.is_sharing
    }
    pub fn is_closed(&self) -> bool {
        self.host.is_closed.get()
    }
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn show(&self, mode: super::ShowMode) {
        let command = mode.command();
        // SAFETY: the owned HWND is live; only the product launch mode may activate it, while tooling explicitly selects NoActivate.
        unsafe {
            let _ = ShowWindow(self.window.handle(), command);
            if mode == super::ShowMode::Startup
                && !matches!(
                    command,
                    SW_HIDE | SW_SHOWNOACTIVATE | SW_SHOWNA | SW_SHOWMINNOACTIVE
                )
            {
                let _ = SetForegroundWindow(self.window.handle());
            }
            let _ = UpdateWindow(self.window.handle());
        }
    }

    pub fn run(mut self) -> std::result::Result<(), crate::AppError> {
        self.show(super::show::PRODUCT_MODE);
        while !self.is_closed() {
            let mut message = MSG::default();
            // SAFETY: message is a writable native message buffer; dispatch only calls registered window procedures.
            let received = unsafe { GetMessageW(&mut message, None, 0, 0) };
            if received.0 == -1 {
                return Err(windows::core::Error::from_thread().into());
            }
            if !received.as_bool() {
                break;
            }
            // SAFETY: the message was initialized by GetMessageW and is dispatched on its owning thread.
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            self.process_events();
        }
        let relaunch = self.updates.relaunch.take();
        drop(self);
        if let Some(launch) = relaunch {
            launch.start()?;
        }
        Ok(())
    }

    pub fn pump(&mut self) {
        let mut message = MSG::default();
        // SAFETY: every dispatched message is filled by PeekMessageW on this window's owning thread.
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        self.process_events();
    }

    pub fn wait_for_messages(&mut self, timeout_ms: u32) {
        // SAFETY: the wait uses no handles and observes only this thread's message queue.
        unsafe {
            MsgWaitForMultipleObjects(None, false, timeout_ms, QS_ALLINPUT);
        }
        self.pump();
    }

    pub fn arrange(&self) {
        if let Some(controls) = self.host.controls.get() {
            layout::arrange(
                self.window,
                controls,
                self.host.dpi.get(),
                self.font.handle(),
                &self.host.version.borrow(),
            );
        }
    }

    pub(super) fn poll_preview(&mut self) {
        if let Some(sweep) = self.preview.as_ref().and_then(PreviewWorker::poll) {
            self.reconcile(sweep);
        }
    }

    pub(super) fn change_dpi(&mut self, dpi: u32) {
        match Font::new(dpi) {
            Ok(font) => {
                if let Some(controls) = self.host.controls.get() {
                    controls.set_font(font.handle(), dpi);
                }
                self.host.font.set(font.handle());
                self.font = font;
                self.host.dpi.set(dpi);
                if let Some(picker) = self.host.picker.borrow().as_ref() {
                    picker.resize(self.control(ControlId::Picker), dpi);
                }
                self.arrange();
            }
            Err(error) => tracing::warn!(%error, "Could not resize UI font"),
        }
    }
}

impl Drop for MainWindow {
    fn drop(&mut self) {
        self.preview.take();
        self.stop_audio();
        self.backend.stop();
        // SAFETY: destruction runs on the owning thread before the boxed callback host and borrowed fonts are freed.
        unsafe {
            if IsWindow(Some(self.window.handle())).as_bool() {
                let _ = DestroyWindow(self.window.handle());
            }
        }
    }
}

fn initial_bounds(settings: &Settings, dpi: u32) -> RECT {
    let saved = RECT {
        left: settings.main_window_x,
        top: settings.main_window_y,
        right: settings
            .main_window_x
            .saturating_add(settings.main_window_width),
        bottom: settings
            .main_window_y
            .saturating_add(settings.main_window_height),
    };
    // SAFETY: native monitor queries read initialized rectangles and return borrowed handles.
    unsafe {
        let mut minimum = RECT {
            left: 0,
            top: 0,
            right: layout::pixels(560, dpi),
            bottom: layout::pixels(418, dpi),
        };
        let _ = AdjustWindowRectExForDpi(
            &mut minimum,
            WS_OVERLAPPEDWINDOW,
            false,
            WINDOW_EX_STYLE(0),
            dpi,
        );
        if settings.main_window_width >= minimum.right - minimum.left
            && settings.main_window_height >= minimum.bottom - minimum.top
            && settings.main_window_width
                <= GetSystemMetrics(SM_CXVIRTUALSCREEN).max(minimum.right - minimum.left)
            && settings.main_window_height
                <= GetSystemMetrics(SM_CYVIRTUALSCREEN).max(minimum.bottom - minimum.top)
        {
            let monitor = MonitorFromRect(&saved, MONITOR_DEFAULTTONULL);
            let mut info = MONITORINFO {
                cbSize: u32::try_from(size_of::<MONITORINFO>()).unwrap_or_default(),
                ..Default::default()
            };
            if !monitor.is_invalid()
                && GetMonitorInfoW(monitor, &mut info).as_bool()
                && saved.left < info.rcWork.right
                && saved.right > info.rcWork.left
                && saved.top < info.rcWork.bottom
                && saved.bottom > info.rcWork.top
            {
                return saved;
            }
        }
        let mut rectangle = RECT {
            left: 0,
            top: 0,
            right: layout::pixels(560, dpi),
            bottom: layout::pixels(524, dpi),
        };
        let _ = AdjustWindowRectExForDpi(
            &mut rectangle,
            WS_OVERLAPPEDWINDOW,
            false,
            WINDOW_EX_STYLE(0),
            dpi,
        );
        let width = rectangle.right - rectangle.left;
        let height = rectangle.bottom - rectangle.top;
        let left = (GetSystemMetrics(SM_CXSCREEN) - width) / 2;
        let top = (GetSystemMetrics(SM_CYSCREEN) - height) / 2;
        RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }
}

fn register_classes() -> Result<()> {
    // SAFETY: class descriptors reference static procedure pointers and strings; shared icons/cursors are not destroyed.
    unsafe {
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: 8,
            dwICC: ICC_LISTVIEW_CLASSES | ICC_LINK_CLASS | ICC_STANDARD_CLASSES,
        })
        .ok()?;
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let classes: [(windows::core::PCWSTR, WNDPROC); 2] = [
            (w!("MultiWindowShareMain"), Some(window_procedure)),
            (w!("MultiWindowSharePanel"), Some(panel_procedure)),
        ];
        for (name, procedure) in classes {
            let class = WNDCLASSEXW {
                cbSize: u32::try_from(size_of::<WNDCLASSEXW>()).unwrap_or_default(),
                lpfnWndProc: procedure,
                hInstance: instance,
                lpszClassName: name,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                hIcon: LoadIconW(
                    Some(instance),
                    windows::core::PCWSTR(std::ptr::with_exposed_provenance(1)),
                )?,
                hbrBackground: HBRUSH(std::ptr::with_exposed_provenance_mut(
                    usize::try_from(COLOR_BTNFACE.0 + 1).unwrap_or_default(),
                )),
                ..Default::default()
            };
            if RegisterClassExW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return Err(windows::core::Error::from_thread());
            }
        }
    }
    Ok(())
}

unsafe extern "system" fn panel_procedure(
    window: HWND,
    message: u32,
    parameter: WPARAM,
    value: LPARAM,
) -> LRESULT {
    // SAFETY: forwarding preserves the Windows-supplied notification buffers for the synchronous parent call.
    unsafe {
        if matches!(
            message,
            WM_COMMAND | WM_NOTIFY | WM_DRAWITEM | WM_MEASUREITEM | WM_CTLCOLORSTATIC | WM_GETFONT
        ) && let Ok(parent) = GetParent(window)
        {
            return SendMessageW(parent, message, Some(parameter), Some(value));
        }
        DefWindowProcW(window, message, parameter, value)
    }
}

unsafe extern "system" fn window_procedure(
    window: HWND,
    message: u32,
    parameter: WPARAM,
    value: LPARAM,
) -> LRESULT {
    // SAFETY: WM_NCCREATE supplies the boxed Host pointer; Windows keeps it valid until MainWindow destroys this HWND.
    unsafe {
        if message == WM_NCCREATE {
            let creation =
                &*std::ptr::with_exposed_provenance::<CREATESTRUCTW>(value.0.cast_unsigned());
            SetWindowLongPtrW(
                window,
                GWLP_USERDATA,
                creation.lpCreateParams.expose_provenance().cast_signed(),
            );
        }
        let pointer = GetWindowLongPtrW(window, GWLP_USERDATA);
        if pointer == 0 {
            return DefWindowProcW(window, message, parameter, value);
        }
        let host = &*std::ptr::with_exposed_provenance::<Host>(pointer.cast_unsigned());
        match message {
            WM_GETFONT => return LRESULT(host.font.get().0.expose_provenance().cast_signed()),
            WM_SIZE => {
                if let Some(controls) = host.controls.get() {
                    layout::arrange(
                        WindowId::from_handle(window),
                        controls,
                        host.dpi.get(),
                        host.font.get(),
                        &host.version.borrow(),
                    );
                }
            }
            WM_TIMER => host.events.borrow_mut().push_back(Event::Tick),
            WM_CLOSE => {
                host.events.borrow_mut().push_back(Event::Close);
                return LRESULT(0);
            }
            WM_DESTROY => {
                host.is_closed.set(true);
                return LRESULT(0);
            }
            WM_NCDESTROY => {
                SetWindowLongPtrW(window, GWLP_USERDATA, 0);
            }
            WM_DPICHANGED => {
                host.events.borrow_mut().push_back(Event::Dpi(
                    u32::try_from(parameter.0 & 0xffff).unwrap_or(96),
                ));
                let rectangle = *std::ptr::with_exposed_provenance::<RECT>(value.0.cast_unsigned());
                layout::position(WindowId::from_handle(window), rectangle);
                return LRESULT(0);
            }
            WM_COMMAND => {
                let id = u16::try_from(parameter.0 & 0xffff).unwrap_or_default();
                let notification = u16::try_from((parameter.0 >> 16) & 0xffff).unwrap_or_default();
                host.events
                    .borrow_mut()
                    .push_back(Event::Command(id, notification));
            }
            WM_NOTIFY => {
                let header = &*std::ptr::with_exposed_provenance::<NMHDR>(value.0.cast_unsigned());
                if header.idFrom == usize::from(ControlId::Start.value())
                    && header.code == NM_CUSTOMDRAW
                {
                    let item = &*std::ptr::with_exposed_provenance::<NMCUSTOMDRAW>(
                        value.0.cast_unsigned(),
                    );
                    if item.dwDrawStage == CDDS_PREPAINT {
                        painting::draw_button(host, item);
                        return LRESULT(isize::try_from(CDRF_SKIPDEFAULT).unwrap_or_default());
                    }
                }
                if header.idFrom == usize::from(ControlId::Picker.value())
                    && matches!(header.code, NM_CLICK | NM_DBLCLK)
                {
                    let activation = &*std::ptr::with_exposed_provenance::<NMITEMACTIVATE>(
                        value.0.cast_unsigned(),
                    );
                    if let Ok(index) = usize::try_from(activation.iItem) {
                        host.events.borrow_mut().push_back(Event::Toggle(index));
                    }
                } else if header.idFrom == usize::from(ControlId::Picker.value())
                    && header.code == LVN_KEYDOWN
                {
                    let key =
                        &*std::ptr::with_exposed_provenance::<NMLVKEYDOWN>(value.0.cast_unsigned());
                    if key.wVKey == 32 {
                        host.events.borrow_mut().push_back(Event::ToggleSelected);
                    }
                } else if header.idFrom == usize::from(ControlId::Update.value())
                    && matches!(header.code, NM_CLICK | NM_RETURN)
                {
                    host.events.borrow_mut().push_back(Event::Update);
                }
            }
            WM_DRAWITEM => {
                let item =
                    &*std::ptr::with_exposed_provenance::<DRAWITEMSTRUCT>(value.0.cast_unsigned());
                painting::draw(host, item);
                return LRESULT(1);
            }
            WM_MEASUREITEM => {
                let item = &mut *std::ptr::with_exposed_provenance_mut::<MEASUREITEMSTRUCT>(
                    value.0.cast_unsigned(),
                );
                item.itemHeight = if item.CtlID == u32::from(ControlId::Picker.value()) {
                    u32::try_from(layout::pixels(63, host.dpi.get())).unwrap_or(63)
                } else {
                    host.dpi.get() * 15 / 96
                };
                return LRESULT(1);
            }
            WM_GETMINMAXINFO => {
                let info = &mut *std::ptr::with_exposed_provenance_mut::<MINMAXINFO>(
                    value.0.cast_unsigned(),
                );
                let mut rectangle = RECT {
                    left: 0,
                    top: 0,
                    right: layout::pixels(560, host.dpi.get()),
                    bottom: layout::pixels(418, host.dpi.get()),
                };
                let _ = AdjustWindowRectExForDpi(
                    &mut rectangle,
                    WS_OVERLAPPEDWINDOW,
                    false,
                    WINDOW_EX_STYLE(0),
                    host.dpi.get(),
                );
                info.ptMinTrackSize = POINT {
                    x: rectangle.right - rectangle.left,
                    y: rectangle.bottom - rectangle.top,
                };
                return LRESULT(0);
            }
            _ => (),
        }
        DefWindowProcW(window, message, parameter, value)
    }
}
