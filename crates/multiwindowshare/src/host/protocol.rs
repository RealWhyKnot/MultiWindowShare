use crate::native::{WindowId, enumeration::CaptureTarget};
use multiwindowshare_core::grid_layout::SourceSize;
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::HWND;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct WireTarget {
    pub(crate) window: usize,
    pub(crate) title: String,
}

impl From<&CaptureTarget> for WireTarget {
    fn from(target: &CaptureTarget) -> Self {
        Self {
            window: target.window.value(),
            title: target.title.clone(),
        }
    }
}

impl From<WireTarget> for CaptureTarget {
    fn from(wire: WireTarget) -> Self {
        Self {
            window: WindowId::from_handle(HWND(std::ptr::with_exposed_provenance_mut(wire.window))),
            title: wire.title,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(crate) struct WireSize {
    pub(crate) width: i32,
    pub(crate) height: i32,
}

impl From<SourceSize> for WireSize {
    fn from(size: SourceSize) -> Self {
        Self {
            width: size.width,
            height: size.height,
        }
    }
}

impl From<WireSize> for SourceSize {
    fn from(size: WireSize) -> Self {
        Self::new(size.width, size.height)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type")]
pub(crate) enum HostCommand {
    Start {
        shm_mapping: usize,
        shm_event: usize,
        sources: Vec<WireTarget>,
        canvas: WireSize,
    },
    ReplaceSources {
        id: u64,
        sources: Vec<WireTarget>,
    },
    SetCanvas {
        canvas: WireSize,
    },
    RequestRebuild,
    Stop,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type")]
pub(crate) enum HostEvent {
    Ready {
        window: usize,
        pid: u32,
        failed: Vec<String>,
    },
    ReplaceResult {
        id: u64,
        error: Option<String>,
    },
    CanvasChanged {
        canvas: WireSize,
    },
    SourceClosed {
        window: usize,
    },
    Closed {
        reason: Option<String>,
    },
    Error {
        message: String,
    },
    Stopped,
}
