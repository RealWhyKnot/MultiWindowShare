use crate::native::wide;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, E_FAIL, HANDLE, INVALID_HANDLE_VALUE, WAIT_FAILED, WAIT_OBJECT_0,
        },
        System::{
            Memory::{
                CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
                OpenFileMappingW, PAGE_READWRITE, UnmapViewOfFile,
            },
            Threading::{
                CreateEventW, EVENT_MODIFY_STATE, OpenEventW, SYNCHRONIZATION_ACCESS_RIGHTS,
                SetEvent, WaitForSingleObject,
            },
        },
    },
    core::{Error, GUID, PCWSTR, Result},
};

pub(crate) const RING_FRAMES: usize = 32_768;
pub(crate) const RING_MASK: usize = RING_FRAMES - 1;
const MAX_ENDPOINT_ID_BYTES: usize = 512;

pub(crate) const MODE_OFF: u32 = 0;
pub(crate) const MODE_CANCEL_PAIR: u32 = 1;
pub(crate) const MODE_DIRECT_CHILD: u32 = 2;

static SHM_COUNTER: AtomicU64 = AtomicU64::new(1);

#[repr(C)]
pub(crate) struct SharedAudioBlock {
    pub(crate) session_guid: [u8; 16],
    pub(crate) mode: AtomicU32,
    pub(crate) endpoint_generation: AtomicU32,
    pub(crate) endpoint_id_len: AtomicU32,
    pub(crate) endpoint_id_utf8: [u8; MAX_ENDPOINT_ID_BYTES],
    pub(crate) sample_rate: AtomicU32,
    pub(crate) period_frames: AtomicU32,
    pub(crate) sync_seq: AtomicU32,
    pub(crate) parent_sync_done: AtomicU32,
    pub(crate) child_sync_done: AtomicU32,
    pub(crate) parent_qpc: AtomicU64,
    pub(crate) child_qpc: AtomicU64,
    pub(crate) parent_pad_at_sync: AtomicU32,
    pub(crate) child_pad_at_sync: AtomicU32,
    pub(crate) start_frame: AtomicU64,
    pub(crate) locked_seq: AtomicU32,
    pub(crate) desync_count: AtomicU32,
    pub(crate) published_frame: AtomicU64,
    pub(crate) parent_heartbeat: AtomicU64,
    pub(crate) child_heartbeat: AtomicU64,
    pub(crate) child_ready_generation: AtomicU32,
    pub(crate) child_fault_code: AtomicU32,
    pub(crate) child_peak_bits: AtomicU32,
    pub(crate) stop: AtomicU32,
    pub(crate) ring: [[f32; 2]; RING_FRAMES],
}

pub struct SharedAudioChannel {
    name: String,
    mapping: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    data_ready: HANDLE,
}

// SAFETY: SharedAudioChannel wraps Win32 kernel handles and an immutable base view pointer whose fields use atomics or write-once ring frames.
unsafe impl Send for SharedAudioChannel {}
// SAFETY: SharedAudioChannel coordinates cross-thread and cross-process access via atomic acquire/release fences and kernel events.
unsafe impl Sync for SharedAudioChannel {}

impl SharedAudioChannel {
    pub(crate) fn create() -> Result<Self> {
        let sequence = SHM_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let name = format!("Local\\MwsAudio_{pid}_{sequence}");
        let event_name = format!("{name}_Ready");
        let wide_shm = wide(&name);
        let wide_event = wide(&event_name);
        let size =
            u32::try_from(size_of::<SharedAudioBlock>()).expect("SharedAudioBlock size fits u32");

        // SAFETY: creates a uniquely named shared memory mapping and auto-reset event owned by this channel until Drop.
        unsafe {
            let mapping = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                size,
                PCWSTR(wide_shm.as_ptr()),
            )?;
            let view = MapViewOfFile(
                mapping,
                FILE_MAP_ALL_ACCESS,
                0,
                0,
                size_of::<SharedAudioBlock>(),
            );
            if view.Value.is_null() {
                let error = Error::from_thread();
                let _ = CloseHandle(mapping);
                return Err(error);
            }
            std::ptr::write_bytes(view.Value.cast::<u8>(), 0, size_of::<SharedAudioBlock>());
            let data_ready = match CreateEventW(None, false, false, PCWSTR(wide_event.as_ptr())) {
                Ok(handle) => handle,
                Err(error) => {
                    let _ = UnmapViewOfFile(view);
                    let _ = CloseHandle(mapping);
                    return Err(error);
                }
            };
            let guid_value = 0x63d9_a41b_8e52_4c70_9f31_7a80_5c2e_0000_u128
                ^ (u128::from(pid) << 32)
                ^ u128::from(sequence);
            let block = &mut *view.Value.cast::<SharedAudioBlock>();
            block.session_guid = guid_value.to_le_bytes();
            Ok(Self {
                name,
                mapping,
                view,
                data_ready,
            })
        }
    }

    pub(crate) fn open(name: &str) -> Result<Self> {
        let event_name = format!("{name}_Ready");
        let wide_shm = wide(name);
        let wide_event = wide(&event_name);
        // SAFETY: opens the parent-created shared memory mapping and event by exact name.
        unsafe {
            let mapping =
                OpenFileMappingW(FILE_MAP_ALL_ACCESS.0, false, PCWSTR(wide_shm.as_ptr()))?;
            let view = MapViewOfFile(
                mapping,
                FILE_MAP_ALL_ACCESS,
                0,
                0,
                size_of::<SharedAudioBlock>(),
            );
            if view.Value.is_null() {
                let error = Error::from_thread();
                let _ = CloseHandle(mapping);
                return Err(error);
            }
            let access = SYNCHRONIZATION_ACCESS_RIGHTS(EVENT_MODIFY_STATE.0 | 0x0010_0000);
            let data_ready = match OpenEventW(access, false, PCWSTR(wide_event.as_ptr())) {
                Ok(handle) => handle,
                Err(error) => {
                    let _ = UnmapViewOfFile(view);
                    let _ = CloseHandle(mapping);
                    return Err(error);
                }
            };
            Ok(Self {
                name: name.to_owned(),
                mapping,
                view,
                data_ready,
            })
        }
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn block(&self) -> &SharedAudioBlock {
        // SAFETY: view stays mapped for the lifetime of SharedAudioChannel and is aligned to SharedAudioBlock.
        unsafe { &*self.view.Value.cast::<SharedAudioBlock>() }
    }

    pub(crate) fn session_guid(&self) -> GUID {
        GUID::from_u128(u128::from_le_bytes(self.block().session_guid))
    }

    pub(crate) fn configure_endpoint(
        &self,
        endpoint_id: &str,
        mode: u32,
        sample_rate: u32,
        period_frames: u32,
    ) -> Result<u32> {
        let bytes = endpoint_id.as_bytes();
        if bytes.len() > MAX_ENDPOINT_ID_BYTES {
            return Err(Error::new(
                E_FAIL,
                "audio endpoint id exceeds shared buffer",
            ));
        }
        let block = self.block();
        block.locked_seq.store(0, Ordering::Release);
        block.mode.store(MODE_OFF, Ordering::Release);
        // SAFETY: endpoint_id_utf8 is mutated only by the parent while child waits for endpoint_generation to advance.
        unsafe {
            let dst = std::ptr::from_ref(&block.endpoint_id_utf8)
                .cast_mut()
                .cast::<u8>();
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
        }
        block.endpoint_id_len.store(
            u32::try_from(bytes.len()).expect("validated endpoint id length fits u32"),
            Ordering::Relaxed,
        );
        block.sample_rate.store(sample_rate, Ordering::Relaxed);
        block.period_frames.store(period_frames, Ordering::Relaxed);
        block.published_frame.store(0, Ordering::Release);
        block.start_frame.store(0, Ordering::Release);
        block.child_fault_code.store(0, Ordering::Release);
        block.mode.store(mode, Ordering::Release);
        let next = block.endpoint_generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.signal_data_ready();
        Ok(next)
    }

    pub(crate) fn set_off(&self) {
        let block = self.block();
        block.locked_seq.store(0, Ordering::Release);
        block.mode.store(MODE_OFF, Ordering::Release);
        block.endpoint_generation.fetch_add(1, Ordering::AcqRel);
        self.signal_data_ready();
    }

    pub(crate) fn read_endpoint(&self) -> (u32, u32, u32, String) {
        let block = self.block();
        let generation = block.endpoint_generation.load(Ordering::Acquire);
        let mode = block.mode.load(Ordering::Acquire);
        let rate = block.sample_rate.load(Ordering::Acquire);
        let length = usize::try_from(block.endpoint_id_len.load(Ordering::Acquire))
            .unwrap_or(0)
            .min(MAX_ENDPOINT_ID_BYTES);
        let id = String::from_utf8_lossy(&block.endpoint_id_utf8[..length]).into_owned();
        (generation, mode, rate, id)
    }

    pub(crate) fn write_ring_frame(&self, frame: u64, sample: [f32; 2]) {
        let slot = usize::try_from(
            frame & u64::try_from(RING_MASK).expect("ring buffer mask constant fits in u64"),
        )
        .expect("masked ring slot fits usize");
        let block = self.block();
        // SAFETY: only the single parent producer writes to slot before advancing published_frame with Release ordering.
        unsafe {
            let base = std::ptr::from_ref(&block.ring)
                .cast_mut()
                .cast::<[f32; 2]>();
            base.add(slot).write(sample);
        }
    }

    pub(crate) fn read_ring_frame(&self, frame: u64) -> [f32; 2] {
        let slot = usize::try_from(
            frame & u64::try_from(RING_MASK).expect("ring buffer mask constant fits in u64"),
        )
        .expect("masked ring slot fits usize");
        let block = self.block();
        // SAFETY: callers only read slots below published_frame after an Acquire load of published_frame.
        unsafe {
            let base = std::ptr::from_ref(&block.ring).cast::<[f32; 2]>();
            base.add(slot).read()
        }
    }

    pub(crate) fn signal_data_ready(&self) {
        // SAFETY: data_ready is an owned Win32 event handle kept alive until Drop.
        unsafe {
            let _ = SetEvent(self.data_ready);
        }
    }

    pub(crate) fn wait_data_ready(&self, timeout_ms: u32) -> bool {
        // SAFETY: data_ready is an owned Win32 event handle kept alive until Drop.
        let status = unsafe { WaitForSingleObject(self.data_ready, timeout_ms) };
        status == WAIT_OBJECT_0 || status != WAIT_FAILED
    }

    pub(crate) fn record_child_peak(&self, peak: f32) {
        let block = self.block();
        let mut current = block.child_peak_bits.load(Ordering::Relaxed);
        loop {
            let existing = f32::from_bits(current);
            if peak <= existing {
                break;
            }
            match block.child_peak_bits.compare_exchange_weak(
                current,
                peak.to_bits(),
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(actual) => current = actual,
            }
        }
    }

    pub(crate) fn take_child_peak(&self) -> f32 {
        f32::from_bits(self.block().child_peak_bits.swap(0, Ordering::Relaxed))
    }

    pub(crate) fn request_stop(&self) {
        self.block().stop.store(1, Ordering::Release);
        self.signal_data_ready();
    }

    pub(crate) fn is_stopped(&self) -> bool {
        self.block().stop.load(Ordering::Acquire) != 0
    }
}

impl Drop for SharedAudioChannel {
    fn drop(&mut self) {
        // SAFETY: all handles and mapped view were created or opened by this instance and released once.
        unsafe {
            let _ = UnmapViewOfFile(self.view);
            let _ = CloseHandle(self.mapping);
            let _ = CloseHandle(self.data_ready);
        }
    }
}
