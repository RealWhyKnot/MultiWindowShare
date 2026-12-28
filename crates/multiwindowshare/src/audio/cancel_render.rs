use super::{
    endpoints,
    event::Event,
    shm::{MODE_CANCEL_PAIR, MODE_DIRECT_CHILD, MODE_OFF, RING_FRAMES, SharedAudioChannel},
};
use crate::video::Apartment;
use multiwindowshare_core::cancel_sync::{RenderPolarity, write_frame_channels};
use num_traits::ToPrimitive;
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Media::Audio::*,
        System::{
            Com::{CLSCTX_ALL, CoTaskMemFree},
            Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL},
        },
    },
    core::{GUID, Interface, Result},
};

const BUFFER_DURATION_HNS: i64 = 600_000;
const CHILD_WAIT_DEADLINE: Duration = Duration::from_millis(15);
const PEER_STALE_TIMEOUT: Duration = Duration::from_millis(150);

pub(super) struct NativeRenderStream {
    client: IAudioClient,
    render: IAudioRenderClient,
    clock: IAudioClock,
    event: Event,
    buffer_frames: u32,
    period_frames: u32,
    channels: usize,
    sample_rate: u32,
    device_name: String,
    device_id: String,
}

impl NativeRenderStream {
    pub(super) fn open(device_id: &str, session_guid: &GUID) -> Result<Self> {
        let device = endpoints::device(device_id)?;
        let resolved_id = endpoints::device_id(&device)?;
        let device_name = endpoints::name(&device)?;
        let event = Event::new()?;
        // SAFETY: activates and initializes a shared-mode WASAPI render client on the endpoint's exact native mix format.
        unsafe {
            let client2: IAudioClient2 = device.Activate(CLSCTX_ALL, None)?;
            let properties = AudioClientProperties {
                cbSize: u32::try_from(size_of::<AudioClientProperties>())
                    .expect("AudioClientProperties size fits u32"),
                bIsOffload: false.into(),
                eCategory: AudioCategory_Media,
                Options: AUDCLNT_STREAMOPTIONS_RAW,
            };
            if let Err(error) = client2.SetClientProperties(&properties) {
                tracing::debug!(%error, device = %device_name, "RAW audio mode unsupported; using default shared mode");
            }
            let mix_ptr = client2.GetMixFormat()?;
            let channels = usize::from((*mix_ptr).nChannels);
            let sample_rate = (*mix_ptr).nSamplesPerSec;
            let client: IAudioClient = client2.cast()?;
            let init = client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_NOPERSIST,
                BUFFER_DURATION_HNS,
                0,
                mix_ptr,
                Some(std::ptr::from_ref(session_guid)),
            );
            CoTaskMemFree(Some(mix_ptr.cast()));
            init?;

            let mut default_period = 0_i64;
            let mut minimum_period = 0_i64;
            let _ = client.GetDevicePeriod(Some(&mut default_period), Some(&mut minimum_period));
            let period_frames = period_hns_to_frames(default_period, sample_rate);

            client.SetEventHandle(event.handle())?;
            let buffer_frames = client.GetBufferSize()?;
            let render: IAudioRenderClient = client.GetService()?;
            let clock: IAudioClock = client.GetService()?;
            if let Ok(volume) = client.GetService::<ISimpleAudioVolume>() {
                let _ = volume.SetMute(false, &GUID::zeroed());
                let _ = volume.SetMasterVolume(1.0, &GUID::zeroed());
            }
            let _ = render.GetBuffer(buffer_frames)?;
            render.ReleaseBuffer(buffer_frames, AUDCLNT_BUFFERFLAGS_SILENT.0.cast_unsigned())?;
            client.Start()?;
            Ok(Self {
                client,
                render,
                clock,
                event,
                buffer_frames,
                period_frames,
                channels,
                sample_rate,
                device_name,
                device_id: resolved_id,
            })
        }
    }

    pub(super) fn buffer_frames(&self) -> u32 {
        self.buffer_frames
    }

    pub(super) fn period_frames(&self) -> u32 {
        self.period_frames
    }

    pub(super) fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub(super) fn device_name(&self) -> &str {
        &self.device_name
    }

    pub(super) fn device_id(&self) -> &str {
        &self.device_id
    }

    pub(super) fn padding(&self) -> Result<u32> {
        // SAFETY: queries current padding on this owned active WASAPI client.
        unsafe { self.client.GetCurrentPadding() }
    }

    pub(super) fn clock_qpc(&self) -> Result<u64> {
        let mut position = 0_u64;
        let mut qpc = 0_u64;
        // SAFETY: queries owned IAudioClock into initialized output locations.
        unsafe {
            self.clock.GetPosition(&mut position, Some(&mut qpc))?;
        }
        Ok(qpc)
    }

    pub(super) fn wait(&self, duration: Duration) -> Result<()> {
        self.event.wait(duration)
    }

    pub(super) fn write_frames(
        &mut self,
        frames: u32,
        polarity: RenderPolarity,
        mut next_sample: impl FnMut(usize) -> [f32; 2],
    ) -> Result<f32> {
        if frames == 0 {
            return Ok(0.0);
        }
        let frame_count = usize::try_from(frames).expect("u32 fits usize on Windows x64");
        let channels = self.channels;
        let mut peak = 0.0_f32;
        // SAFETY: GetBuffer acquires exactly `frames` frames of `channels` f32 samples and releases them once.
        unsafe {
            let ptr = self.render.GetBuffer(frames)?.cast::<f32>();
            let slice = std::slice::from_raw_parts_mut(ptr, frame_count * channels);
            for index in 0..frame_count {
                let sample = next_sample(index);
                peak = peak.max(sample[0].abs()).max(sample[1].abs());
                let dst = &mut slice[index * channels..(index + 1) * channels];
                write_frame_channels(sample[0], sample[1], polarity, dst);
            }
            self.render.ReleaseBuffer(frames, 0)?;
        }
        Ok(peak)
    }

    pub(super) fn write_silence(&mut self, frames: u32) -> Result<()> {
        if frames == 0 {
            return Ok(());
        }
        // SAFETY: marks acquired frames silent and releases the exact requested count.
        unsafe {
            let _ = self.render.GetBuffer(frames)?;
            self.render
                .ReleaseBuffer(frames, AUDCLNT_BUFFERFLAGS_SILENT.0.cast_unsigned())?;
        }
        Ok(())
    }
}

impl Drop for NativeRenderStream {
    fn drop(&mut self) {
        // SAFETY: stops owned render stream before dropping its services and event.
        unsafe {
            if let Err(error) = self.client.Stop() {
                tracing::debug!(%error, "Could not stop native audio render stream");
            }
        }
    }
}

fn period_hns_to_frames(period_hns: i64, sample_rate: u32) -> u32 {
    if period_hns <= 0 {
        return (sample_rate / 100).max(1);
    }
    let frames = (period_hns.to_f64().unwrap_or(100_000.0) * f64::from(sample_rate) / 10_000_000.0)
        .round()
        .to_u32()
        .unwrap_or(480);
    frames.max(1)
}

pub(super) fn raise_audio_thread_priority() {
    // SAFETY: raises priority of only the current dedicated audio worker thread.
    unsafe {
        if let Err(error) = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) {
            tracing::debug!(%error, "Could not raise audio thread priority");
        }
    }
}

pub(crate) fn run_child_audio_loop(channel: &SharedAudioChannel) {
    let _apartment = match Apartment::new() {
        Ok(apartment) => apartment,
        Err(error) => {
            tracing::error!(%error, "Child audio thread could not initialize COM");
            channel.record_child_fault(error.code().0.cast_unsigned());
            return;
        }
    };
    raise_audio_thread_priority();

    let session_guid = channel.session_guid();
    let mut active_generation = 0_u32;
    let mut active_mode = MODE_OFF;
    let mut stream: Option<NativeRenderStream> = None;
    let mut total_written = 0_u64;
    let mut origin: Option<u64> = None;
    let mut seen_sync = 0_u32;
    let mut lock_desync = 0_u32;
    let mut direct_cursor = 0_u64;
    let mut last_parent_hb = 0_u64;
    let mut last_parent_seen = Instant::now();

    while !channel.is_stopped() {
        let block = channel.block();
        block.child_heartbeat.fetch_add(1, Ordering::Relaxed);
        let parent_hb = block.parent_heartbeat.load(Ordering::Relaxed);
        if parent_hb != last_parent_hb {
            last_parent_hb = parent_hb;
            last_parent_seen = Instant::now();
        }
        let parent_alive = last_parent_hb > 0 && last_parent_seen.elapsed() <= PEER_STALE_TIMEOUT;

        let Some((generation, mode, _rate, endpoint_id)) = channel.read_endpoint() else {
            let _ = channel.wait_data_ready(5);
            continue;
        };
        if generation != active_generation || mode != active_mode {
            stream = None;
            origin = None;
            seen_sync = 0;
            direct_cursor = 0;
            active_generation = generation;
            active_mode = mode;
            if mode != MODE_OFF && !endpoint_id.is_empty() {
                match NativeRenderStream::open(&endpoint_id, &session_guid) {
                    Ok(opened) => {
                        total_written = u64::from(opened.buffer_frames());
                        stream = Some(opened);
                        block.child_fault_code.store(0, Ordering::Release);
                        block
                            .child_ready_generation
                            .store(generation, Ordering::Release);
                    }
                    Err(error) => {
                        block
                            .child_fault_code
                            .store(error.code().0.cast_unsigned(), Ordering::Release);
                        tracing::debug!(%error, endpoint_id, "Child audio stream open failed");
                    }
                }
            }
        }

        let Some(render) = &mut stream else {
            let _ = channel.wait_data_ready(20);
            continue;
        };

        let result = match active_mode {
            MODE_CANCEL_PAIR => step_child_cancel(
                channel,
                render,
                &mut total_written,
                &mut origin,
                &mut seen_sync,
                &mut lock_desync,
                parent_alive,
            ),
            MODE_DIRECT_CHILD => step_child_direct(channel, render, &mut direct_cursor),
            _ => {
                stream = None;
                Ok(())
            }
        };

        if let Err(error) = result {
            tracing::debug!(%error, "Child audio render faulted");
            block
                .child_fault_code
                .store(error.code().0.cast_unsigned(), Ordering::Release);
            block.desync_count.fetch_add(1, Ordering::AcqRel);
            stream = None;
            origin = None;
        }
    }
}

fn step_child_cancel(
    channel: &SharedAudioChannel,
    render: &mut NativeRenderStream,
    total_written: &mut u64,
    origin: &mut Option<u64>,
    seen_sync: &mut u32,
    lock_desync: &mut u32,
    parent_alive: bool,
) -> Result<()> {
    render.wait(Duration::from_millis(30))?;
    if channel.is_stopped() {
        return Ok(());
    }
    let block = channel.block();
    let pad = render.padding()?;
    let current_desync = block.desync_count.load(Ordering::Acquire);
    let locked_seq = block.locked_seq.load(Ordering::Acquire);
    let is_locked = locked_seq != 0 && locked_seq == *seen_sync && current_desync == *lock_desync;

    if pad == 0 && is_locked {
        block.desync_count.fetch_add(1, Ordering::AcqRel);
        render.write_silence(render.buffer_frames())?;
        *total_written += u64::from(render.buffer_frames());
        return Ok(());
    }

    let req_sync = block.sync_seq.load(Ordering::Acquire);
    if req_sync != 0 && req_sync != *seen_sync {
        *seen_sync = req_sync;
        *lock_desync = block.desync_count.load(Ordering::Acquire);
        let qpc = render.clock_qpc()?;
        *origin = Some(total_written.saturating_sub(u64::from(pad)));
        block.child_qpc.store(qpc, Ordering::Relaxed);
        block.child_pad_at_sync.store(pad, Ordering::Relaxed);
        block.child_sync_done.store(req_sync, Ordering::Release);
    }

    let avail = render.buffer_frames().saturating_sub(pad);
    if avail == 0 {
        return Ok(());
    }

    let locked_now = block.locked_seq.load(Ordering::Acquire);
    let desync_now = block.desync_count.load(Ordering::Acquire);

    let Some(base) = *origin else {
        render.write_silence(avail)?;
        *total_written += u64::from(avail);
        return Ok(());
    };
    if locked_now == 0 || locked_now != *seen_sync || desync_now != *lock_desync || !parent_alive {
        render.write_silence(avail)?;
        *total_written += u64::from(avail);
        return Ok(());
    }

    let start_frame = block.start_frame.load(Ordering::Acquire);
    let first_t = total_written.saturating_sub(base);
    let end_t = first_t + u64::from(avail);

    if end_t > start_frame {
        let wait_deadline = Instant::now() + CHILD_WAIT_DEADLINE;
        while block.published_frame.load(Ordering::Acquire) < end_t {
            if channel.is_stopped()
                || block.mode.load(Ordering::Acquire) != MODE_CANCEL_PAIR
                || block.locked_seq.load(Ordering::Acquire) != *seen_sync
                || block.desync_count.load(Ordering::Acquire) != *lock_desync
                || Instant::now() >= wait_deadline
            {
                block.desync_count.fetch_add(1, Ordering::AcqRel);
                render.write_silence(avail)?;
                *total_written += u64::from(avail);
                return Ok(());
            }
            let _ = channel.wait_data_ready(2);
        }
        let published = block.published_frame.load(Ordering::Acquire);
        let ring_capacity = u64::try_from(RING_FRAMES).expect("ring buffer frames fit in u64");
        if published.saturating_sub(first_t) >= ring_capacity {
            block.desync_count.fetch_add(1, Ordering::AcqRel);
            render.write_silence(avail)?;
            *total_written += u64::from(avail);
            return Ok(());
        }
    }

    let peak = render.write_frames(avail, RenderPolarity::Positive, |index| {
        let frame = first_t + u64::try_from(index).expect("frame offset index fits in u64");
        if frame < start_frame {
            [0.0, 0.0]
        } else {
            channel.read_ring_frame(frame)
        }
    })?;
    channel.record_child_peak(peak);
    *total_written += u64::from(avail);
    Ok(())
}

fn step_child_direct(
    channel: &SharedAudioChannel,
    render: &mut NativeRenderStream,
    cursor: &mut u64,
) -> Result<()> {
    render.wait(Duration::from_millis(30))?;
    if channel.is_stopped() {
        return Ok(());
    }
    let pad = render.padding()?;
    let avail = render.buffer_frames().saturating_sub(pad);
    if avail == 0 {
        return Ok(());
    }
    let published = channel.block().published_frame.load(Ordering::Acquire);
    let avail_u64 = u64::from(avail);
    let ring_capacity = u64::try_from(RING_FRAMES).expect("ring buffer frames fit in u64");
    let max_lag = u64::from(render.period_frames())
        .saturating_mul(6)
        .min(ring_capacity / 2);
    if *cursor == 0 || published.saturating_sub(*cursor) > max_lag {
        *cursor = published.saturating_sub(avail_u64);
    }
    let start_cursor = *cursor;
    let peak = render.write_frames(avail, RenderPolarity::Positive, |index| {
        let frame = start_cursor + u64::try_from(index).expect("frame offset index fits in u64");
        if frame < published {
            channel.read_ring_frame(frame)
        } else {
            [0.0, 0.0]
        }
    })?;
    *cursor = start_cursor.saturating_add(avail_u64).min(published);
    channel
        .block()
        .child_consumed_frame
        .store(*cursor, Ordering::Release);
    channel.record_child_peak(peak);
    Ok(())
}
