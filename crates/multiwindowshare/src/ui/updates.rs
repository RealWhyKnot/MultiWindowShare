use super::{Phase, Studio, disabled};
use crate::updater::{Application, DownloadProgress, UpdateError, Updater};
use multiwindowshare_core::updates::releases::GithubRelease;
use pageframe::Ui;
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

enum Completion {
    Check(Option<GithubRelease>),
    Download(PathBuf),
    Installed(Application),
}

enum Work {
    Checking { manual: bool },
    Downloading(DownloadProgress),
    Applying,
}

struct Task {
    work: Work,
    result: Receiver<Result<Completion, UpdateError>>,
}

impl Drop for Task {
    fn drop(&mut self) {
        if let Work::Downloading(progress) = &self.work {
            progress.cancel();
        }
    }
}

pub(super) struct Updates {
    updater: Updater,
    task: Option<Task>,
    release: Option<GithubRelease>,
    launch: Option<Application>,
}

impl Updates {
    pub(super) fn new(updater: Updater) -> Self {
        Self {
            updater,
            task: None,
            release: None,
            launch: None,
        }
    }
    pub(super) fn busy(&self) -> bool {
        self.task.is_some()
    }
    pub(super) fn applying(&self) -> bool {
        matches!(
            self.task.as_ref().map(|task| &task.work),
            Some(Work::Applying)
        )
    }
    fn start(
        &mut self,
        work: Work,
        job: impl FnOnce(Updater) -> Result<Completion, UpdateError> + Send + 'static,
    ) -> std::io::Result<()> {
        let updater = self.updater.clone();
        let (sender, result) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("application-update".into())
            .spawn(move || {
                let _ = sender.send(job(updater));
            })?;
        self.task = Some(Task { work, result });
        Ok(())
    }
}

impl Studio {
    pub fn startup(&mut self, ui: &mut Ui<'_>) {
        self.scan_devices = true;
        self.check(ui, false);
    }

    fn check(&mut self, ui: &mut Ui<'_>, manual: bool) {
        if self.phase != Phase::Ready || self.updates.busy() {
            return;
        }
        if manual && !self.updates.updater.can_check() {
            self.notice(ui, "Update checks are available in release builds.");
            return;
        }
        let skip = if manual {
            None
        } else {
            self.settings.skipped_update.clone()
        };
        let enabled = manual || self.settings.is_update_check_enabled;
        self.updates.release = None;
        if manual {
            ui.select("#check").set_text("Checking…");
        }
        let result = self
            .updates
            .start(Work::Checking { manual }, move |updater| {
                if !manual {
                    updater.cleanup();
                }
                if enabled {
                    updater.find(skip.as_deref()).map(Completion::Check)
                } else {
                    Ok(Completion::Check(None))
                }
            });
        if let Err(error) = result {
            self.update_error(ui, &error.to_string());
        }
        self.render(ui);
    }

    pub(super) fn update_action(&mut self, ui: &mut Ui<'_>, id: &str) {
        if self.phase != Phase::Ready {
            return;
        }
        match id {
            "check" => self.check(ui, true),
            "later" | "cancel" => self.dismiss_update(ui),
            "skip" if !self.updates.busy() => {
                if let Some(release) = self.updates.release.take() {
                    self.settings.skipped_update = Some(release.tag_name);
                }
                self.dismiss_update(ui);
            }
            "install" if !self.updates.busy() => {
                let Some(release) = self.updates.release.clone() else {
                    ui.select("#update").close_dialog(None);
                    self.check(ui, true);
                    return;
                };
                let progress = DownloadProgress::default();
                let result =
                    self.updates
                        .start(Work::Downloading(progress.clone()), move |updater| {
                            updater
                                .download(&release, &progress)
                                .map(Completion::Download)
                        });
                if let Err(error) = result {
                    self.update_error(ui, &error.to_string());
                    return;
                }
                ui.select("#offer").add_class("hidden");
                ui.select("#transfer").remove_class("hidden");
                ui.select("#cancel").remove_class("hidden");
                disabled(ui, "#cancel", false);
                progress_bar(ui, 0);
            }
            _ => {}
        }
    }

    pub(super) fn dismiss_update(&mut self, ui: &mut Ui<'_>) {
        if let Some(task) = &self.updates.task {
            if let Work::Downloading(progress) = &task.work {
                progress.cancel();
                disabled(ui, "#cancel", true);
                ui.select("#progress").set_text("Cancelling…");
            }
            return;
        }
        self.updates.release = None;
        ui.select("#update").close_dialog(None);
        self.render(ui);
    }

    pub fn poll_updates(&mut self, ui: &mut Ui<'_>) {
        if self.phase != Phase::Ready {
            return;
        }
        let Some(task) = &self.updates.task else {
            return;
        };
        let manual = matches!(task.work, Work::Checking { manual: true });
        let automatic = matches!(task.work, Work::Checking { manual: false });
        let result = match task.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => {
                if let Work::Downloading(progress) = &task.work
                    && !progress.is_cancelled()
                {
                    progress_bar(ui, progress.percent());
                }
                return;
            }
            Err(TryRecvError::Disconnected) => Err(UpdateError::Io(std::io::Error::other(
                "Update worker stopped. Try again.",
            ))),
        };
        let cancelled = matches!(&task.work,Work::Downloading(progress) if progress.is_cancelled());
        self.updates.task = None;
        ui.select("#check").set_text("Check for updates");
        if cancelled {
            self.dismiss_update(ui);
            return;
        }
        match result {
            Ok(Completion::Check(Some(release))) => {
                ui.select("#headline")
                    .set_text(&format!("Update to {}", release.tag_name));
                ui.select("#notes").set_text(
                    release
                        .body
                        .as_deref()
                        .map(str::trim)
                        .filter(|notes| !notes.is_empty())
                        .unwrap_or("No release notes for this version."),
                );
                ui.select("#install").set_text("Update now");
                ui.select("#skip").remove_class("hidden");
                self.updates.release = Some(release);
                show_offer(ui);
            }
            Ok(Completion::Check(None)) => {
                if manual {
                    self.notice(ui, "MultiWindowShare is up to date.");
                }
            }
            Ok(Completion::Download(path)) => {
                ui.select("#cancel").add_class("hidden");
                progress_bar(ui, 100);
                ui.select("#progress").set_text("Installing…");
                if let Err(error) = self.updates.start(Work::Applying, move |updater| {
                    updater.apply(&path).map(Completion::Installed)
                }) {
                    self.update_error(ui, &error.to_string());
                }
            }
            Ok(Completion::Installed(launch)) => self.updates.launch = Some(launch),
            Err(error) if automatic => tracing::debug!(%error,"Startup update check failed"),
            Err(error) => self.update_error(ui, &error.to_string()),
        }
        self.render(ui);
    }

    pub(super) fn update_error(&mut self, ui: &mut Ui<'_>, error: &str) {
        ui.select("#check").set_text("Check for updates");
        ui.select("#headline")
            .set_text(if self.updates.release.is_some() {
                "Couldn't install the update"
            } else {
                "Couldn't check for updates"
            });
        ui.select("#notes").set_text(error);
        ui.select("#install").set_text("Retry");
        ui.select("#skip").add_class("hidden");
        show_offer(ui);
    }

    pub fn take_application(&mut self) -> Option<Application> {
        self.updates.launch.take()
    }
}

fn show_offer(ui: &mut Ui<'_>) {
    ui.select("#offer").remove_class("hidden");
    ui.select("#transfer").add_class("hidden");
    ui.select("#devices").hide_popover();
    ui.select("#update").show_modal();
}

fn progress_bar(ui: &mut Ui<'_>, percent: u32) {
    let message = format!("Downloading · {percent}%");
    if ui.select("#progress").text().as_deref() != Some(&message) {
        ui.select("#progress").set_text(&message);
        ui.select("#bar").set_style("width", &format!("{percent}%"));
        ui.select("#track")
            .set_attr("aria-valuenow", &percent.to_string());
    }
}
