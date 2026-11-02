use super::Stage;
use crate::native::{WindowId, wide};
use std::cell::RefCell;
use windows::{
    Win32::UI::Controls::*,
    core::{PCWSTR, w},
};

pub(super) struct Pages {
    owner: WindowId,
    available_heading: Vec<u16>,
    available_text: Vec<u16>,
    footer: Vec<u16>,
    downloading_heading: Vec<u16>,
    buttons: [TASKDIALOG_BUTTON; 3],
    failure_text: RefCell<Vec<u16>>,
}

impl Pages {
    pub(super) fn new(owner: WindowId, version: &str, current: &str, url: &str) -> Self {
        Self {
            failure_text: RefCell::new(Vec::new()),
            owner,
            available_heading: wide(&format!("Version {version} is available")),
            available_text: wide(&format!(
                "You have {current}. Updating closes MultiWindowShare, installs the new version and opens it again."
            )),
            footer: wide(&format!(
                "<a href=\"{}\">What's new in {version}</a>",
                url.replace('&', "&amp;").replace('"', "&quot;")
            )),
            downloading_heading: wide(&format!("Downloading {version}")),
            buttons: [
                TASKDIALOG_BUTTON {
                    nButtonID: 1000,
                    pszButtonText: w!("Update now"),
                },
                TASKDIALOG_BUTTON {
                    nButtonID: 1001,
                    pszButtonText: w!("Skip this version"),
                },
                TASKDIALOG_BUTTON {
                    nButtonID: 1002,
                    pszButtonText: w!("Later"),
                },
            ],
        }
    }

    pub(super) fn configuration(&self, stage: Stage) -> TASKDIALOGCONFIG {
        let mut config = TASKDIALOGCONFIG {
            cbSize: u32::try_from(size_of::<TASKDIALOGCONFIG>()).unwrap_or_default(),
            hwndParent: self.owner.handle(),
            dwFlags: TDF_NO_SET_FOREGROUND | TDF_CALLBACK_TIMER,
            pszWindowTitle: w!("MultiWindowShare"),
            ..Default::default()
        };
        match stage {
            Stage::Available => {
                let flags = config.dwFlags | TDF_ENABLE_HYPERLINKS;
                config.dwFlags = flags;
                config.pszMainInstruction = PCWSTR(self.available_heading.as_ptr());
                config.pszContent = PCWSTR(self.available_text.as_ptr());
                config.pszFooter = PCWSTR(self.footer.as_ptr());
                config.cButtons = 3;
                config.pButtons = self.buttons.as_ptr();
                config.nDefaultButton = 1000;
            }
            Stage::Downloading => {
                let flags = config.dwFlags | TDF_SHOW_PROGRESS_BAR;
                config.dwFlags = flags;
                config.pszMainInstruction = PCWSTR(self.downloading_heading.as_ptr());
                config.pszContent =
                    w!("MultiWindowShare closes and opens again when the download finishes.");
                config.dwCommonButtons = TDCBF_CANCEL_BUTTON;
            }
            Stage::Failed => {
                config.pszContent = PCWSTR(self.failure_text.borrow().as_ptr());
                config.pszMainInstruction = w!("The update didn't download");
                config.Anonymous1.pszMainIcon = TD_WARNING_ICON;
                config.dwCommonButtons = TDCBF_CLOSE_BUTTON;
            }
        }
        config
    }

    pub(super) fn set_failure(&self, text: &str) {
        *self.failure_text.borrow_mut() = wide(text);
    }
}
