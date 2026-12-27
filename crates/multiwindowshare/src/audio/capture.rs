use super::{CHANNELS, activation, checked, event::Event, format};
use multiwindowshare_core::process_tree::ProcessId;
use windows::{Win32::Media::Audio::*, core::Result};

pub(super) struct Capture {
    capture: IAudioCaptureClient,
    client: IAudioClient,
    event: Event,
    scratch: Vec<f32>,
}
impl Capture {
    pub(super) fn new(process: ProcessId) -> Result<Self> {
        let client = activation::activate(process)?;
        let event = Event::new()?;
        // SAFETY: the float stereo format is valid, the event outlives the client, and all interfaces are owned on this apartment.
        unsafe {
            checked(
                client.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                    2_000_000,
                    0,
                    &format(),
                    None,
                ),
                "IAudioClient.Initialize",
            )?;
            checked(
                client.SetEventHandle(event.handle()),
                "IAudioClient.SetEventHandle",
            )?;
            let capture = checked(client.GetService(), "IAudioClient.GetService")?;
            checked(client.Start(), "IAudioClient.Start")?;
            Ok(Self {
                capture,
                client,
                event,
                scratch: Vec::new(),
            })
        }
    }
    pub(super) fn drain(&mut self, mut write: impl FnMut(&[f32])) -> Result<()> {
        // SAFETY: each acquired packet stays borrowed only until ReleaseBuffer; silent packets never dereference their data pointer.
        unsafe {
            while checked(self.capture.GetNextPacketSize(), "GetNextPacketSize")? > 0 {
                let mut data = std::ptr::null_mut();
                let mut frames = 0;
                let mut flags = 0;
                checked(
                    self.capture
                        .GetBuffer(&mut data, &mut frames, &mut flags, None, None),
                    "GetBuffer",
                )?;
                let count = usize::try_from(frames).expect("u32 fits usize on Windows x64")
                    * usize::from(CHANNELS);
                self.scratch.resize(count, 0.0);
                if data.is_null() || flags & AUDCLNT_BUFFERFLAGS_SILENT.0.cast_unsigned() != 0 {
                    self.scratch.fill(0.0);
                } else {
                    std::ptr::copy_nonoverlapping(
                        data.cast::<f32>(),
                        self.scratch.as_mut_ptr(),
                        count,
                    );
                }
                checked(self.capture.ReleaseBuffer(frames), "ReleaseBuffer")?;
                write(&self.scratch);
            }
        }
        Ok(())
    }
    pub(super) fn wait(&self, duration: std::time::Duration) -> Result<()> {
        self.event.wait(duration)
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        // SAFETY: the client is stopped while its event and capture service are still alive on the owning apartment.
        unsafe {
            if let Err(error) = self.client.Stop() {
                tracing::debug!(%error, "Could not stop audio capture");
            }
        }
    }
}
