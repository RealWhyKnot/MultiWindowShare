pub(super) use crate::audio::controller::AudioControl;

#[derive(Clone, Copy)]
pub enum AudioMode {
    Enabled,
    Disabled,
}

impl super::MainWindow {
    pub(super) fn check_audio(&mut self) {
        if self.is_sharing && self.audio.as_ref().is_some_and(AudioControl::due) {
            if self.selected_endpoint().is_none() && self.settings.sink_device_id.is_some() {
                self.refresh_endpoints();
            }
            self.sync_audio(false);
        }
    }
    pub(super) fn sync_audio(&mut self, warn: bool) {
        if !self.is_sharing {
            return;
        }
        let endpoint = self.selected_endpoint().cloned();
        let targets = self.checked_targets();
        if let Some(audio) = &mut self.audio {
            let fresh = audio.update(endpoint.as_ref(), &targets);
            self.show_status();
            if warn && !fresh.is_empty() {
                self.message(&format!("No sound from:\n{}", fresh.join("\n")));
            }
        }
    }
    pub(super) fn stop_audio(&mut self) {
        if let Some(audio) = &mut self.audio {
            audio.stop();
        }
    }
    pub(super) fn refresh_endpoints(&mut self) {
        if self.audio.is_some() {
            match crate::audio::render_endpoints() {
                Ok(endpoints) => self.set_endpoints(endpoints),
                Err(error) => tracing::debug!(%error, "Could not list audio sinks"),
            }
        }
    }
}
