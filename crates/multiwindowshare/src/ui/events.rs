use super::{
    controls::{ControlId, Endpoint, replace_choices},
    window::MainWindow,
};
use crate::{
    native::{
        WindowId,
        enumeration::{CaptureTarget, is_discord},
        send, wide,
    },
    preview::Sweep,
};
use multiwindowshare_core::grid_layout::SourceSize;
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::{
    Win32::{
        Foundation::{LPARAM, WPARAM},
        Graphics::Gdi::InvalidateRect,
        UI::{Controls::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, Result, w},
};

pub trait ShareBackend {
    fn start(&mut self, sources: &[CaptureTarget], canvas: SourceSize) -> Result<Vec<String>>;
    fn stop(&mut self);
    fn replace_sources(&mut self, sources: &[CaptureTarget]) -> Result<()>;
    fn set_canvas(&mut self, canvas: SourceSize);
    fn canvas(&self) -> SourceSize;
    fn poll(&mut self) -> Option<ShareEvent>;
}

pub enum ShareEvent {
    Canvas,
    SourceClosed(WindowId),
    Closed(Option<String>),
}

#[derive(Default)]
pub struct ShareStub {
    sources: Vec<CaptureTarget>,
    canvas: SourceSize,
}

impl ShareBackend for ShareStub {
    fn start(&mut self, sources: &[CaptureTarget], canvas: SourceSize) -> Result<Vec<String>> {
        self.sources = sources.to_vec();
        self.canvas = canvas;
        Ok(Vec::new())
    }
    fn stop(&mut self) {
        self.sources.clear();
    }
    fn replace_sources(&mut self, sources: &[CaptureTarget]) -> Result<()> {
        self.sources = sources.to_vec();
        Ok(())
    }
    fn set_canvas(&mut self, canvas: SourceSize) {
        self.canvas = canvas;
    }
    fn canvas(&self) -> SourceSize {
        self.canvas
    }
    fn poll(&mut self) -> Option<ShareEvent> {
        None
    }
}

pub(super) enum Event {
    Tick,
    Close,
    Dpi(u32),
    Command(u16, u16),
    Toggle(usize),
    ToggleSelected,
    Update,
}

const BOXES: [SourceSize; 4] = [
    SourceSize::new(1280, 720),
    SourceSize::new(1920, 1080),
    SourceSize::new(2560, 1440),
    SourceSize::new(3840, 2160),
];

impl MainWindow {
    pub(super) fn process_events(&mut self) {
        loop {
            let event = self.host.events.borrow_mut().pop_front();
            let Some(event) = event else { break };
            match event {
                Event::Tick => {
                    self.poll_preview();
                    self.poll_share();
                    self.check_audio();
                    self.poll_updates();
                    self.offer_update();
                }
                Event::Close => self.close(),
                Event::Dpi(dpi) => self.change_dpi(dpi),
                Event::Command(id, notification) => self.command(id, notification),
                Event::Toggle(index) => self.toggle_row(index),
                Event::ToggleSelected => {
                    let selected = send(
                        self.control(ControlId::Picker),
                        LVM_GETNEXTITEM,
                        usize::MAX,
                        isize::try_from(LVNI_SELECTED).unwrap_or_default(),
                    );
                    if let Ok(index) = usize::try_from(selected) {
                        self.toggle_row(index);
                    }
                }
                Event::Update => self.check_for_updates(),
            }
        }
    }

    fn poll_share(&mut self) {
        while let Some(event) = self.backend.poll() {
            match event {
                ShareEvent::Canvas => self.show_status(),
                ShareEvent::SourceClosed(window) => {
                    self.set_checked(window, false);
                    self.sync_audio(false);
                }
                ShareEvent::Closed(error) => {
                    if self.is_sharing {
                        self.toggle_share();
                    }
                    if let Some(error) = error {
                        self.message(&error);
                    }
                    break;
                }
            }
        }
    }

    fn command(&mut self, id: u16, notification: u16) {
        if id == ControlId::Start.value()
            && notification == u16::try_from(BN_CLICKED).unwrap_or_default()
        {
            self.toggle_share();
        } else if id == ControlId::Resolution.value()
            && notification == u16::try_from(CBN_SELCHANGE).unwrap_or_default()
        {
            let selected = send(self.control(ControlId::Resolution), CB_GETCURSEL, 0, 0);
            if let Some(size) = usize::try_from(selected)
                .ok()
                .and_then(|index| BOXES.get(index))
            {
                self.settings.canvas_width = size.width;
                self.settings.canvas_height = size.height;
                self.backend.set_canvas(*size);
                self.save_settings();
                self.show_status();
            }
        } else if id == ControlId::Sink.value()
            && notification == u16::try_from(CBN_SELCHANGE).unwrap_or_default()
        {
            self.settings.sink_device_id =
                self.selected_endpoint().map(|endpoint| endpoint.id.clone());
            self.save_settings();
            self.stop_audio();
            self.sync_audio(true);
            self.show_status();
        } else if id == ControlId::Sink.value()
            && notification == u16::try_from(CBN_DROPDOWN).unwrap_or_default()
        {
            self.refresh_endpoints();
        }
    }

    pub fn reconcile(&mut self, sweep: Sweep) {
        let picker_window = self.control(ControlId::Picker);
        if let Some(picker) = self.host.picker.borrow_mut().as_mut() {
            picker.reconcile(picker_window, sweep);
        }
        self.arrange();
        if self.is_sharing
            && let Err(error) = self.backend.replace_sources(&self.checked_targets())
        {
            tracing::warn!(%error, "Could not update shared windows");
        }
    }

    pub fn checked_targets(&self) -> Vec<CaptureTarget> {
        self.host
            .picker
            .borrow()
            .as_ref()
            .map_or_else(Vec::new, |picker| picker.checked())
    }

    pub fn targets(&self) -> Vec<CaptureTarget> {
        self.host
            .picker
            .borrow()
            .as_ref()
            .map_or_else(Vec::new, |picker| {
                picker.rows.iter().map(|row| row.target.clone()).collect()
            })
    }

    pub fn set_checked(&mut self, window: WindowId, is_checked: bool) {
        if let Some(picker) = self.host.picker.borrow_mut().as_mut()
            && let Some(row) = picker
                .rows
                .iter_mut()
                .find(|row| row.target.window == window)
        {
            row.is_checked = is_checked;
        }
        // SAFETY: invalidation only schedules repainting of a live list-view control.
        unsafe {
            let _ = InvalidateRect(Some(self.control(ControlId::Picker).handle()), None, false);
        }
    }

    pub fn toggle_row(&mut self, index: usize) {
        let changed = {
            let mut picker = self.host.picker.borrow_mut();
            let Some(row) = picker
                .as_mut()
                .and_then(|picker| picker.rows.get_mut(index))
            else {
                return;
            };
            row.is_checked = !row.is_checked;
            (row.target.clone(), row.is_checked)
        };
        if changed.1 && is_discord(changed.0.window) {
            self.set_checked(changed.0.window, false);
            self.message(&format!("No sound from:\n{}: Discord's own sound is the call, and sending it back would echo", changed.0.title));
            return;
        }
        if self.is_sharing
            && let Err(error) = self.backend.replace_sources(&self.checked_targets())
        {
            self.set_checked(changed.0.window, false);
            self.message(&format!("Could not capture {}: {error}", changed.0.title));
        }
        self.sync_audio(true);
        // SAFETY: the live picker is invalidated without dispatching input or activating a window.
        unsafe {
            let _ = InvalidateRect(Some(self.control(ControlId::Picker).handle()), None, false);
        }
    }

    pub fn activate_start(&mut self) {
        // SAFETY: WM_COMMAND carries a scalar control ID and the live button handle, exactly as a control notification.
        unsafe {
            SendMessageW(
                self.window.handle(),
                WM_COMMAND,
                Some(WPARAM(usize::from(ControlId::Start.value()))),
                Some(LPARAM(self.control(ControlId::Start).value().cast_signed())),
            );
        }
        self.process_events();
    }

    fn toggle_share(&mut self) {
        if self.is_sharing {
            self.stop_audio();
            self.backend.stop();
            self.is_sharing = false;
        } else {
            let targets = self.checked_targets();
            if targets.is_empty() {
                self.message("Pick at least one window.");
                return;
            }
            let size = SourceSize::new(self.settings.canvas_width, self.settings.canvas_height);
            match self.backend.start(&targets, size) {
                Ok(failed) => {
                    self.is_sharing = true;
                    self.sync_audio(true);
                    if !failed.is_empty() {
                        self.message(&format!("Could not capture:\n{}", failed.join("\n")));
                    }
                }
                Err(error) => {
                    self.message(&format!("Could not start capture: {error}"));
                    return;
                }
            }
        }
        if let Err(error) =
            self.control(ControlId::Start)
                .set_text(if self.is_sharing { "Stop" } else { "Start" })
        {
            tracing::debug!(%error, "Could not set share button");
        }
        // SAFETY: enabling a live child does not transfer ownership or send input.
        unsafe {
            let _ = EnableWindow(self.control(ControlId::Update).handle(), !self.is_sharing);
        }
        self.show_status();
    }

    pub(super) fn show_status(&self) {
        let text = if self.is_sharing {
            let size = self.backend.canvas();
            format!(
                "Sharing {}x{} off-screen. {}\nIn Discord, share the window \"MultiWindowShare Output\" with sound on.",
                size.width,
                size.height,
                self.audio.as_ref().map_or(
                    "No sound: pick an audio sink below the window list.",
                    |audio| audio.status.as_str()
                )
            )
        } else if let Some(endpoint) = self.selected_endpoint() {
            let warning = if endpoint.is_virtual {
                String::new()
            } else {
                format!(
                    "\n{} is a speaker. The mix would play out loud on top of the apps themselves; pick a virtual cable to keep it silent.",
                    endpoint.name
                )
            };
            format!("Tick the windows to share, then press Start.{warning}")
        } else {
            "Tick the windows to share, then press Start. Pick an audio sink to send their sound too.".to_owned()
        };
        *self.host.status.borrow_mut() = text.clone();
        if let Err(error) = self.control(ControlId::Status).set_text(&text) {
            tracing::debug!(%error, "Could not set status");
        }
    }

    pub(super) fn resolution_index(&mut self) -> usize {
        let index = BOXES
            .iter()
            .position(|size| {
                size.width == self.settings.canvas_width
                    && size.height == self.settings.canvas_height
            })
            .unwrap_or(1);
        self.settings.canvas_width = BOXES[index].width;
        self.settings.canvas_height = BOXES[index].height;
        index
    }

    pub fn set_endpoints(&mut self, endpoints: Vec<Endpoint>) {
        self.endpoints = endpoints;
        self.populate_endpoints();
        self.show_status();
    }

    pub(super) fn populate_endpoints(&self) {
        let names: Vec<_> = self
            .endpoints
            .iter()
            .map(|endpoint| {
                if endpoint.is_virtual {
                    format!("{}  (virtual)", endpoint.name)
                } else {
                    endpoint.name.clone()
                }
            })
            .collect();
        let selected = self.settings.sink_device_id.as_ref().map_or_else(
            || if names.is_empty() { None } else { Some(0) },
            |id| {
                self.endpoints
                    .iter()
                    .position(|endpoint| &endpoint.id == id)
            },
        );
        *self.host.endpoint_names.borrow_mut() = names.clone();
        replace_choices(self.control(ControlId::Sink), &names, selected);
    }

    pub(super) fn selected_endpoint(&self) -> Option<&Endpoint> {
        let selected = send(self.control(ControlId::Sink), CB_GETCURSEL, 0, 0);
        usize::try_from(selected)
            .ok()
            .and_then(|index| self.endpoints.get(index))
    }

    pub fn set_version(&self, version: &str) {
        *self.host.version.borrow_mut() = version.to_owned();
        self.arrange();
    }

    pub fn close(&mut self) {
        if self.is_closed() {
            return;
        }
        self.stop_audio();
        let mut placement = WINDOWPLACEMENT {
            length: u32::try_from(size_of::<WINDOWPLACEMENT>()).unwrap_or_default(),
            ..Default::default()
        };
        // SAFETY: placement is a correctly sized writable record for the live top-level window.
        if unsafe { GetWindowPlacement(self.window.handle(), &mut placement) }.is_ok() {
            let rectangle = placement.rcNormalPosition;
            self.settings.main_window_x = rectangle.left;
            self.settings.main_window_y = rectangle.top;
            self.settings.main_window_width = rectangle.right - rectangle.left;
            self.settings.main_window_height = rectangle.bottom - rectangle.top;
            self.save_settings();
        }
        // SAFETY: the owning UI thread destroys the HWND while its callback host remains live.
        unsafe {
            let _ = DestroyWindow(self.window.handle());
        }
    }

    pub(super) fn save_settings(&self) {
        if let Err(error) = self.store.save(&self.settings) {
            tracing::debug!(%error, "Could not save settings");
        }
    }

    pub(super) fn message(&self, text: &str) {
        self.message_style(text, MB_OK);
    }

    pub(super) fn message_style(&self, text: &str, style: MESSAGEBOX_STYLE) {
        let text = wide(text);
        // SAFETY: the owner and terminated text remain live while the modal message box runs.
        unsafe {
            MessageBoxW(
                Some(self.window.handle()),
                PCWSTR(text.as_ptr()),
                w!("MultiWindowShare"),
                style,
            );
        }
    }
}
