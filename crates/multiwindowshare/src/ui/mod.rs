mod backend;
mod catalog;
mod picker;
mod session;
mod updates;
mod window;

pub use backend::{Endpoint, ShareBackend, ShareEvent};
pub use picker::{Exclusion, Window};
pub use window::run;

use crate::{
    VERSION,
    audio::Status,
    native::{WindowId, enumeration::CaptureTarget},
    settings::Settings,
    updater::Updater,
};
use multiwindowshare_core::{
    cancel_sync::{AudioRouting, routing_from_setting},
    grid_layout::SourceSize,
};
use pageframe::{App, Event, EventKind, Page, Ui};
use picker::Picker;
use updates::Updates;

const LOGO: &[u8] = include_bytes!("../../../../.github/images/logo.png");
const PRESETS: [SourceSize; 4] = [
    SourceSize::new(1280, 720),
    SourceSize::new(1920, 1080),
    SourceSize::new(2560, 1440),
    SourceSize::new(3840, 2160),
];

#[derive(Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Ready,
    Starting,
    Live(SourceSize),
    Stopping,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    pub targets: Vec<CaptureTarget>,
    pub canvas: SourceSize,
    pub routing: AudioRouting,
}

pub enum Feedback {
    Started,
    Canvas(SourceSize),
    Audio(Status),
    ClosedSource(WindowId),
    Failure(String),
    Stopped(Option<String>),
}

pub const SUPPORT_URL: &str = "https://whyknot.dev/supporters";

pub struct Studio {
    settings: Settings,
    picker: Picker,
    devices: Vec<Endpoint>,
    phase: Phase,
    sound: Option<Status>,
    updates: Updates,
    refresh: bool,
    scan_devices: bool,
    changed: bool,
    support_requested: bool,
}

impl Studio {
    pub fn page(
        mut settings: Settings,
        updater: Updater,
        width: u32,
        height: u32,
    ) -> Result<Page<Self>, pageframe::Error> {
        settings.sink_device_id = settings.sink_device_id.filter(|id| !id.trim().is_empty());
        if !PRESETS.contains(&SourceSize::new(
            settings.canvas_width,
            settings.canvas_height,
        )) {
            settings.canvas_width = PRESETS[1].width;
            settings.canvas_height = PRESETS[1].height;
        }
        let state = Self {
            settings,
            picker: Picker::default(),
            devices: Vec::new(),
            phase: Phase::Ready,
            sound: None,
            updates: Updates::new(updater),
            refresh: false,
            scan_devices: false,
            changed: false,
            support_requested: false,
        };
        App::new(state, include_str!("studio.html"))
            .stylesheet(include_str!("studio.css"))
            .asset("mark.png", LOGO)
            .on_start(|studio, ui| {
                ui.select("#version").set_text(if VERSION == "0.0.0" {
                    "Development"
                } else {
                    VERSION
                });
                studio.show_devices(ui);
                studio.render(ui);
            })
            .on("#search", EventKind::Input, |studio, ui, event| {
                studio.picker.search(ui, event.value().unwrap_or_default());
            })
            .on("button", EventKind::Click, Self::click)
            .on("#update", EventKind::Cancel, |studio, ui, event| {
                event.prevent_default();
                studio.dismiss_update(ui);
            })
            .page(width, height)
    }

    fn click(&mut self, ui: &mut Ui<'_>, event: &mut Event<'_>) {
        let button = ui.node(event.current_target());
        if button.attr("disabled").is_some() {
            return;
        }
        let id = button.attr("id").unwrap_or_default();
        if let Some(index) = button
            .attr("data-card")
            .and_then(|value| value.parse().ok())
        {
            self.picker.toggle(ui, index);
            if self.picker.selected.is_empty() && self.phase != Phase::Ready {
                self.phase = Phase::Stopping;
            }
        } else if let Some(preset) = button
            .attr("data-preset")
            .and_then(|value| value.parse::<usize>().ok())
            .and_then(|index| PRESETS.get(index))
        {
            self.settings.canvas_width = preset.width;
            self.settings.canvas_height = preset.height;
        } else if let Some(choice) = button
            .attr("data-device")
            .and_then(|value| value.parse::<usize>().ok())
        {
            self.settings.sink_device_id = if choice == 0 {
                None
            } else if let Some(device) = self.devices.get(choice - 1) {
                Some(device.id.clone())
            } else {
                return;
            };
            self.sound = None;
            ui.select("#devices").hide_popover();
            self.mark_device(ui);
        } else {
            match id.as_str() {
                "share" => {
                    self.phase = match self.phase {
                        Phase::Ready if !self.picker.selected.is_empty() => Phase::Starting,
                        Phase::Live(_) => Phase::Stopping,
                        Phase::Ready | Phase::Starting | Phase::Stopping => return,
                    };
                    self.notice(ui, "");
                }
                "sound" => {
                    self.settings.is_audio_enabled = !self.settings.is_audio_enabled;
                    self.sound = None;
                }
                "refresh" => {
                    self.refresh = true;
                    self.scan_devices = true;
                    self.notice(ui, "");
                    disabled(ui, "#refresh", true);
                }
                "output" => {
                    self.scan_devices = true;
                    ui.select("#devices").toggle_popover();
                    return;
                }
                "clear" => {
                    ui.select("#search").set_value("");
                    self.picker.search(ui, "");
                    return;
                }
                "more" => {
                    self.picker.more(ui);
                    return;
                }
                "dismiss" => {
                    self.notice(ui, "");
                    return;
                }
                "support" => {
                    self.support_requested = true;
                    return;
                }
                _ => {
                    self.update_action(ui, &id);
                    return;
                }
            }
        }
        self.changed = true;
        self.render(ui);
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn take_support(&mut self) -> bool {
        std::mem::take(&mut self.support_requested)
    }

    fn preset(&self) -> SourceSize {
        SourceSize::new(self.settings.canvas_width, self.settings.canvas_height)
    }

    fn device(&self) -> Option<&Endpoint> {
        let id = self.settings.sink_device_id.as_ref()?;
        self.devices.iter().find(|device| &device.id == id)
    }

    pub fn request(&self) -> Option<Request> {
        if matches!(self.phase, Phase::Ready | Phase::Stopping) {
            return None;
        }
        Some(Request {
            targets: self.picker.targets(),
            canvas: self.preset(),
            routing: routing_from_setting(
                self.settings.sink_device_id.as_deref(),
                self.settings.is_audio_enabled,
                self.device().map(|device| device.is_virtual),
            ),
        })
    }

    pub fn windows(&mut self, ui: &mut Ui<'_>, windows: Vec<Window>) {
        if self.picker.reconcile(ui, windows) {
            self.changed = true;
            if self.picker.selected.is_empty() && self.phase != Phase::Ready {
                self.phase = Phase::Stopping;
            }
            self.render(ui);
        }
        disabled(ui, "#refresh", false);
    }

    pub fn feedback(&mut self, ui: &mut Ui<'_>, event: Feedback) {
        match event {
            Feedback::Started => {
                if self.phase == Phase::Starting {
                    self.phase = Phase::Live(self.preset());
                }
            }
            Feedback::Canvas(size) => {
                if matches!(self.phase, Phase::Live(_)) {
                    self.phase = Phase::Live(size);
                }
            }
            Feedback::Audio(status) => {
                if matches!(self.phase, Phase::Live(_))
                    && self.settings.is_audio_enabled
                    && (self.settings.sink_device_id.is_none() || self.device().is_some())
                {
                    self.sound = Some(status);
                    self.render_sound(ui);
                }
                return;
            }
            Feedback::ClosedSource(window) => {
                self.picker.unselect(ui, window);
                self.changed = true;
                if self.picker.selected.is_empty() {
                    self.phase = Phase::Stopping;
                }
            }
            Feedback::Stopped(error) => {
                self.phase = Phase::Ready;
                self.sound = None;
                if let Some(error) = error {
                    self.notice(ui, &error);
                }
            }
            Feedback::Failure(message) => self.notice(ui, &message),
        }
        self.render(ui);
    }

    fn notice(&self, ui: &mut Ui<'_>, message: &str) {
        ui.select("#notice").set_class("hidden", message.is_empty());
        ui.select("#message")
            .set_text(message)
            .set_attr("title", message);
    }

    fn render(&self, ui: &mut Ui<'_>) {
        let count = self.picker.selected.len();
        let live = matches!(self.phase, Phase::Live(_));
        let (state, cta) = match self.phase {
            Phase::Ready => ("Ready".to_owned(), "Start Sharing"),
            Phase::Starting => ("Starting…".to_owned(), "Starting…"),
            Phase::Live(_) => (
                format!("Sharing {count} window{}", plural(count)),
                "Stop Sharing",
            ),
            Phase::Stopping => ("Stopping…".to_owned(), "Stopping…"),
        };
        ui.select("#studio").set_class("live", live);
        ui.select("#state").set_text(&state);
        ui.select("#count").set_text(&format!("{count} selected"));
        ui.select("#label").set_text(cta);
        disabled(
            ui,
            "#share",
            count == 0 || matches!(self.phase, Phase::Starting | Phase::Stopping),
        );
        disabled(
            ui,
            "#check",
            self.phase != Phase::Ready || self.updates.busy(),
        );
        let size = if let Phase::Live(size) = self.phase {
            size
        } else {
            self.preset()
        };
        ui.select(".dimensions")
            .set_text(&format!("{} × {}", size.width, size.height));
        for (index, size) in PRESETS.iter().enumerate() {
            pressed(ui, &format!("#preset{index}"), *size == self.preset());
        }
        ui.select("#with-sound")
            .set_class("hidden", !self.settings.is_audio_enabled);
        self.render_sound(ui);
    }

    pub fn devices(&mut self, ui: &mut Ui<'_>, devices: Vec<Endpoint>) {
        if devices != self.devices {
            self.devices = devices;
            if self.settings.sink_device_id.is_some() && self.device().is_none() {
                self.sound = None;
            }
            self.changed = true;
            self.show_devices(ui);
            self.render_sound(ui);
        }
    }

    fn show_devices(&self, ui: &mut Ui<'_>) {
        let mut choices = String::from(
            r#"<button type="button" data-device="0">Automatic (No virtual cable)</button>"#,
        );
        for index in 1..=self.devices.len() {
            use std::fmt::Write;
            write!(choices,r#"<button type="button" data-device="{index}"><span class="device-name"></span><span class="kind"></span></button>"#).expect("writing to a string is infallible");
        }
        ui.select("#choices").set_html(&choices);
        for (index, device) in self.devices.iter().enumerate() {
            let selector = format!("[data-device='{}']", index + 1);
            ui.select(&format!("{selector} .device-name"))
                .set_text(&device.name)
                .set_attr("title", &device.name);
            ui.select(&format!("{selector} .kind"))
                .set_text(if device.is_virtual {
                    "Virtual cable"
                } else {
                    "Playback"
                });
        }
        self.mark_device(ui);
    }

    fn mark_device(&self, ui: &mut Ui<'_>) {
        pressed(
            ui,
            "[data-device='0']",
            self.settings.sink_device_id.is_none(),
        );
        for (index, device) in self.devices.iter().enumerate() {
            pressed(
                ui,
                &format!("[data-device='{}']", index + 1),
                self.settings.sink_device_id.as_ref() == Some(&device.id),
            );
        }
    }

    fn render_sound(&self, ui: &mut Ui<'_>) {
        let enabled = self.settings.is_audio_enabled;
        ui.select("#sound")
            .set_attr("aria-checked", if enabled { "true" } else { "false" });
        let mut peak = 0.0;
        let mut locked = false;
        let text = if !enabled {
            "Video only".to_owned()
        } else if let Some(status) = &self.sound {
            let count = status.source_count;
            peak = status.peak;
            locked = status.is_locked || !status.is_zero_sink;
            if let Some(reason) = &status.fault {
                format!("Retrying sound · {reason}")
            } else if !locked {
                format!("Syncing sound with {}", status.device_name)
            } else if count == 0 {
                "No app sound available".to_owned()
            } else {
                format!("Sharing sound from {count} app{}", plural(count))
            }
        } else if self.settings.sink_device_id.is_some() {
            self.device().map_or_else(
                || "Output unavailable · Pick another device".to_owned(),
                |device| device.name.clone(),
            )
        } else if matches!(self.phase, Phase::Live(_)) {
            "Connecting sound…".to_owned()
        } else {
            "Automatic · No virtual cable needed".to_owned()
        };
        let mut label = ui.select("#audio-state");
        if label.text().as_deref() != Some(&text) {
            label.set_text(&text).set_attr("title", &text);
        }
        ui.select("#level")
            .set_class("hidden", !enabled || !matches!(self.phase, Phase::Live(_)))
            .set_class("locked", locked);
        ui.select("#peak").set_style(
            "width",
            &format!("{:.0}%", peak.clamp(0.0, 1.0).sqrt() * 100.0),
        );
    }
}

fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

fn pressed(ui: &mut Ui<'_>, selector: &str, selected: bool) {
    ui.select(selector)
        .set_attr("aria-pressed", if selected { "true" } else { "false" });
}

fn disabled(ui: &mut Ui<'_>, selector: &str, disabled: bool) {
    let mut control = ui.select(selector);
    if disabled {
        control.set_attr("disabled", "");
    } else if control.attr("disabled").is_some() {
        control.remove_attr("disabled");
    }
}
