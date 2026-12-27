use super::WindowId;
use multiwindowshare_core::{
    process_tree::ProcessId,
    window_filter::{WindowProperties, includes},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HWND, LPARAM, RECT},
        Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        System::Threading::{
            OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        },
        UI::WindowsAndMessaging::*,
    },
    core::BOOL,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptureTarget {
    pub window: WindowId,
    pub title: String,
}

struct Enumeration {
    excluded: ProcessId,
    shell: HWND,
    windows: Vec<CaptureTarget>,
}

pub fn top_level_windows(excluded: ProcessId) -> windows::core::Result<Vec<CaptureTarget>> {
    // SAFETY: GetShellWindow returns a borrowed handle and does not dereference caller memory.
    let shell = unsafe { GetShellWindow() };
    let mut enumeration = Enumeration {
        excluded,
        shell,
        windows: Vec::new(),
    };
    // SAFETY: enumeration remains live and exclusively borrowed for the synchronous callbacks.
    unsafe {
        EnumWindows(
            Some(enumerate),
            LPARAM(
                std::ptr::from_mut(&mut enumeration)
                    .expose_provenance()
                    .cast_signed(),
            ),
        )?;
    }
    Ok(enumeration.windows)
}

unsafe extern "system" fn enumerate(window: HWND, parameter: LPARAM) -> BOOL {
    // SAFETY: EnumWindows receives the unique live Enumeration pointer supplied by top_level_windows.
    let enumeration = unsafe {
        &mut *std::ptr::with_exposed_provenance_mut::<Enumeration>(parameter.0.cast_unsigned())
    };
    if let Some(target) = target(window, enumeration.excluded, enumeration.shell) {
        enumeration.windows.push(target);
    }
    true.into()
}

fn target(window: HWND, excluded: ProcessId, shell: HWND) -> Option<CaptureTarget> {
    let mut process = 0;
    let mut cloaked = 0_u32;
    let mut client = RECT::default();
    // SAFETY: every output points to a live local of the documented size; window is only queried.
    unsafe {
        if !IsWindowVisible(window).as_bool() {
            return None;
        }
        GetWindowThreadProcessId(window, Some(&mut process));
        if excluded.0 != 0 && process == excluded.0 {
            return None;
        }
        let mut class_name = [0_u16; 64];
        let class_len = GetClassNameW(window, &mut class_name);
        if class_len > 0
            && usize::try_from(class_len).ok().is_some_and(|len| {
                String::from_utf16_lossy(&class_name[..len]) == "MultiWindowShareOutput"
            })
        {
            return None;
        }
        if DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            std::ptr::from_mut(&mut cloaked).cast(),
            4,
        )
        .is_ok()
            && cloaked != 0
        {
            return None;
        }
        if GetClientRect(window, &mut client).is_err() {
            return None;
        }
        if !includes(&WindowProperties {
            extended_style: GetWindowLongW(window, GWL_EXSTYLE).cast_unsigned(),
            is_shell: window == shell,
            is_minimized: IsIconic(window).as_bool(),
            client_width: client.right - client.left,
            client_height: client.bottom - client.top,
        }) {
            return None;
        }
    }
    let window = WindowId::from_handle(window);
    let title = window.text();
    if title.is_empty() {
        None
    } else {
        Some(CaptureTarget { window, title })
    }
}

pub fn is_alive(window: WindowId) -> bool {
    // SAFETY: IsWindow validates the borrowed handle without accessing caller memory.
    unsafe { IsWindow(Some(window.handle())).as_bool() }
}

pub fn process_name(process: ProcessId) -> String {
    let mut name = [0_u16; 32768];
    let mut length = 32768;
    // SAFETY: the query buffer has the specified capacity and the owned process handle is always closed.
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process.0) else {
            return String::new();
        };
        let result = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(name.as_mut_ptr()),
            &mut length,
        );
        if let Err(error) = CloseHandle(handle) {
            tracing::debug!(%error, "Could not close process handle");
        }
        if result.is_err() {
            return String::new();
        }
    }
    let path = String::from_utf16_lossy(
        &name[..usize::try_from(length).unwrap_or_default().min(name.len())],
    );
    std::path::Path::new(&path)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub fn audio_process(window: WindowId) -> ProcessId {
    let mut process = 0;
    // SAFETY: process is a writable output and the borrowed window is only queried.
    unsafe {
        GetWindowThreadProcessId(window.handle(), Some(&mut process));
    }
    if process != 0 && process_name(ProcessId(process)).eq_ignore_ascii_case("ApplicationFrameHost")
    {
        let mut hosted = HostedProcess {
            host: process,
            selected: process,
        };
        // SAFETY: hosted remains live and exclusively borrowed until synchronous child enumeration completes.
        unsafe {
            let _ = EnumChildWindows(
                Some(window.handle()),
                Some(find_hosted),
                LPARAM(
                    std::ptr::from_mut(&mut hosted)
                        .expose_provenance()
                        .cast_signed(),
                ),
            );
        }
        process = hosted.selected;
    }
    ProcessId(process)
}

struct HostedProcess {
    host: u32,
    selected: u32,
}

unsafe extern "system" fn find_hosted(window: HWND, parameter: LPARAM) -> BOOL {
    // SAFETY: the callback receives the live HostedProcess pointer and writes only its fields and a local PID.
    unsafe {
        let hosted = &mut *std::ptr::with_exposed_provenance_mut::<HostedProcess>(
            parameter.0.cast_unsigned(),
        );
        let mut process = 0;
        GetWindowThreadProcessId(window, Some(&mut process));
        if process != 0 && process != hosted.host {
            hosted.selected = process;
            return false.into();
        }
    }
    true.into()
}

pub fn is_discord(window: WindowId) -> bool {
    is_discord_process(audio_process(window))
}

pub fn is_discord_process(process: ProcessId) -> bool {
    let name = process_name(process);
    is_call_app(&name)
}

fn is_call_app(name: &str) -> bool {
    [
        "Discord",
        "DiscordPTB",
        "DiscordCanary",
        "DiscordDevelopment",
    ]
    .iter()
    .any(|candidate| name.eq_ignore_ascii_case(candidate))
}

#[cfg(test)]
mod tests {
    use super::is_call_app;
    #[test]
    fn refuses_all_four_discord_variants_case_insensitively() {
        for name in [
            "Discord",
            "DiscordPTB",
            "DiscordCanary",
            "DiscordDevelopment",
        ] {
            assert!(is_call_app(name));
            assert!(is_call_app(&name.to_lowercase()));
        }
        assert!(!is_call_app("Music"));
        assert!(!is_call_app("DiscordHelper"));
    }
}
