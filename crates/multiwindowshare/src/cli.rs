use crate::{
    AppError,
    native::enumeration::{audio_process, process_name, top_level_windows},
};
use multiwindowshare_core::process_tree::ProcessId;
use std::io::{self, Write};
use windows::Win32::{
    Storage::FileSystem::{FILE_TYPE_DISK, FILE_TYPE_PIPE, GetFileType},
    System::Console::{ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE},
};

#[derive(Debug, PartialEq, Eq)]
pub enum Mode {
    Window,
    List,
    Devices,
    Smoke,
    SmokeTone(String),
    ShareHost(String),
}

impl Mode {
    pub fn parse(arguments: &[String]) -> Self {
        if let [flag, value] = arguments {
            if flag == "--smoke-tone" {
                return Self::SmokeTone(value.clone());
            }
            if flag == "--share-host" {
                return Self::ShareHost(value.clone());
            }
        }
        if arguments.iter().any(|argument| argument == "--list") {
            Self::List
        } else if arguments.iter().any(|argument| argument == "--devices") {
            Self::Devices
        } else if arguments.iter().any(|argument| argument == "--smoke") {
            Self::Smoke
        } else {
            Self::Window
        }
    }

    pub fn attach_console(&self) {
        if !matches!(self, Self::List | Self::Devices | Self::Smoke) {
            return;
        }
        // SAFETY: the standard handle is borrowed; attaching a parent console never creates or focuses a window.
        unsafe {
            let redirected = GetStdHandle(STD_OUTPUT_HANDLE)
                .is_ok_and(|handle| matches!(GetFileType(handle), FILE_TYPE_DISK | FILE_TYPE_PIPE));
            if !redirected && let Err(error) = AttachConsole(ATTACH_PARENT_PROCESS) {
                tracing::debug!(%error, "Could not attach console");
            }
        }
    }
}

pub fn list_windows() -> Result<(), AppError> {
    let targets = top_level_windows(ProcessId(std::process::id()))?;
    let mut output = io::stdout().lock();
    for target in targets {
        let process = audio_process(target.window);
        writeln!(
            output,
            "0x{:X}  {} {}  {}",
            target.window.value(),
            process_name(process),
            process.0,
            target.title
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::Mode;

    fn parse(arguments: &[&str]) -> Mode {
        Mode::parse(
            &arguments
                .iter()
                .map(|text| (*text).to_owned())
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn preserves_program_flag_precedence() {
        assert_eq!(
            parse(&["--smoke-tone", "sink"]),
            Mode::SmokeTone("sink".to_owned())
        );
        assert_eq!(parse(&["--smoke", "--devices", "--list"]), Mode::List);
        assert_eq!(parse(&["--devices", "--smoke"]), Mode::Devices);
        assert_eq!(parse(&["--smoke"]), Mode::Smoke);
        assert_eq!(parse(&["--smoke-tone"]), Mode::Window);
        assert_eq!(parse(&["--smoke-tone", "sink", "--list"]), Mode::List);
        assert_eq!(parse(&[]), Mode::Window);
    }
}
