use crate::native::WindowId;
use multiwindowshare_core::grid_layout::SourceSize;
use std::{cell::Cell, marker::PhantomData, rc::Rc};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::{BLACK_BRUSH, GetStockObject, HBRUSH},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            LibraryLoader::GetModuleHandleW,
        },
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
            Shell::{ITaskbarList, TaskbarList},
            WindowsAndMessaging::*,
        },
    },
    core::{Result, w},
};

pub const TITLE: &str = "MultiWindowShare Output";

struct Host {
    canvas: Cell<SourceSize>,
    is_closed: Cell<bool>,
    taskbar_created: u32,
}

pub struct OutputWindow {
    window: WindowId,
    host: Box<Host>,
    thread: PhantomData<Rc<()>>,
}

impl OutputWindow {
    pub fn new(canvas: SourceSize) -> Result<Self> {
        if !(2..=16384).contains(&canvas.width) || !(2..=16384).contains(&canvas.height) {
            return Err(windows::core::Error::from_hresult(E_INVALIDARG));
        }
        // SAFETY: class data is static and the boxed host remains at the same address until its window is destroyed.
        unsafe {
            let instance = HINSTANCE(GetModuleHandleW(None)?.0);
            let class = WNDCLASSEXW {
                cbSize: u32::try_from(size_of::<WNDCLASSEXW>()).unwrap_or_default(),
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                lpszClassName: w!("MultiWindowShareOutput"),
                hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                hIcon: LoadIconW(
                    Some(instance),
                    windows::core::PCWSTR(std::ptr::with_exposed_provenance(1)),
                )?,
                ..Default::default()
            };
            if RegisterClassExW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return Err(windows::core::Error::from_thread());
            }
            let mut host = Box::new(Host {
                canvas: Cell::new(canvas),
                is_closed: Cell::new(false),
                taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            });
            let origin = origin();
            let previous = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let created = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("MultiWindowShareOutput"),
                w!("MultiWindowShare Output"),
                WS_POPUP,
                origin.x,
                origin.y,
                canvas.width,
                canvas.height,
                None,
                None,
                Some(instance),
                Some(std::ptr::from_mut(host.as_mut()).cast()),
            );
            SetThreadDpiAwarenessContext(previous);
            let window = WindowId::from_handle(created?);
            let output = Self {
                window,
                host,
                thread: PhantomData,
            };
            let _ = ShowWindow(window.handle(), SW_SHOWNOACTIVATE);
            remove_taskbar_tab(window);
            Ok(output)
        }
    }
    pub fn window(&self) -> WindowId {
        self.window
    }
    pub fn canvas(&self) -> SourceSize {
        self.host.canvas.get()
    }
    pub fn is_closed(&self) -> bool {
        self.host.is_closed.get()
    }
    pub fn set_canvas(&self, canvas: SourceSize) {
        if !(2..=16384).contains(&canvas.width) || !(2..=16384).contains(&canvas.height) {
            return;
        }
        self.host.canvas.set(canvas);
        reposition(self.window, canvas);
    }
}

impl Drop for OutputWindow {
    fn drop(&mut self) {
        // SAFETY: this owner destroys its HWND while the boxed host still exists on the creating UI thread.
        unsafe {
            if let Err(error) = DestroyWindow(self.window.handle()) {
                tracing::debug!(%error, "Could not close output window");
            }
        }
    }
}

fn origin() -> POINT {
    // SAFETY: virtual-screen metrics are read without changing any display configuration.
    unsafe {
        POINT {
            x: GetSystemMetrics(SM_XVIRTUALSCREEN)
                .saturating_add(GetSystemMetrics(SM_CXVIRTUALSCREEN))
                .saturating_add(64),
            y: GetSystemMetrics(SM_YVIRTUALSCREEN),
        }
    }
}

fn reposition(window: WindowId, canvas: SourceSize) {
    let origin = origin();
    // SAFETY: the owned output is positioned outside the virtual-screen bounds without activating it.
    unsafe {
        if let Err(error) = SetWindowPos(
            window.handle(),
            None,
            origin.x,
            origin.y,
            canvas.width,
            canvas.height,
            SWP_NOACTIVATE | SWP_NOZORDER,
        ) {
            tracing::debug!(%error, "Could not position output window");
        }
    }
}

fn remove_taskbar_tab(window: WindowId) {
    // SAFETY: successful COM initialization is balanced on this thread; the shell is asked to remove only our owned HWND's tab.
    unsafe {
        let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let result = (|| -> Result<()> {
            let taskbar: ITaskbarList = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)?;
            taskbar.HrInit()?;
            taskbar.DeleteTab(window.handle())
        })();
        if initialized {
            CoUninitialize();
        }
        if let Err(error) = result {
            tracing::debug!(%error, "Could not remove output taskbar tab");
        }
    }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    parameter: WPARAM,
    value: LPARAM,
) -> LRESULT {
    // SAFETY: Windows supplies valid message buffers; the owner keeps Host alive until DestroyWindow completes.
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
        let address = GetWindowLongPtrW(window, GWLP_USERDATA);
        if address == 0 {
            return DefWindowProcW(window, message, parameter, value);
        }
        let host = &*std::ptr::with_exposed_provenance::<Host>(address.cast_unsigned());
        if message == host.taskbar_created {
            remove_taskbar_tab(WindowId::from_handle(window));
        }
        match message {
            WM_GETMINMAXINFO => {
                DefWindowProcW(window, message, parameter, value);
                let limits = &mut *std::ptr::with_exposed_provenance_mut::<MINMAXINFO>(
                    value.0.cast_unsigned(),
                );
                limits.ptMaxTrackSize = POINT { x: 16384, y: 16384 };
                return LRESULT(0);
            }
            WM_WINDOWPOSCHANGING => {
                let position = &mut *std::ptr::with_exposed_provenance_mut::<WINDOWPOS>(
                    value.0.cast_unsigned(),
                );
                let origin = origin();
                let canvas = host.canvas.get();
                position.x = origin.x;
                position.y = origin.y;
                position.cx = canvas.width;
                position.cy = canvas.height;
                position.flags &= !(SWP_NOMOVE | SWP_NOSIZE);
                position.flags |= SWP_NOACTIVATE;
                return LRESULT(0);
            }
            WM_DISPLAYCHANGE => reposition(WindowId::from_handle(window), host.canvas.get()),
            WM_SYSCOMMAND
                if parameter.0 & 0xfff0 == usize::try_from(SC_MINIMIZE).unwrap_or_default() =>
            {
                return LRESULT(0);
            }
            WM_SIZE if parameter.0 == usize::try_from(SIZE_MINIMIZED).unwrap_or_default() => {
                let _ = ShowWindowAsync(window, SW_SHOWNOACTIVATE);
                return LRESULT(0);
            }
            WM_CLOSE => {
                host.is_closed.set(true);
                return LRESULT(0);
            }
            WM_NCDESTROY => {
                SetWindowLongPtrW(window, GWLP_USERDATA, 0);
            }
            _ => {}
        }
        DefWindowProcW(window, message, parameter, value)
    }
}
