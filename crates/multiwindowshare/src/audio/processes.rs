use multiwindowshare_core::process_tree::{CreationTime, ProcessEntry, ProcessId, ProcessTree};
use windows::Win32::{
    Foundation::{CloseHandle, FILETIME},
    System::{Diagnostics::ToolHelp::*, Threading::*},
};

pub(super) fn snapshot() -> ProcessTree {
    let mut entries = Vec::new();
    // SAFETY: snapshot and process handles are owned and closed; native functions fill initialized records of the required size.
    unsafe {
        if let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut entry = PROCESSENTRY32W {
                dwSize: u32::try_from(size_of::<PROCESSENTRY32W>())
                    .expect("process entry fits u32"),
                ..Default::default()
            };
            let mut more = Process32FirstW(snapshot, &mut entry);
            while more.is_ok() {
                entries.push(ProcessEntry {
                    id: ProcessId(entry.th32ProcessID),
                    parent_id: ProcessId(entry.th32ParentProcessID),
                    created_at: created_at(ProcessId(entry.th32ProcessID)),
                });
                more = Process32NextW(snapshot, &mut entry);
            }
            if let Err(error) = CloseHandle(snapshot) {
                tracing::debug!(%error, "Could not close process snapshot");
            }
        }
    }
    ProcessTree::new(&entries)
}
fn created_at(process: ProcessId) -> CreationTime {
    // SAFETY: the owned process handle is query-only and all time outputs are initialized writable values.
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process.0) else {
            return CreationTime(0);
        };
        let mut created = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        let result = GetProcessTimes(handle, &mut created, &mut exit, &mut kernel, &mut user);
        if let Err(error) = CloseHandle(handle) {
            tracing::debug!(%error, "Could not close process handle");
        }
        if result.is_ok() {
            CreationTime(
                (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime),
            )
        } else {
            CreationTime(0)
        }
    }
}
