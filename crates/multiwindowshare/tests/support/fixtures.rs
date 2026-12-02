use super::{CheckResult, require_private_desktop};
use multiwindowshare::{
    native::{WindowId, enumeration::CaptureTarget, wide},
    settings::{Settings, SettingsStore},
    ui::{MainWindow, ShareStub, WindowOptions},
};
use multiwindowshare_core::process_tree::ProcessId;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*, Graphics::Gdi::*, System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
    core::{PCWSTR, w},
};

pub(crate) struct Source {
    window: WindowId,
    brush: HBRUSH,
}

impl Source {
    pub(crate) fn new(title: &str, index: u32) -> CheckResult<Self> {
        require_private_desktop()?;
        let title = wide(title);
        // SAFETY: static procedure and class name outlive the class; brush and window are owned until Source drops.
        unsafe {
            let instance = HINSTANCE(GetModuleHandleW(None)?.0);
            let class = WNDCLASSEXW {
                cbSize: u32::try_from(size_of::<WNDCLASSEXW>())?,
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                lpszClassName: w!("MwsSyntheticSource"),
                ..Default::default()
            };
            if RegisterClassExW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return Err(windows::core::Error::from_thread().into());
            }
            let brush = CreateSolidBrush(COLORREF(
                [0x806040, 0x408060, 0x604080][usize::try_from(index % 3)?],
            ));
            let result = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("MwsSyntheticSource"),
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPEDWINDOW,
                30 + i32::try_from(index % 10)? * 8,
                30 + i32::try_from(index % 10)? * 8,
                320,
                220,
                None,
                None,
                Some(instance),
                Some(brush.0),
            );
            let window = match result {
                Ok(window) => window,
                Err(error) => {
                    let _ = DeleteObject(brush.into());
                    return Err(error.into());
                }
            };
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            let _ = UpdateWindow(window);
            Ok(Self {
                window: WindowId::from_handle(window),
                brush,
            })
        }
    }

    pub(crate) fn target(&self) -> CaptureTarget {
        CaptureTarget {
            window: self.window,
            title: self.window.text(),
        }
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        // SAFETY: the owning thread destroys its window before releasing the brush used by its procedure.
        unsafe {
            let _ = DestroyWindow(self.window.handle());
            let _ = DeleteObject(self.brush.into());
        }
    }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    parameter: WPARAM,
    value: LPARAM,
) -> LRESULT {
    // SAFETY: creation supplies the owned brush, which stays live through DestroyWindow; paint buffers are stack-owned.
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
        if message == WM_PAINT || message == WM_PRINTCLIENT {
            let brush = HBRUSH(std::ptr::with_exposed_provenance_mut(
                GetWindowLongPtrW(window, GWLP_USERDATA).cast_unsigned(),
            ));
            let mut rectangle = RECT::default();
            let _ = GetClientRect(window, &mut rectangle);
            if message == WM_PAINT {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(window, &mut paint);
                FillRect(dc, &rectangle, brush);
                let _ = EndPaint(window, &paint);
            } else {
                FillRect(
                    HDC(std::ptr::with_exposed_provenance_mut(parameter.0)),
                    &rectangle,
                    brush,
                );
            }
            return LRESULT(0);
        }
        DefWindowProcW(window, message, parameter, value)
    }
}

#[derive(Clone, Copy)]
pub(crate) enum TitleLength {
    Normal,
    Oversized,
}

pub(crate) fn title(index: u32, length: TitleLength) -> String {
    if matches!(length, TitleLength::Oversized) && index == 0 {
        "X".repeat(300)
    } else if matches!(length, TitleLength::Oversized) && index == 1 {
        "演示窗口 \u{2014} 窓の共有 \u{2014} نافذة تجريبية".to_owned()
    } else {
        format!("Sample window {}", index + 1)
    }
}

pub(crate) fn window(path: PathBuf, excluded_process: ProcessId) -> CheckResult<MainWindow> {
    let store = SettingsStore::new(path);
    store.save(&Settings {
        is_update_check_enabled: false,
        ..Settings::default()
    })?;
    Ok(MainWindow::new(WindowOptions {
        store,
        version: "0.0.0".to_owned(),
        endpoints: Vec::new(),
        excluded_process,
        are_previews_enabled: true,
        bounds: None,
        backend: Box::new(ShareStub::default()),
        audio: multiwindowshare::ui::AudioMode::Disabled,
    })?)
}

pub(crate) fn await_targets(window: &mut MainWindow, count: usize) -> CheckResult {
    let deadline = Instant::now() + Duration::from_secs(12);
    while window.targets().len() != count {
        if Instant::now() >= deadline {
            return Err(format!(
                "Picker has {} windows; expected {count}.",
                window.targets().len()
            )
            .into());
        }
        window.wait_for_messages(20);
    }
    Ok(())
}
