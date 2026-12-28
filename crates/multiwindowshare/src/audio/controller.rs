use crate::{
    audio::{AudioShare, Status, describe, shm::SharedAudioChannel},
    native::{WindowId, enumeration::CaptureTarget},
    ui::Endpoint,
};
use multiwindowshare_core::cancel_sync::AudioRouting;
use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

pub(crate) struct AudioControl {
    share: Option<AudioShare>,
    warned: HashSet<WindowId>,
    next_check: Instant,
    pub(crate) status: String,
    pub(crate) is_zero_sink: bool,
    pub(crate) is_locked: bool,
    pub(crate) source_count: usize,
    pub(crate) peak: f32,
}

impl AudioControl {
    pub(crate) fn new() -> Self {
        Self {
            share: None,
            warned: HashSet::new(),
            next_check: Instant::now(),
            status: "Sound ready automatically (no virtual cable needed).".to_owned(),
            is_zero_sink: true,
            is_locked: false,
            source_count: 0,
            peak: 0.0,
        }
    }

    pub(crate) fn share_mut(&mut self) -> Option<&mut AudioShare> {
        self.share.as_mut()
    }

    pub(crate) fn due(&self) -> bool {
        Instant::now() >= self.next_check
    }

    pub(crate) fn stop(&mut self) {
        self.share = None;
        self.warned.clear();
        self.is_locked = false;
        self.source_count = 0;
        self.peak = 0.0;
    }

    pub(crate) fn update_hosted(
        &mut self,
        channel: Arc<SharedAudioChannel>,
        routing: &AudioRouting,
        targets: &[CaptureTarget],
    ) -> (Vec<String>, Option<Status>) {
        self.next_check = Instant::now() + Duration::from_secs(1);
        if *routing == AudioRouting::Off {
            self.stop();
            channel.set_off();
            self.status = "Sound off (video only).".to_owned();
            self.is_zero_sink = false;
            return (Vec::new(), None);
        }
        if self.share.is_none() {
            match AudioShare::hosted(channel, routing.clone()) {
                Ok(share) => self.share = Some(share),
                Err(error) => {
                    self.status = format!("No sound: {}. Retrying.", describe(&error));
                    return (Vec::new(), None);
                }
            }
        } else if let Some(share) = &self.share
            && let Err(error) = share.set_routing(routing.clone())
        {
            self.status = format!("Sound stopped: {}. Retrying.", describe(&error));
            self.share = None;
            return (Vec::new(), None);
        }

        let share = self
            .share
            .as_mut()
            .expect("hosted audio share was initialized above");
        let result = share
            .follow(targets)
            .and_then(|problems| Ok((problems, share.status()?)));
        let (problems, status) = match result {
            Ok(result) => result,
            Err(error) => {
                self.status = format!("Sound stopped: {}. Retrying.", describe(&error));
                self.share = None;
                return (Vec::new(), None);
            }
        };
        self.is_zero_sink = status.is_zero_sink;
        self.is_locked = status.is_locked;
        self.source_count = status.source_count;
        self.peak = status.peak;
        if let Some(reason) = &status.fault {
            self.status = format!("Sound stopped: {reason}. Retrying.");
            return (Vec::new(), Some(status));
        }
        let fresh = problems
            .iter()
            .filter_map(|(window, reason)| self.warned.insert(*window).then_some(reason.clone()))
            .collect();
        self.warned.retain(|window| problems.contains_key(window));
        let route_note = if status.is_zero_sink {
            if status.is_locked {
                format!("via {} (silent locally)", status.device_name)
            } else {
                format!("locking on {}...", status.device_name)
            }
        } else {
            format!("into {}", status.device_name)
        };
        let suffix = if problems.is_empty() {
            String::new()
        } else {
            format!(
                " No sound from {} window{}: {}",
                problems.len(),
                if problems.len() == 1 { "" } else { "s" },
                problems.values().cloned().collect::<Vec<_>>().join("; ")
            )
        };
        self.status = format!(
            "Sound from {} app{} {route_note}.{suffix}",
            status.source_count,
            if status.source_count == 1 { "" } else { "s" },
        );
        (fresh, Some(status))
    }

    pub(crate) fn update(
        &mut self,
        endpoint: Option<&Endpoint>,
        targets: &[CaptureTarget],
    ) -> Vec<String> {
        self.next_check = Instant::now() + Duration::from_secs(2);
        let Some(endpoint) = endpoint else {
            self.stop();
            self.status = "No sound: pick an audio sink below the window list.".to_owned();
            return Vec::new();
        };
        if self.share.is_none() {
            match AudioShare::new(&endpoint.id) {
                Ok(share) => self.share = Some(share),
                Err(error) => {
                    self.status = format!(
                        "No sound: {} could not be opened, {}. Retrying.",
                        endpoint.name,
                        describe(&error)
                    );
                    return Vec::new();
                }
            }
        }
        let share = self
            .share
            .as_mut()
            .expect("audio share was initialized above");
        let result = share
            .follow(targets)
            .and_then(|problems| Ok((problems, share.status()?)));
        let (problems, status) = match result {
            Ok(result) => result,
            Err(error) => {
                self.status = format!("Sound stopped: {}. Retrying.", describe(&error));
                self.share = None;
                return Vec::new();
            }
        };
        self.source_count = status.source_count;
        self.peak = status.peak;
        if let Some(reason) = status.fault {
            self.status = format!("Sound stopped: {reason}. Retrying.");
            return Vec::new();
        }
        let fresh = problems
            .iter()
            .filter_map(|(window, reason)| self.warned.insert(*window).then_some(reason.clone()))
            .collect();
        self.warned.retain(|window| problems.contains_key(window));
        self.status = format!(
            "Sound from {} app{} into {}.{}{}",
            status.source_count,
            if status.source_count == 1 { "" } else { "s" },
            status.device_name,
            if endpoint.is_virtual {
                ""
            } else {
                " That device is a speaker, and the mix plays out loud next to the apps themselves."
            },
            if problems.is_empty() {
                String::new()
            } else {
                format!(
                    " No sound from {} window{}: {}",
                    problems.len(),
                    if problems.len() == 1 { "" } else { "s" },
                    problems.values().cloned().collect::<Vec<_>>().join("; ")
                )
            }
        );
        fresh
    }
}
