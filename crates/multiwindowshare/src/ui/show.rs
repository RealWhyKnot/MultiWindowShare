use windows::Win32::{
    System::Threading::{GetStartupInfoW, STARTF_USESHOWWINDOW, STARTUPINFOW},
    UI::WindowsAndMessaging::{SHOW_WINDOW_CMD, SW_SHOWNOACTIVATE, SW_SHOWNORMAL},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ShowMode {
    Startup,
    NoActivate,
}

pub(super) const PRODUCT_MODE: ShowMode = ShowMode::Startup;

impl ShowMode {
    pub(super) fn command(self) -> SHOW_WINDOW_CMD {
        let mut startup = STARTUPINFOW::default();
        // SAFETY: startup is a writable native record; this only reads this process's launch information.
        unsafe { GetStartupInfoW(&mut startup) };
        self.for_startup(&startup)
    }

    fn for_startup(self, startup: &STARTUPINFOW) -> SHOW_WINDOW_CMD {
        match self {
            Self::NoActivate => SW_SHOWNOACTIVATE,
            Self::Startup if startup.dwFlags.contains(STARTF_USESHOWWINDOW) => {
                SHOW_WINDOW_CMD(i32::from(startup.wShowWindow))
            }
            Self::Startup => SW_SHOWNORMAL,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWMAXIMIZED;

    #[test]
    fn product_launch_activates_normally_and_honors_the_launcher_show_command() {
        let mut startup = STARTUPINFOW::default();
        assert_eq!(PRODUCT_MODE.for_startup(&startup), SW_SHOWNORMAL);
        startup.dwFlags = STARTF_USESHOWWINDOW;
        startup.wShowWindow = u16::try_from(SW_SHOWMAXIMIZED.0).unwrap();
        assert_eq!(PRODUCT_MODE.for_startup(&startup), SW_SHOWMAXIMIZED);
        assert_eq!(
            ShowMode::NoActivate.for_startup(&startup),
            SW_SHOWNOACTIVATE
        );
    }
}
