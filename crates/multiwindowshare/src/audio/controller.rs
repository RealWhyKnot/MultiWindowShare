use crate::{
    audio::{AudioShare, describe},
    native::{WindowId, enumeration::CaptureTarget},
    ui::Endpoint,
};
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

pub(crate) struct AudioControl {
    share: Option<AudioShare>,
    warned: HashSet<WindowId>,
    next_check: Instant,
    pub(crate) status: String,
}
impl AudioControl {
    pub(crate) fn new() -> Self {
        Self {
            share: None,
            warned: HashSet::new(),
            next_check: Instant::now(),
            status: "No sound: pick an audio sink below the window list.".to_owned(),
        }
    }
    pub(super) fn share_mut(&mut self) -> Option<&mut AudioShare> {
        self.share.as_mut()
    }
    pub(crate) fn due(&self) -> bool {
        Instant::now() >= self.next_check
    }
    pub(crate) fn stop(&mut self) {
        self.share = None;
        self.warned.clear();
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
