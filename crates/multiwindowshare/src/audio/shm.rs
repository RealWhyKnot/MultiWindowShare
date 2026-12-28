use std::{
    collections::hash_map::RandomState,
    hash::{BuildHasher, Hasher},
    sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering, fence},
};
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, DUPLICATE_CLOSE_SOURCE, DUPLICATE_HANDLE_OPTIONS, DuplicateHandle, E_FAIL,
            E_INVALIDARG, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
        },
        System::{
            Memory::{
                CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
                PAGE_READWRITE, UnmapViewOfFile,
            },
            Threading::{
                CreateEventW, EVENT_MODIFY_STATE, GetCurrentProcess, SetEvent, WaitForSingleObject,
            },
        },
    },
    core::{Error, GUID, PCWSTR, Result},
};

pub(crate) const RING_FRAMES: usize = 32_768;
pub(crate) const RING_MASK: usize = RING_FRAMES - 1;
const MAX_ENDPOINT_ID_BYTES: usize = 512;
const EVENT_SYNCHRONIZE: u32 = 0x0010_0000;

pub(crate) const MODE_OFF: u32 = 0;
pub(crate) const MODE_CANCEL_PAIR: u32 = 1;
pub(crate) const MODE_DIRECT_CHILD: u32 = 2;

static SHM_COUNTER: AtomicU64 = AtomicU64::new(1);

#[repr(C)]
pub(crate) struct SharedAudioBlock {
    pub(crate) session_guid: [u8; 16],
    pub(crate) mode: AtomicU32,
    pub(crate) endpoint_seq: AtomicU32,
    pub(crate) endpoint_generation: AtomicU32,
    pub(crate) endpoint_id_len: AtomicU32,
    pub(crate) endpoint_id_utf8: [AtomicU8; MAX_ENDPOINT_ID_BYTES],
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
    pub(crate) child_consumed_frame: AtomicU64,
    pub(crate) parent_heartbeat: AtomicU64,
    pub(crate) child_heartbeat: AtomicU64,
    pub(crate) child_ready_generation: AtomicU32,
    pub(crate) child_fault_code: AtomicU32,
    pub(crate) child_peak_bits: AtomicU32,
    pub(crate) stop: AtomicU32,
    pub(crate) ring: [[AtomicU32; 2]; RING_FRAMES],
}

pub struct SharedAudioChannel {
    mapping: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    data_ready: HANDLE,
}

// SAFETY: SharedAudioChannel wraps owned unnamed Win32 kernel handles and an immutable base view whose mutable fields are all atomics.
unsafe impl Send for SharedAudioChannel {}
// SAFETY: SharedAudioChannel coordinates cross-thread and cross-process access via atomic operations, seqlocks, and a kernel event.
unsafe impl Sync for SharedAudioChannel {}

impl SharedAudioChannel {
    pub(crate) fn create() -> Result<Self> {
        let sequence = SHM_COUNTER.fetch_add(1, Ordering::Relaxed);
        let size =
            u32::try_from(size_of::<SharedAudioBlock>()).expect("SharedAudioBlock size fits u32");

        // SAFETY: creates an unnamed private file mapping and unnamed auto-reset event owned until Drop.
        unsafe {
            let mapping = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                size,
                PCWSTR::null(),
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
            let data_ready = match CreateEventW(None, false, false, PCWSTR::null()) {
                Ok(handle) => handle,
                Err(error) => {
                    let _ = UnmapViewOfFile(view);
                    let _ = CloseHandle(mapping);
                    return Err(error);
                }
            };
            let block = &mut *view.Value.cast::<SharedAudioBlock>();
            block.session_guid = random_session_guid(sequence);
            Ok(Self {
                mapping,
                view,
                data_ready,
            })
        }
    }

    pub(crate) fn duplicate_for_process(&self, target_process: HANDLE) -> Result<(usize, usize)> {
        // SAFETY: self holds valid kernel handles and target_process is a live child process handle.
        unsafe {
            let current = GetCurrentProcess();
            let mut duplicated_mapping = HANDLE::default();
            DuplicateHandle(
                current,
                self.mapping,
                target_process,
                &mut duplicated_mapping,
                FILE_MAP_ALL_ACCESS.0,
                false,
                DUPLICATE_HANDLE_OPTIONS(0),
            )?;
            let mut duplicated_event = HANDLE::default();
            if let Err(error) = DuplicateHandle(
                current,
                self.data_ready,
                target_process,
                &mut duplicated_event,
                EVENT_MODIFY_STATE.0 | EVENT_SYNCHRONIZE,
                false,
                DUPLICATE_HANDLE_OPTIONS(0),
            ) {
                let mut ignored = HANDLE::default();
                let _ = DuplicateHandle(
                    target_process,
                    duplicated_mapping,
                    HANDLE::default(),
                    &mut ignored,
                    0,
                    false,
                    DUPLICATE_CLOSE_SOURCE,
                );
                return Err(error);
            }
            Ok((
                duplicated_mapping.0.expose_provenance(),
                duplicated_event.0.expose_provenance(),
            ))
        }
    }

    pub(crate) fn from_duplicated_handles(mapping_raw: usize, event_raw: usize) -> Result<Self> {
        if mapping_raw == 0 || event_raw == 0 {
            return Err(Error::from_hresult(E_INVALIDARG));
        }
        let mapping = HANDLE(std::ptr::with_exposed_provenance_mut(mapping_raw));
        let data_ready = HANDLE(std::ptr::with_exposed_provenance_mut(event_raw));
        // SAFETY: mapping and data_ready were duplicated into this process by the parent and are owned by this value.
        unsafe {
            let view = MapViewOfFile(
                mapping,
                FILE_MAP_ALL_ACCESS,
                0,
                0,
                size_of::<SharedAudioBlock>(),
            );
            if view.Value.is_null() {
                let error = Error::from_thread();
                let _ = CloseHandle(data_ready);
                let _ = CloseHandle(mapping);
                return Err(error);
            }
            Ok(Self {
                mapping,
                view,
                data_ready,
            })
        }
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
        block.endpoint_seq.fetch_add(1, Ordering::AcqRel);
        block.mode.store(MODE_OFF, Ordering::Relaxed);
        for (slot, &byte) in block.endpoint_id_utf8.iter().zip(bytes) {
            slot.store(byte, Ordering::Relaxed);
        }
        block.endpoint_id_len.store(
            u32::try_from(bytes.len()).expect("validated endpoint id length fits u32"),
            Ordering::Relaxed,
        );
        block.sample_rate.store(sample_rate, Ordering::Relaxed);
        block.period_frames.store(period_frames, Ordering::Relaxed);
        block.sync_seq.store(0, Ordering::Relaxed);
        block.parent_sync_done.store(0, Ordering::Relaxed);
        block.child_sync_done.store(0, Ordering::Relaxed);
        block.parent_qpc.store(0, Ordering::Relaxed);
        block.child_qpc.store(0, Ordering::Relaxed);
        block.parent_pad_at_sync.store(0, Ordering::Relaxed);
        block.child_pad_at_sync.store(0, Ordering::Relaxed);
        block.published_frame.store(0, Ordering::Relaxed);
        block.child_consumed_frame.store(0, Ordering::Relaxed);
        block.start_frame.store(0, Ordering::Relaxed);
        block.child_fault_code.store(0, Ordering::Relaxed);
        block.mode.store(mode, Ordering::Relaxed);
        let next = block.endpoint_generation.fetch_add(1, Ordering::Relaxed) + 1;
        block.endpoint_seq.fetch_add(1, Ordering::Release);
        self.signal_data_ready();
        Ok(next)
    }

    pub(crate) fn set_off(&self) {
        let block = self.block();
        block.locked_seq.store(0, Ordering::Release);
        block.endpoint_seq.fetch_add(1, Ordering::AcqRel);
        block.mode.store(MODE_OFF, Ordering::Relaxed);
        block.sync_seq.store(0, Ordering::Relaxed);
        block.child_consumed_frame.store(0, Ordering::Relaxed);
        block.endpoint_generation.fetch_add(1, Ordering::Relaxed);
        block.endpoint_seq.fetch_add(1, Ordering::Release);
        self.signal_data_ready();
    }

    pub(crate) fn read_endpoint(&self) -> Option<(u32, u32, u32, String)> {
        let block = self.block();
        let mut buffer = [0_u8; MAX_ENDPOINT_ID_BYTES];
        for attempt in 0..64 {
            let before = block.endpoint_seq.load(Ordering::Acquire);
            if before & 1 != 0 {
                if attempt >= 16 {
                    std::thread::yield_now();
                } else {
                    std::hint::spin_loop();
                }
                continue;
            }
            let generation = block.endpoint_generation.load(Ordering::Relaxed);
            let mode = block.mode.load(Ordering::Relaxed);
            let rate = block.sample_rate.load(Ordering::Relaxed);
            let length = usize::try_from(block.endpoint_id_len.load(Ordering::Relaxed))
                .unwrap_or(0)
                .min(MAX_ENDPOINT_ID_BYTES);
            for (dst, src) in buffer[..length].iter_mut().zip(&block.endpoint_id_utf8) {
                *dst = src.load(Ordering::Relaxed);
            }
            fence(Ordering::Acquire);
            if block.endpoint_seq.load(Ordering::Acquire) == before {
                let id = String::from_utf8_lossy(&buffer[..length]).into_owned();
                return Some((generation, mode, rate, id));
            }
            std::hint::spin_loop();
        }
        None
    }

    pub(crate) fn write_ring_frame(&self, frame: u64, sample: [f32; 2]) {
        let slot = usize::try_from(
            frame & u64::try_from(RING_MASK).expect("ring buffer mask constant fits in u64"),
        )
        .expect("masked ring slot fits usize");
        let cell = &self.block().ring[slot];
        cell[0].store(sample[0].to_bits(), Ordering::Relaxed);
        cell[1].store(sample[1].to_bits(), Ordering::Relaxed);
    }

    pub(crate) fn read_ring_frame(&self, frame: u64) -> [f32; 2] {
        let slot = usize::try_from(
            frame & u64::try_from(RING_MASK).expect("ring buffer mask constant fits in u64"),
        )
        .expect("masked ring slot fits usize");
        let cell = &self.block().ring[slot];
        [
            f32::from_bits(cell[0].load(Ordering::Relaxed)),
            f32::from_bits(cell[1].load(Ordering::Relaxed)),
        ]
    }

    pub(crate) fn signal_data_ready(&self) {
        // SAFETY: data_ready is an owned Win32 event handle kept alive until Drop.
        unsafe {
            let _ = SetEvent(self.data_ready);
        }
    }

    pub(crate) fn wait_data_ready(&self, timeout_ms: u32) -> bool {
        // SAFETY: data_ready is an owned Win32 event handle kept alive until Drop.
        unsafe { WaitForSingleObject(self.data_ready, timeout_ms) == WAIT_OBJECT_0 }
    }

    pub(crate) fn record_child_fault(&self, code: u32) {
        if code != 0 {
            let _ = self.block().child_fault_code.compare_exchange(
                0,
                code,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
        }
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
        // SAFETY: all handles and mapped view were created or duplicated for this instance and released once.
        unsafe {
            let _ = UnmapViewOfFile(self.view);
            let _ = CloseHandle(self.mapping);
            let _ = CloseHandle(self.data_ready);
        }
    }
}

fn random_session_guid(sequence: u64) -> [u8; 16] {
    let mut first = RandomState::new().build_hasher();
    first.write_u32(std::process::id());
    first.write_u64(sequence);
    let low = first.finish();
    let mut second = RandomState::new().build_hasher();
    second.write_u64(low);
    second.write_u64(sequence.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    let high = second.finish();
    let mut bytes = ((u128::from(high) << 64) | u128::from(low)).to_le_bytes();
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes
}
