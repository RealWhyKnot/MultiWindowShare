use super::pressed;
use crate::{
    native::{WindowId, enumeration::CaptureTarget},
    preview::{HEIGHT, Thumbnail, WIDTH},
};
use multiwindowshare_core::process_tree::ProcessId;
use pageframe::{Image, Ui};
use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
};

const PAGE: usize = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exclusion {
    Discord,
    Parent,
}

pub struct Window {
    pub target: CaptureTarget,
    pub owner: ProcessId,
    pub process: String,
    pub exclusion: Option<Exclusion>,
    pub thumbnail: Option<Thumbnail>,
}

#[derive(Default)]
pub(super) struct Picker {
    rows: Vec<Window>,
    pub selected: Vec<WindowId>,
    filter: String,
    shown: Vec<usize>,
    limit: usize,
}

impl Picker {
    pub(super) fn targets(&self) -> Vec<CaptureTarget> {
        let lookup: HashMap<_, _> = self
            .rows
            .iter()
            .map(|row| (row.target.window, &row.target))
            .collect();
        self.selected
            .iter()
            .filter_map(|id| lookup.get(id).copied().cloned())
            .collect()
    }

    pub(super) fn reconcile(&mut self, ui: &mut Ui<'_>, windows: Vec<Window>) -> bool {
        let mut incoming: HashMap<_, _> = HashMap::with_capacity(windows.len());
        let mut order = Vec::with_capacity(windows.len());
        for window in windows {
            let id = window.target.window;
            if incoming.insert(id, window).is_none() {
                order.push(id);
            }
        }
        let mut changed = false;
        let mut retained = HashSet::new();
        let mut redraw = HashSet::new();
        self.rows.retain_mut(|row| {
            let id = row.target.window;
            let Some(mut fresh) = incoming.remove(&id) else {
                changed = true;
                return false;
            };
            if row.owner == fresh.owner {
                retained.insert(id);
                if fresh.thumbnail.is_none() {
                    fresh.thumbnail = row.thumbnail.take();
                } else if row.thumbnail.as_ref().map(|image| &image.pixels)
                    != fresh.thumbnail.as_ref().map(|image| &image.pixels)
                {
                    redraw.insert(id);
                }
            } else {
                redraw.insert(id);
            }
            if row.target != fresh.target
                || row.process != fresh.process
                || row.exclusion != fresh.exclusion
            {
                redraw.insert(id);
            }
            *row = fresh;
            true
        });
        let count = self.selected.len();
        self.selected.retain(|id| retained.contains(id));
        changed |= !incoming.is_empty();
        self.rows
            .extend(order.into_iter().filter_map(|id| incoming.remove(&id)));
        self.limit = self.limit.max(PAGE);
        self.populate(ui, changed, &redraw);
        count != self.selected.len()
    }

    pub(super) fn search(&mut self, ui: &mut Ui<'_>, text: &str) {
        self.filter = text.trim().to_lowercase();
        self.limit = PAGE;
        self.populate(ui, false, &HashSet::new());
    }

    pub(super) fn more(&mut self, ui: &mut Ui<'_>) {
        self.limit = self.limit.saturating_add(PAGE);
        self.populate(ui, false, &HashSet::new());
    }

    fn populate(&mut self, ui: &mut Ui<'_>, force: bool, redraw: &HashSet<WindowId>) {
        let mut matches = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| {
                self.filter.is_empty()
                    || row.target.title.to_lowercase().contains(&self.filter)
                    || row.process.to_lowercase().contains(&self.filter)
            })
            .map(|(index, _)| index);
        let visible = matches.by_ref().take(self.limit).collect::<Vec<_>>();
        let rebuild = force || visible != self.shown;
        self.shown = visible;
        let empty = self.shown.is_empty();
        ui.select("#empty").set_class("hidden", !empty);
        ui.select("#more")
            .set_class("hidden", matches.next().is_none());
        ui.select("#clear")
            .set_class("hidden", self.filter.is_empty());
        if empty {
            ui.select("#empty-text")
                .set_text(if self.filter.is_empty() {
                    "Open or restore a window to share it."
                } else {
                    "No windows match your search."
                });
        }
        if rebuild {
            let mut cards = String::new();
            for index in &self.shown {
                write!(
                    cards,
                    r#"<button type="button" class="card" id="card{index}" data-card="{index}">
                    <span class="preview"><canvas width="96" height="54"></canvas>
                    <span class="badge"></span><span class="warning hidden"></span></span>
                    <span class="title"></span><span class="process"></span>
                </button>"#
                )
                .expect("writing to a string is infallible");
            }
            ui.select("#grid").set_html(&cards);
        }
        for &index in &self.shown {
            let row = &self.rows[index];
            if !rebuild && !redraw.contains(&row.target.window) {
                continue;
            }
            let selector = format!("#card{index}");
            for (class, text) in [("title", &row.target.title), ("process", &row.process)] {
                let mut label = ui.select(&format!("{selector} .{class}"));
                if label.text().as_ref() != Some(text) {
                    label.set_text(text).set_attr("title", text);
                }
            }
            let mut warning = ui.select(&format!("{selector} .warning"));
            let reason = match row.exclusion {
                Some(Exclusion::Discord) => "Call audio excluded",
                Some(Exclusion::Parent) => "Parent audio excluded",
                None => "",
            };
            if warning.text().as_deref() != Some(reason) {
                warning
                    .set_class("hidden", reason.is_empty())
                    .set_text(reason);
            }
            preview(ui, &selector, row.thumbnail.as_ref());
        }
        if rebuild || !redraw.is_empty() {
            self.mark(ui);
        }
    }

    pub(super) fn toggle(&mut self, ui: &mut Ui<'_>, index: usize) {
        if let Some(row) = self.rows.get(index) {
            let window = row.target.window;
            if self.selected.contains(&window) {
                self.unselect(ui, window);
            } else {
                self.selected.push(window);
                self.mark(ui);
            }
        }
    }

    pub(super) fn unselect(&mut self, ui: &mut Ui<'_>, window: WindowId) {
        self.selected.retain(|id| *id != window);
        self.mark(ui);
    }

    fn mark(&self, ui: &mut Ui<'_>) {
        let positions: HashMap<_, _> = self
            .selected
            .iter()
            .enumerate()
            .map(|(index, id)| (*id, index + 1))
            .collect();
        for &index in &self.shown {
            let tile = positions.get(&self.rows[index].target.window);
            let selector = format!("#card{index}");
            let state = if tile.is_some() { "true" } else { "false" };
            if ui.select(&selector).attr("aria-pressed").as_deref() == Some(state) && tile.is_none()
            {
                continue;
            }
            pressed(ui, &selector, tile.is_some());
            ui.select(&format!("{selector} .badge"))
                .set_text(&tile.map_or_else(String::new, |number| format!("✓  {number}")));
        }
    }
}

fn preview(ui: &mut Ui<'_>, selector: &str, thumbnail: Option<&Thumbnail>) {
    let image = thumbnail.and_then(|thumbnail| {
        let mut pixels = thumbnail.pixels.clone();
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
            pixel[3] = 255;
        }
        Image::from_rgba(WIDTH.cast_unsigned(), HEIGHT.cast_unsigned(), pixels)
    });
    ui.select(&format!("{selector} canvas")).draw(|canvas| {
        if let Some(image) = &image {
            canvas.draw_image(image, 0.0, 0.0);
        }
    });
}
