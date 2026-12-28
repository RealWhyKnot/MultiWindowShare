use super::{UpdateError, Updater, remove_file};
use multiwindowshare_core::{
    process_tree::ProcessId,
    updates::{
        assets,
        setup_script::{self, SetupPaths},
    },
};
use std::os::windows::ffi::OsStrExt;
use std::{
    ffi::OsString,
    fs::{self, File},
    io::{self, Read},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::{
    Win32::Storage::FileSystem::{MOVEFILE_COPY_ALLOWED, MOVEFILE_REPLACE_EXISTING, MoveFileExW},
    core::PCWSTR,
};

const MAX_EXTRACTED_EXE_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug)]
pub struct Launch {
    pub program: PathBuf,
    pub arguments: Vec<OsString>,
    pub directory: PathBuf,
    pub flags: u32,
}

impl Launch {
    pub fn start(&self) -> io::Result<()> {
        Command::new(&self.program)
            .args(&self.arguments)
            .current_dir(&self.directory)
            .creation_flags(self.flags)
            .spawn()?;
        Ok(())
    }
}

#[derive(Debug)]
pub enum Application {
    Setup(Launch),
    Portable(Launch),
}

impl Updater {
    pub fn apply(&self, downloaded: &Path) -> Result<Application, UpdateError> {
        if self.is_installed() {
            return self.prepare_setup(downloaded).map(Application::Setup);
        }
        let staging = self.staging();
        let fresh = staging.join(assets::EXE_NAME);
        let mut archive = zip::ZipArchive::new(File::open(downloaded)?)?;
        let entry = match archive.by_name(assets::EXE_NAME) {
            Ok(entry) => entry,
            Err(zip::result::ZipError::FileNotFound) => {
                return Err(UpdateError::MissingExe(
                    downloaded
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                ));
            }
            Err(error) => return Err(error.into()),
        };
        if entry.size() > MAX_EXTRACTED_EXE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Extracted executable exceeds the maximum allowed size.",
            )
            .into());
        }
        let mut file = File::create(&fresh)?;
        let copied = io::copy(&mut entry.take(MAX_EXTRACTED_EXE_BYTES + 1), &mut file)?;
        if copied > MAX_EXTRACTED_EXE_BYTES {
            drop(file);
            let _ = remove_file(&fresh);
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Extracted executable exceeds the maximum allowed size.",
            )
            .into());
        }
        file.sync_all()?;
        drop(file);
        self.swap(&fresh)?;
        Ok(Application::Portable(Launch {
            program: self.config.exe.clone(),
            arguments: Vec::new(),
            directory: self.config.install.clone(),
            flags: 0,
        }))
    }

    pub fn swap(&self, fresh: &Path) -> Result<(), UpdateError> {
        let old = self.old_exe();
        remove_file(&old)?;
        move_file(&self.config.exe, &old)?;
        if let Err(source) = move_file(fresh, &self.config.exe) {
            if let Err(rollback) = move_file(&old, &self.config.exe) {
                return Err(UpdateError::Rollback { source, rollback });
            }
            return Err(source.into());
        }
        Ok(())
    }

    fn prepare_setup(&self, downloaded: &Path) -> Result<Launch, UpdateError> {
        let staging = self.staging();
        fs::create_dir_all(&staging)?;
        let script = staging.join("apply.ps1");
        let body = setup_script::run_setup(
            ProcessId(std::process::id()),
            &SetupPaths {
                setup: &downloaded.to_string_lossy(),
                staging: &staging.to_string_lossy(),
                install: &self.config.install.to_string_lossy(),
                exe: &self.config.exe.to_string_lossy(),
                log: &self.config.data.join("update.log").to_string_lossy(),
            },
        );
        fs::write(&script, format!("\u{feff}{body}"))?;
        Ok(Launch {
            program: windows_powershell(),
            arguments: [
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-WindowStyle",
                "Hidden",
                "-File",
            ]
            .map(OsString::from)
            .into_iter()
            .chain([script.into_os_string()])
            .collect(),
            directory: std::env::temp_dir(),
            flags: CREATE_NO_WINDOW.0,
        })
    }
}

fn windows_powershell() -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(|root| PathBuf::from(root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from("powershell.exe"))
}

fn move_file(source: &Path, destination: &Path) -> io::Result<()> {
    let source: Vec<_> = source.as_os_str().encode_wide().chain([0]).collect();
    let destination: Vec<_> = destination.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: both terminated path buffers remain live; the updater owns these exact source and destination paths.
    unsafe {
        MoveFileExW(
            PCWSTR(source.as_ptr()),
            PCWSTR(destination.as_ptr()),
            MOVEFILE_COPY_ALLOWED | MOVEFILE_REPLACE_EXISTING,
        )
        .map_err(|error| {
            tracing::debug!(%error, "Could not move update file");
            io::Error::from(error)
        })
    }
}
