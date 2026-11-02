use multiwindowshare::native::{WindowId, wide};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    os::windows::ffi::OsStrExt,
    path::Path,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        System::{JobObjects::*, Threading::*},
        UI::{Controls::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, PWSTR, Result, w},
};

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: Handle owns this kernel handle and closes it exactly once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub(super) struct Job(Handle);
pub(super) struct Child {
    process: Handle,
    pub id: u32,
}

impl Job {
    pub(super) fn new() -> Result<Self> {
        // SAFETY: the unnamed job is owned here and its initialized limit structure remains live for the configuration call.
        unsafe {
            let job = Self(Handle(CreateJobObjectW(None, PCWSTR::null())?));
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job.0.0,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&limits).cast(),
                u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
                    .expect("job limits fit in u32"),
            )?;
            Ok(job)
        }
    }

    pub(super) fn start(
        &self,
        exe: &Path,
        desktop: &str,
        environment: &[(&str, OsString)],
    ) -> Result<Child> {
        let path: Vec<_> = exe.as_os_str().encode_wide().chain([0]).collect();
        let mut command = wide(&format!("\"{}\"", exe.display()));
        let mut desktop = wide(&format!("winsta0\\{desktop}"));
        let mut variables: BTreeMap<_, _> = std::env::vars_os().collect();
        for (name, value) in environment {
            variables.retain(|key, _| !key.to_string_lossy().eq_ignore_ascii_case(name));
            variables.insert(OsString::from(name), value.clone());
        }
        let mut block = Vec::new();
        for (key, value) in variables {
            block.extend(key.encode_wide());
            block.push(u16::from(b'='));
            block.extend(value.encode_wide());
            block.push(0);
        }
        block.push(0);
        let startup = STARTUPINFOW {
            cb: u32::try_from(size_of::<STARTUPINFOW>()).expect("startup information fits in u32"),
            lpDesktop: PWSTR(desktop.as_mut_ptr()),
            ..Default::default()
        };
        let mut information = PROCESS_INFORMATION::default();
        // SAFETY: all command/environment buffers remain live through CreateProcess; the new child stays suspended until assigned to our kill-on-close job.
        unsafe {
            CreateProcessW(
                PCWSTR(path.as_ptr()),
                Some(PWSTR(command.as_mut_ptr())),
                None,
                None,
                false,
                CREATE_SUSPENDED | CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT,
                Some(block.as_ptr().cast()),
                PCWSTR::null(),
                &startup,
                &mut information,
            )?;
            let child = Child {
                process: Handle(information.hProcess),
                id: information.dwProcessId,
            };
            let thread = Handle(information.hThread);
            if let Err(error) = AssignProcessToJobObject(self.0.0, child.process.0) {
                let _ = TerminateProcess(child.process.0, 1);
                return Err(error);
            }
            if ResumeThread(thread.0) == u32::MAX {
                return Err(windows::core::Error::from_thread());
            }
            Ok(child)
        }
    }

    pub(super) fn child(&self, id: u32) -> Result<Child> {
        // SAFETY: the opened process is accepted only if it belongs to our isolated test job; the handle is owned by Child.
        unsafe {
            let process = Handle(OpenProcess(
                PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                id,
            )?);
            let mut is_member = windows::core::BOOL::default();
            IsProcessInJob(process.0, Some(self.0.0), &mut is_member)?;
            if !is_member.as_bool() {
                return Err(ERROR_ACCESS_DENIED.into());
            }
            Ok(Child { process, id })
        }
    }

    pub(super) fn stop(&self) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(10);
        // SAFETY: this job contains only the isolated test app and its relaunch descendants, never unrelated processes.
        unsafe {
            TerminateJobObject(self.0.0, 0)?;
        }
        loop {
            let mut accounting = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            // SAFETY: the owned job is queried into a correctly sized live accounting buffer.
            unsafe {
                QueryInformationJobObject(
                    Some(self.0.0),
                    JobObjectBasicAccountingInformation,
                    std::ptr::from_mut(&mut accounting).cast(),
                    u32::try_from(size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>())
                        .expect("accounting fits in u32"),
                    None,
                )?;
            }
            if accounting.ActiveProcesses == 0 {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(ERROR_TIMEOUT.into());
            }
            pump();
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if let Err(error) = self.stop() {
            tracing::error!(%error, "Could not stop update test processes");
        }
    }
}

impl Child {
    pub(super) fn has_exited(&self) -> bool {
        // SAFETY: the test owns this process handle and only queries its signal state.
        unsafe { WaitForSingleObject(self.process.0, 0) == WAIT_OBJECT_0 }
    }
}

pub(super) fn pump() {
    let mut message = MSG::default();
    // SAFETY: only initialized messages from this private desktop's thread are dispatched; the wait never injects input.
    unsafe {
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        MsgWaitForMultipleObjects(None, false, 10, QS_ALLINPUT);
    }
}

pub(super) fn main_window() -> Option<(WindowId, u32)> {
    // SAFETY: FindWindow only searches this test thread's attached private desktop and reads a live PID output.
    unsafe {
        let window = FindWindowW(w!("MultiWindowShareMain"), w!("MultiWindowShare")).ok()?;
        if !IsWindowVisible(window).as_bool() {
            return None;
        }
        let mut process = 0;
        GetWindowThreadProcessId(window, Some(&mut process));
        Some((WindowId::from_handle(window), process))
    }
}

pub(super) fn dialog() -> Option<WindowId> {
    // SAFETY: this query only searches this thread's attached private desktop for our task dialog.
    unsafe {
        FindWindowW(w!("#32770"), w!("MultiWindowShare"))
            .ok()
            .filter(|window| IsWindowVisible(*window).as_bool())
            .map(WindowId::from_handle)
    }
}

pub(super) fn update_now(window: WindowId) -> Result<()> {
    // SAFETY: the semantic task-dialog message targets our private test window and never injects mouse or keyboard input.
    unsafe {
        PostMessageW(
            Some(window.handle()),
            TDM_CLICK_BUTTON.0.cast_unsigned(),
            WPARAM(1000),
            LPARAM(0),
        )
    }
}

pub(super) fn version(window: WindowId) -> Result<String> {
    // SAFETY: the control ID names the app's version row on its private main window.
    unsafe {
        let layout = GetDlgItem(
            Some(window.handle()),
            i32::from(multiwindowshare::ui::ControlId::Layout.value()),
        )?;
        let control = GetDlgItem(
            Some(layout),
            i32::from(multiwindowshare::ui::ControlId::Update.value()),
        )?;
        Ok(WindowId::from_handle(control).text())
    }
}

pub(super) fn close(window: WindowId) -> Result<()> {
    // SAFETY: this posts closure only to the private application's own window.
    unsafe { PostMessageW(Some(window.handle()), WM_CLOSE, WPARAM(0), LPARAM(0)) }
}
