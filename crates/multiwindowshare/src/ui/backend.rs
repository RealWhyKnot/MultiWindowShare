use crate::{
    audio::shm::SharedAudioChannel,
    native::{WindowId, enumeration::CaptureTarget},
};
use multiwindowshare_core::{grid_layout::SourceSize, process_tree::ProcessId};
use std::sync::Arc;
use windows::core::Result;

pub trait ShareBackend {
    fn start(&mut self, sources: &[CaptureTarget], canvas: SourceSize) -> Result<Vec<String>>;
    fn stop(&mut self);
    fn replace_sources(&mut self, sources: &[CaptureTarget]) -> Result<()>;
    fn set_canvas(&mut self, canvas: SourceSize);
    fn canvas(&self) -> SourceSize;
    fn poll(&mut self) -> Option<ShareEvent>;
    fn audio_channel(&self) -> Option<Arc<SharedAudioChannel>> {
        None
    }
    fn host_process(&self) -> Option<ProcessId> {
        None
    }
}

pub enum ShareEvent {
    Canvas,
    SourceClosed(WindowId),
    Closed(Option<String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub id: String,
    pub name: String,
    pub is_virtual: bool,
}
