use super::{check_mix, child::ToneChild, require};
use crate::{
    AppError,
    audio::{controller::AudioControl, endpoints},
    native::enumeration::CaptureTarget,
    ui::Endpoint,
    video::{Apartment, pump},
};
use std::{
    io::{self, Write},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::S_OK,
        Media::{
            Audio::*,
            KernelStreaming::{
                KSDATAFORMAT_SUBTYPE_PCM, SPEAKER_FRONT_LEFT, SPEAKER_FRONT_RIGHT,
                WAVE_FORMAT_EXTENSIBLE,
            },
        },
        System::Com::CLSCTX_ALL,
    },
    core::Result,
};

struct Grab {
    client: IAudioClient,
}
impl Grab {
    fn new(id: &str) -> Result<Option<Self>> {
        let device = endpoints::device(id)?;
        // SAFETY: the saved endpoint and stack-owned PCM format remain live until Initialize returns; only this stream is started and no device setting is written.
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let Some(format) = supported_format(&client)? else {
                return Ok(None);
            };
            client.Initialize(
                AUDCLNT_SHAREMODE_EXCLUSIVE,
                0,
                1_000_000,
                1_000_000,
                &format.Format,
                None,
            )?;
            let render: IAudioRenderClient = client.GetService()?;
            let frames = client.GetBufferSize()?;
            render.GetBuffer(frames)?;
            render.ReleaseBuffer(frames, AUDCLNT_BUFFERFLAGS_SILENT.0.cast_unsigned())?;
            client.Start()?;
            Ok(Some(Self { client }))
        }
    }
}
impl Drop for Grab {
    fn drop(&mut self) {
        // SAFETY: this apartment still owns the exclusive stream and releases it before uninitializing COM.
        unsafe {
            if let Err(error) = self.client.Stop() {
                tracing::debug!(%error, "Could not stop exclusive audio probe");
            }
        }
    }
}
pub(super) fn check(endpoint: &Endpoint) -> std::result::Result<(), AppError> {
    let id = endpoint.id.clone();
    let (ready, response) = mpsc::sync_channel(1);
    let (finish, finished) = mpsc::channel();
    let guard = thread::spawn(move || {
        let result = (|| -> Result<()> {
            let _apartment = Apartment::new()?;
            let Some(grab) = Grab::new(&id)? else {
                let _ = ready.send(Ok(false));
                return Ok(());
            };
            let _ = ready.send(Ok(true));
            let _ = finished.recv_timeout(Duration::from_secs(3));
            drop(grab);
            Ok(())
        })();
        if let Err(error) = result {
            let _ = ready.send(Err(error));
        }
    });
    let acquired = response
        .recv_timeout(Duration::from_secs(3))
        .map_err(|error| {
            tracing::debug!(%error, "Exclusive audio probe did not start");
            AppError::AudioSmoke("exclusive probe did not start")
        })?;
    let mut control = AudioControl::new();
    let is_blocked = match acquired {
        Err(error) => return Err(error.into()),
        Ok(false) => {
            writeln!(
                io::stdout().lock(),
                "audio exclusive recovery skipped: no supported stereo PCM format at 48000 or 44100 Hz with 16, 24 or 32 bits"
            )?;
            false
        }
        Ok(true) => {
            control.update(Some(endpoint), &[]);
            let is_blocked = control.share_mut().is_none();
            writeln!(
                io::stdout().lock(),
                "audio exclusive open: {}",
                control.status
            )?;
            is_blocked
        }
    };
    let _ = finish.send(());
    if let Err(panic) = guard.join() {
        tracing::error!(?panic, "Exclusive audio probe stopped unexpectedly");
        return Err(AppError::AudioSmoke("exclusive probe stopped unexpectedly"));
    }
    if !is_blocked {
        return require(
            control.share_mut().is_none(),
            "exclusive grab did not block the shared open",
        );
    }
    let child = ToneChild::start(&endpoint.id)?;
    let target = CaptureTarget {
        window: child.window,
        title: "MultiWindowShare smoke tone".to_owned(),
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if control.due() {
            control.update(Some(endpoint), std::slice::from_ref(&target));
        }
        if let Some(share) = control.share_mut() {
            check_mix(share, &target, "audio exclusive recovery")?;
            break;
        }
        require(
            Instant::now() < deadline,
            "saved sink did not recover after exclusive grab",
        )?;
        pump();
    }
    control.stop();
    Ok(())
}

fn pcm_format(sample_rate: u32, bits: u16) -> WAVEFORMATEXTENSIBLE {
    let alignment = 2 * bits / 8;
    WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: u16::try_from(WAVE_FORMAT_EXTENSIBLE).expect("the extensible tag fits u16"),
            nChannels: 2,
            nSamplesPerSec: sample_rate,
            nAvgBytesPerSec: sample_rate * u32::from(alignment),
            nBlockAlign: alignment,
            wBitsPerSample: bits,
            cbSize: u16::try_from(size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>())
                .expect("the PCM extension fits u16"),
        },
        Samples: WAVEFORMATEXTENSIBLE_0 {
            wValidBitsPerSample: bits,
        },
        dwChannelMask: SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT,
        SubFormat: KSDATAFORMAT_SUBTYPE_PCM,
    }
}

fn supported_format(client: &IAudioClient) -> Result<Option<WAVEFORMATEXTENSIBLE>> {
    for rate in [48000, 44100] {
        for bits in [16, 24, 32] {
            let format = pcm_format(rate, bits);
            // SAFETY: this read-only format query borrows a live extensible PCM structure and exclusive mode needs no closest-format allocation.
            let support = unsafe {
                client.IsFormatSupported(AUDCLNT_SHAREMODE_EXCLUSIVE, &format.Format, None)
            };
            if support == S_OK {
                writeln!(
                    io::stdout().lock(),
                    "audio exclusive format: {rate} Hz, stereo, {bits}-bit PCM"
                )
                .map_err(windows::core::Error::from)?;
                return Ok(Some(format));
            }
            if support != AUDCLNT_E_UNSUPPORTED_FORMAT {
                support.ok()?;
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusive_probe_uses_extensible_stereo_pcm_at_each_requested_depth_and_rate() {
        for rate in [48000, 44100] {
            for bits in [16, 24, 32] {
                let format = pcm_format(rate, bits);
                let basic = format.Format;
                let actual = (
                    basic.wFormatTag,
                    basic.nChannels,
                    basic.nSamplesPerSec,
                    basic.nAvgBytesPerSec,
                    basic.nBlockAlign,
                    basic.wBitsPerSample,
                    basic.cbSize,
                );
                assert_eq!(
                    actual,
                    (
                        65534,
                        2,
                        rate,
                        rate * u32::from(bits) / 4,
                        bits / 4,
                        bits,
                        22
                    )
                );
                let subtype = format.SubFormat;
                let channels = format.dwChannelMask;
                assert_eq!(subtype, KSDATAFORMAT_SUBTYPE_PCM);
                assert_eq!(channels, 3);
                // SAFETY: pcm_format initializes the valid-bits member of this union.
                assert_eq!(unsafe { format.Samples.wValidBitsPerSample }, bits);
            }
        }
    }
}
