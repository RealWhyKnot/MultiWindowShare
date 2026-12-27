use super::{CHANNELS, endpoints, event::Event, format};
use std::time::Duration;
use windows::{
    Win32::{Media::Audio::*, System::Com::CLSCTX_ALL},
    core::Result,
};

pub(super) struct Output {
    render: IAudioRenderClient,
    client: IAudioClient,
    event: Event,
    frames: u32,
    pub(super) name: String,
    samples: Vec<f32>,
}

impl Output {
    pub(super) fn new(id: &str) -> Result<Self> {
        Self::with_latency(id, Duration::from_millis(40))
    }
    pub(super) fn with_latency(id: &str, latency: Duration) -> Result<Self> {
        let device = endpoints::device(id)?;
        let name = endpoints::name(&device)?;
        let event = Event::new()?;
        // SAFETY: only the explicitly requested endpoint is activated; its valid float format enables engine conversion without changing device settings.
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
                    | AUDCLNT_STREAMFLAGS_NOPERSIST,
                i64::try_from(latency.as_nanos() / 100)?,
                0,
                &format(),
                None,
            )?;
            client.SetEventHandle(event.handle())?;
            let frames = client.GetBufferSize()?;
            let render: IAudioRenderClient = client.GetService()?;
            if let Ok(volume) = client.GetService::<ISimpleAudioVolume>() {
                let _ = volume.SetMute(false, &windows::core::GUID::zeroed());
                let _ = volume.SetMasterVolume(1.0, &windows::core::GUID::zeroed());
            }
            render.GetBuffer(frames)?;
            render.ReleaseBuffer(frames, AUDCLNT_BUFFERFLAGS_SILENT.0.cast_unsigned())?;
            client.Start()?;
            Ok(Self {
                render,
                client,
                event,
                frames,
                name,
                samples: Vec::new(),
            })
        }
    }
    pub(super) fn write(&mut self, mut fill: impl FnMut(&mut [f32])) -> Result<f32> {
        // SAFETY: available frames are bounded by this client's buffer size; the acquired float buffer is copied before exactly one release.
        unsafe {
            let frames = self.frames.saturating_sub(self.client.GetCurrentPadding()?);
            if frames == 0 {
                return Ok(0.0);
            }
            self.samples.resize(
                usize::try_from(frames).expect("u32 fits usize on Windows x64")
                    * usize::from(CHANNELS),
                0.0,
            );
            fill(&mut self.samples);
            let peak = self
                .samples
                .iter()
                .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
            let buffer = self.render.GetBuffer(frames)?;
            std::ptr::copy_nonoverlapping(
                self.samples.as_ptr(),
                buffer.cast::<f32>(),
                self.samples.len(),
            );
            self.render.ReleaseBuffer(frames, 0)?;
            Ok(peak)
        }
    }
    pub(super) fn wait(&self, duration: Duration) -> Result<()> {
        self.event.wait(duration)
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        // SAFETY: this owned stream is stopped on its creating apartment before releasing its render service and event.
        unsafe {
            if let Err(error) = self.client.Stop() {
                tracing::debug!(%error, "Could not stop audio output");
            }
        }
    }
}
