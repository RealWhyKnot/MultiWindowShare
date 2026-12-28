use super::require;
use crate::{
    AppError,
    audio::{AudioShare, activation, endpoints},
    host::HostedShare,
    native::enumeration::CaptureTarget,
    ui::{ShareBackend, ShareEvent},
    video::pump,
};
use multiwindowshare_core::{cancel_sync::AudioRouting, grid_layout::SourceSize};
use num_traits::ToPrimitive;
use std::{
    io::{self, Write},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::CloseHandle,
        Media::Audio::*,
        System::{
            Com::{CLSCTX_ALL, CoTaskMemFree},
            Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess},
        },
    },
    core::Result,
};

struct LoopbackCapture {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    channels: usize,
}

impl LoopbackCapture {
    fn for_process(pid: multiwindowshare_core::process_tree::ProcessId) -> Result<Self> {
        let client = activation::activate(pid)?;
        let format = super::super::format();
        // SAFETY: initializes process loopback with the fixed 48 kHz float stereo format.
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                2_000_000,
                0,
                &format,
                None,
            )?;
            let capture: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            Ok(Self {
                client,
                capture,
                channels: 2,
            })
        }
    }

    fn for_endpoint(id: &str) -> Result<Self> {
        let device = endpoints::device(id)?;
        // SAFETY: initializes endpoint loopback on the endpoint's native mix format.
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let mix_ptr = client.GetMixFormat()?;
            let channels = usize::from((*mix_ptr).nChannels);
            let init = client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                2_000_000,
                0,
                mix_ptr,
                None,
            );
            CoTaskMemFree(Some(mix_ptr.cast()));
            init?;
            let capture: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            Ok(Self {
                client,
                capture,
                channels,
            })
        }
    }

    fn drain(&mut self, output: &mut Vec<f32>) -> Result<()> {
        // SAFETY: reads and releases each available loopback audio packet.
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let mut data = std::ptr::null_mut();
                let mut frames = 0_u32;
                let mut flags = 0_u32;
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let count =
                    usize::try_from(frames).expect("frame count fits usize") * self.channels;
                if data.is_null() || (flags & AUDCLNT_BUFFERFLAGS_SILENT.0.cast_unsigned()) != 0 {
                    output.extend(std::iter::repeat_n(0.0_f32, count));
                } else {
                    let slice = std::slice::from_raw_parts(data.cast::<f32>(), count);
                    output.extend_from_slice(slice);
                }
                self.capture.ReleaseBuffer(frames)?;
            }
        }
        Ok(())
    }
}

impl Drop for LoopbackCapture {
    fn drop(&mut self) {
        // SAFETY: stops owned loopback capture stream before dropping it.
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

fn rms(samples: &[f32]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let energy: f64 = samples
        .iter()
        .map(|&sample| f64::from(sample) * f64::from(sample))
        .sum();
    (energy / samples.len().to_f64().unwrap_or(1.0)).sqrt()
}

pub(super) fn check(sink_id: &str, source: &CaptureTarget) -> std::result::Result<(), AppError> {
    let mut host = HostedShare::default();
    let failed = host.start(std::slice::from_ref(source), SourceSize::new(640, 360))?;
    require(
        failed.is_empty(),
        "hosted share could not capture tone window",
    )?;

    let child_pid = host.child_pid().ok_or(AppError::AudioSmoke(
        "hosted share did not report child pid",
    ))?;
    let channel = host.audio_channel().ok_or(AppError::AudioSmoke(
        "hosted share did not expose audio channel",
    ))?;
    let desyncs_before = channel
        .block()
        .desync_count
        .load(std::sync::atomic::Ordering::Acquire);

    let mut audio = AudioShare::hosted(
        std::sync::Arc::clone(&channel),
        AudioRouting::CancelOnDevice(sink_id.to_owned()),
    )?;
    let problems = audio.follow(std::slice::from_ref(source))?;
    require(problems.is_empty(), "zero-sink audio follow failed")?;

    let lock_deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let status = audio.status()?;
        if status.is_zero_sink && status.is_locked && status.source_count == 1 && status.peak > 0.15
        {
            break;
        }
        require(
            Instant::now() < lock_deadline,
            "zero-sink phase cancellation did not lock with signal",
        )?;
        pump();
        thread::sleep(Duration::from_millis(20));
    }

    let mut discord_cap = LoopbackCapture::for_process(child_pid)?;
    let mut endpoint_cap = LoopbackCapture::for_endpoint(sink_id)?;

    let mut discard = Vec::new();
    thread::sleep(Duration::from_millis(120));
    discord_cap.drain(&mut discard)?;
    endpoint_cap.drain(&mut discard)?;

    let mut discord_samples = Vec::new();
    let mut endpoint_samples = Vec::new();
    let measure_until = Instant::now() + Duration::from_millis(900);
    while Instant::now() < measure_until {
        discord_cap.drain(&mut discord_samples)?;
        endpoint_cap.drain(&mut endpoint_samples)?;
        pump();
        thread::sleep(Duration::from_millis(10));
    }

    let discord_rms = rms(&discord_samples);
    let endpoint_rms = rms(&endpoint_samples);
    let desyncs = channel
        .block()
        .desync_count
        .load(std::sync::atomic::Ordering::Acquire)
        .saturating_sub(desyncs_before);
    require(
        desyncs == 0,
        "zero-sink phase cancellation experienced a desync during steady playback",
    )?;
    require(
        discord_rms > 0.10,
        "external process loopback on share host did not capture full-level zero-sink audio",
    )?;
    require(
        (endpoint_rms - 0.1768).abs() < 0.015,
        "zero-sink endpoint output deviated from original single source tone (echo bleed detected)",
    )?;

    writeln!(
        io::stdout().lock(),
        "zero-sink phase cancellation ok: Discord(child pid {})={discord_rms:.4} RMS, endpoint={endpoint_rms:.4} RMS, desyncs={desyncs}",
        child_pid.0,
    )?;

    audio.set_routing(AudioRouting::Off)?;
    let off_deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let mut quiet = Vec::new();
        discord_cap.drain(&mut quiet)?;
        if !quiet.is_empty() && rms(&quiet) < 0.001 {
            break;
        }
        require(
            Instant::now() < off_deadline,
            "switching audio routing off did not silence share host",
        )?;
        pump();
        thread::sleep(Duration::from_millis(20));
    }
    writeln!(io::stdout().lock(), "zero-sink live audio off toggle ok")?;

    audio.set_routing(AudioRouting::VirtualSink(sink_id.to_owned()))?;
    let direct_lock_deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let status = audio.status()?;
        if !status.is_zero_sink
            && status.is_locked
            && status.source_count == 1
            && status.peak > 0.15
        {
            break;
        }
        require(
            Instant::now() < direct_lock_deadline,
            "virtual-sink hosted audio did not lock with signal",
        )?;
        pump();
        thread::sleep(Duration::from_millis(20));
    }

    discard.clear();
    thread::sleep(Duration::from_millis(120));
    discord_cap.drain(&mut discard)?;

    let mut direct_samples = Vec::new();
    let direct_measure_until = Instant::now() + Duration::from_millis(900);
    while Instant::now() < direct_measure_until {
        discord_cap.drain(&mut direct_samples)?;
        pump();
        thread::sleep(Duration::from_millis(10));
    }
    let direct_rms = rms(&direct_samples);
    require(
        direct_rms > 0.10,
        "external process loopback on share host did not capture full-level virtual-sink audio",
    )?;
    writeln!(
        io::stdout().lock(),
        "virtual-sink hosted audio ok: Discord(child pid {})={direct_rms:.4} RMS",
        child_pid.0,
    )?;

    audio.set_routing(AudioRouting::Off)?;
    let direct_off_deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let mut quiet = Vec::new();
        discord_cap.drain(&mut quiet)?;
        if !quiet.is_empty() && rms(&quiet) < 0.001 {
            break;
        }
        require(
            Instant::now() < direct_off_deadline,
            "switching virtual-sink audio off did not silence share host",
        )?;
        pump();
        thread::sleep(Duration::from_millis(20));
    }

    drop(audio);

    // SAFETY: terminates only the smoke test's own share-host child process to verify crash detection.
    unsafe {
        let handle = OpenProcess(PROCESS_TERMINATE, false, child_pid.0)?;
        let terminated = TerminateProcess(handle, 1);
        let _ = CloseHandle(handle);
        terminated?;
    }
    let crash_deadline = Instant::now() + Duration::from_secs(3);
    let mut saw_crash = false;
    while Instant::now() < crash_deadline {
        if let Some(ShareEvent::Closed(Some(_))) = host.poll() {
            saw_crash = true;
            break;
        }
        pump();
        thread::sleep(Duration::from_millis(10));
    }
    require(
        saw_crash,
        "hosted share did not surface unexpected share-host termination",
    )?;
    require(
        host.poll().is_none(),
        "hosted share emitted duplicate closed events after share-host termination",
    )?;
    writeln!(io::stdout().lock(), "share host crash detection ok")?;

    host.stop();
    Ok(())
}
