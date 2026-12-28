use super::{Endpoint, Exclusion, Window};
use crate::{
    AppError, audio,
    native::enumeration::{self, CaptureTarget},
    preview::{PreviewWorker, Sweep},
};
use multiwindowshare_core::process_tree::ProcessId;
use std::{
    collections::{HashMap, HashSet},
    sync::mpsc::{self, Receiver},
    thread,
};

pub(super) struct Catalog {
    previews: PreviewWorker,
    scan: Option<Receiver<Vec<Window>>>,
    devices: Option<Receiver<windows::core::Result<Vec<Endpoint>>>>,
}

impl Catalog {
    pub(super) fn new() -> Result<Self, AppError> {
        Ok(Self {
            previews: PreviewWorker::start(ProcessId(std::process::id()))?,
            scan: None,
            devices: None,
        })
    }

    pub(super) fn set_paused(&self, paused: bool) {
        self.previews.set_paused(paused);
    }

    pub(super) fn tick(&mut self, studio: &mut super::Studio, ui: &mut pageframe::Ui<'_>) {
        if studio.scan_devices && self.devices.is_none() {
            studio.scan_devices = false;
            let (send, receive) = mpsc::sync_channel(1);
            match thread::Builder::new()
                .name("audio-outputs".into())
                .spawn(move || {
                    let _ = send.send(audio::render_endpoints());
                }) {
                Ok(_) => self.devices = Some(receive),
                Err(error) => {
                    studio.notice(ui, &format!("Couldn't list playback devices. {error}"))
                }
            }
        }
        if let Some(receiver) = &self.devices {
            match receiver.try_recv() {
                Ok(Ok(devices)) => {
                    self.devices = None;
                    studio.devices(ui, devices);
                }
                Err(mpsc::TryRecvError::Empty) => {}
                error => {
                    tracing::warn!(?error, "Could not enumerate playback devices");
                    self.devices = None;
                    studio.notice(ui, "Couldn't list playback devices. Try Refresh.");
                }
            }
        }
        if let Some(receiver) = &self.scan {
            match receiver.try_recv() {
                Ok(windows) => {
                    self.scan = None;
                    studio.windows(ui, windows);
                }
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {
                    super::disabled(ui, "#refresh", false);
                    studio.notice(ui, "Couldn't read open windows. Try Refresh.");
                    self.scan = None;
                }
            }
        }
        let sweep = if std::mem::take(&mut studio.refresh) {
            Some(None)
        } else {
            self.previews.poll().map(Some)
        };
        if let Some(sweep) = sweep {
            let selected = studio.picker.targets();
            let (send, receive) = mpsc::sync_channel(1);
            match thread::Builder::new()
                .name("window-catalog".into())
                .spawn(move || {
                    let _ = send.send(describe(sweep, &selected));
                }) {
                Ok(_) => self.scan = Some(receive),
                Err(error) => {
                    super::disabled(ui, "#refresh", false);
                    studio.notice(ui, &format!("Couldn't refresh windows. {error}"));
                }
            }
        }
    }
}

fn describe(sweep: Option<Sweep>, selected: &[CaptureTarget]) -> Vec<Window> {
    let own = ProcessId(std::process::id());
    let Sweep {
        mut windows,
        mut thumbnails,
    } = sweep.unwrap_or_else(|| Sweep {
        windows: enumeration::top_level_windows(own).unwrap_or_else(|error| {
            tracing::warn!(%error,"Could not refresh the picker");
            Vec::new()
        }),
        thumbnails: HashMap::new(),
    });
    let seen: HashSet<_> = windows.iter().map(|target| target.window).collect();
    for target in selected {
        if !seen.contains(&target.window) && enumeration::is_alive(target.window) {
            windows.push(target.clone());
        }
    }
    let tree = audio::processes::snapshot();
    let mut owners = HashMap::new();
    windows
        .into_iter()
        .map(|target| {
            let owner = enumeration::audio_process(target.window);
            let (process, exclusion) = owners.entry(owner).or_insert_with(|| {
                let name = enumeration::process_name(owner);
                let exclusion = if enumeration::is_discord_process(owner) {
                    Some(Exclusion::Discord)
                } else if owner == own || tree.is_ancestor(owner, own) {
                    Some(Exclusion::Parent)
                } else {
                    None
                };
                (
                    if name.is_empty() {
                        "Windows app".to_owned()
                    } else {
                        name
                    },
                    exclusion,
                )
            });
            let thumbnail = thumbnails.remove(&target.window);
            Window {
                target,
                owner,
                process: process.clone(),
                exclusion: *exclusion,
                thumbnail,
            }
        })
        .collect()
}
