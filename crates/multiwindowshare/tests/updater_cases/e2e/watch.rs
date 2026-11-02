use std::{os::windows::ffi::OsStrExt, path::Path};
use windows::{
    Win32::{
        Foundation::*,
        Storage::FileSystem::*,
        System::{IO::*, Threading::*},
    },
    core::{PCWSTR, Result},
};

pub(super) struct Watch {
    directory: HANDLE,
    event: HANDLE,
    pending: Box<OVERLAPPED>,
    buffer: Box<[u32; 4096]>,
}

impl Watch {
    pub(super) fn new(path: &Path) -> Result<Self> {
        let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: the terminated path is live; both returned handles and stable heap buffers are owned until the asynchronous read completes or is cancelled.
        unsafe {
            let directory = CreateFileW(
                PCWSTR(path.as_ptr()),
                FILE_LIST_DIRECTORY.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                None,
            )?;
            let event = match CreateEventW(None, true, false, None) {
                Ok(event) => event,
                Err(error) => {
                    let _ = CloseHandle(directory);
                    return Err(error);
                }
            };
            let mut watch = Self {
                directory,
                event,
                pending: Box::new(OVERLAPPED {
                    hEvent: event,
                    ..Default::default()
                }),
                buffer: Box::new([0; 4096]),
            };
            ReadDirectoryChangesW(
                watch.directory,
                watch.buffer.as_mut_ptr().cast(),
                16384,
                false,
                FILE_NOTIFY_CHANGE_FILE_NAME,
                None,
                Some(std::ptr::from_mut(watch.pending.as_mut())),
                None,
            )?;
            Ok(watch)
        }
    }

    pub(super) fn has_renamed_old(&self) -> Result<bool> {
        let mut length = 0;
        // SAFETY: the pending read owns these stable buffers; only completed bytes are decoded below.
        unsafe {
            if WaitForSingleObject(self.event, 5000) != WAIT_OBJECT_0 {
                return Err(ERROR_TIMEOUT.into());
            }
            GetOverlappedResult(self.directory, self.pending.as_ref(), &mut length, false)?;
            let bytes = std::slice::from_raw_parts(
                self.buffer.as_ptr().cast::<u8>(),
                usize::try_from(length).expect("notification length fits usize"),
            );
            let mut offset = 0;
            while offset + 12 <= bytes.len() {
                let next = u32::from_le_bytes(
                    bytes[offset..offset + 4]
                        .try_into()
                        .expect("four-byte field"),
                );
                let action = u32::from_le_bytes(
                    bytes[offset + 4..offset + 8]
                        .try_into()
                        .expect("four-byte field"),
                );
                let count = u32::from_le_bytes(
                    bytes[offset + 8..offset + 12]
                        .try_into()
                        .expect("four-byte field"),
                );
                let end =
                    offset + 12 + usize::try_from(count).expect("notification name fits usize");
                if end > bytes.len() {
                    return Err(ERROR_INVALID_DATA.into());
                }
                let name: Vec<_> = bytes[offset + 12..end]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| u16::from_le_bytes(*pair))
                    .collect();
                if action == FILE_ACTION_RENAMED_NEW_NAME.0
                    && String::from_utf16_lossy(&name) == "MultiWindowShare.exe.old"
                {
                    return Ok(true);
                }
                if next == 0 {
                    break;
                }
                offset += usize::try_from(next).expect("notification offset fits usize");
            }
            Ok(false)
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: cancellation and completion wait finish the only pending operation before its buffers and handles are freed.
        unsafe {
            let _ = CancelIoEx(self.directory, Some(self.pending.as_ref()));
            let mut length = 0;
            let _ = GetOverlappedResult(self.directory, self.pending.as_ref(), &mut length, true);
            let _ = CloseHandle(self.event);
            let _ = CloseHandle(self.directory);
        }
    }
}
