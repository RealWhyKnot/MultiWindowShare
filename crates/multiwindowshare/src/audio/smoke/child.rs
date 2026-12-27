use crate::{AppError, native::WindowId};
use std::{
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

pub(super) struct ToneChild {
    process: Child,
    pub(super) window: WindowId,
}
impl ToneChild {
    pub(super) fn start(id: &str) -> Result<Self, AppError> {
        let process = Command::new(std::env::current_exe()?)
            .args(["--smoke-tone", id])
            .creation_flags(0x0800_0000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut child = Self {
            process,
            window: WindowId::default(),
        };
        let stdout = child
            .process
            .stdout
            .take()
            .expect("stdout was configured as piped");
        let (send, receive) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let mut line = String::new();
            let read = BufReader::new(stdout).read_line(&mut line);
            let _ = send.send(read.map(|_| line));
        });
        let line = receive
            .recv_timeout(Duration::from_secs(10))
            .map_err(|error| {
                tracing::debug!(%error, "Tone helper did not report its window");
                AppError::AudioSmoke("the tone helper never reported its window")
            })??;
        let handle = line.trim().parse().map_err(|error| {
            tracing::debug!(%error, "Tone helper returned an invalid window");
            AppError::AudioSmoke("the tone helper never reported its window")
        })?;
        child.window = WindowId::from_handle(windows::Win32::Foundation::HWND(
            std::ptr::with_exposed_provenance_mut(handle),
        ));
        Ok(child)
    }
    pub(super) fn process(&self) -> multiwindowshare_core::process_tree::ProcessId {
        multiwindowshare_core::process_tree::ProcessId(self.process.id())
    }
}
impl Drop for ToneChild {
    fn drop(&mut self) {
        if let Some(mut input) = self.process.stdin.take() {
            let _ = writeln!(input, "stop");
        }
        if let Err(error) = self.process.kill() {
            tracing::debug!(%error, "Tone helper already stopped");
        }
        if let Err(error) = self.process.wait() {
            tracing::debug!(%error, "Could not wait for tone helper");
        }
    }
}
