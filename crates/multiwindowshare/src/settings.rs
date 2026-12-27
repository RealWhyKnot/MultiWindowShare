use serde::{Deserialize, Serialize};
use std::os::windows::ffi::OsStringExt;
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
use thiserror::Error;
use windows::Win32::{
    System::Com::CoTaskMemFree,
    UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath},
};

fn default_true() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Settings {
    pub sink_device_id: Option<String>,
    #[serde(
        rename = "AudioEnabled",
        default = "default_true",
        skip_serializing_if = "is_true"
    )]
    pub is_audio_enabled: bool,
    pub canvas_width: i32,
    pub canvas_height: i32,
    pub main_window_x: i32,
    pub main_window_y: i32,
    pub main_window_width: i32,
    pub main_window_height: i32,
    #[serde(rename = "UpdateCheck")]
    pub is_update_check_enabled: bool,
    pub skipped_update: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            sink_device_id: None,
            is_audio_enabled: true,
            canvas_width: 1920,
            canvas_height: 1080,
            main_window_x: 0,
            main_window_y: 0,
            main_window_width: 0,
            main_window_height: 0,
            is_update_check_enabled: true,
            skipped_update: None,
        }
    }
}

#[derive(Debug, Error)]
pub enum SettingsError {
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

#[derive(Debug)]
pub struct SettingsStore {
    path: PathBuf,
}

impl SettingsStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn user() -> windows::core::Result<Self> {
        // SAFETY: the known-folder API allocates a terminated string, freed after copying it.
        unsafe {
            let value = SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None)?;
            let path = PathBuf::from(std::ffi::OsString::from_wide(value.as_wide()));
            CoTaskMemFree(Some(value.0.cast()));
            Ok(Self::new(
                path.join("MultiWindowShare").join("settings.json"),
            ))
        }
    }

    pub fn application() -> windows::core::Result<Self> {
        match data_override(std::env::var_os("MULTIWINDOWSHARE_DATA_DIR")) {
            Some(path) => Ok(Self::new(PathBuf::from(path).join("settings.json"))),
            None => Self::user(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> Settings {
        match self.read() {
            Ok(settings) => settings,
            Err(error) => {
                tracing::debug!(%error, "Could not load settings");
                Settings::default()
            }
        }
    }

    pub fn read(&self) -> Result<Settings, SettingsError> {
        let bytes = fs::read(&self.path).map_err(|source| SettingsError::Io {
            path: self.path.clone(),
            source,
        })?;
        let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
        Ok(serde_json::from_slice::<Option<Settings>>(bytes)?.unwrap_or_default())
    }

    pub fn save(&self, settings: &Settings) -> Result<(), SettingsError> {
        if let Some(parent) = self
            .path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent).map_err(|source| SettingsError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let bytes = serde_json::to_vec_pretty(settings)?;
        write_atomic(&self.path, &bytes).map_err(|source| SettingsError::Io {
            path: self.path.clone(),
            source,
        })
    }
}

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let (temp_path, file) = create_temporary_file(path)?;
    let result = write_and_sync(file, bytes).and_then(|()| fs::rename(&temp_path, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    result
}

fn write_and_sync(mut file: fs::File, bytes: &[u8]) -> std::io::Result<()> {
    file.write_all(bytes)?;
    file.sync_all()
}

fn create_temporary_file(target: &Path) -> std::io::Result<(PathBuf, fs::File)> {
    let mut attempt = 0_u32;
    loop {
        let temp_path = temporary_path(target);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
        {
            Ok(file) => return Ok((temp_path, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && attempt < 15 => {
                attempt += 1;
            }
            Err(error) => return Err(error),
        }
    }
}

fn temporary_path(target: &Path) -> PathBuf {
    let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
    let file_name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("settings.json");
    let temp_name = format!(".{file_name}.{}.{id}.tmp", std::process::id());
    match target.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(temp_name),
        _ => PathBuf::from(temp_name),
    }
}

fn data_override(value: Option<std::ffi::OsString>) -> Option<std::ffi::OsString> {
    value.filter(|path| !path.is_empty())
}

#[cfg(test)]
mod tests {
    use super::{Settings, SettingsError, SettingsStore, data_override};
    use std::ffi::OsString;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEST_ID: AtomicU64 = AtomicU64::new(0);

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(name: &str) -> Self {
            let id = NEXT_TEST_ID.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "multiwindowshare-settings-unit-{name}-{}-{id}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn empty_data_override_uses_the_user_folder() {
        assert_eq!(data_override(None), None);
        assert_eq!(data_override(Some(OsString::new())), None);
        assert_eq!(
            data_override(Some(OsString::from("C:/sample"))),
            Some(OsString::from("C:/sample"))
        );
    }

    #[test]
    fn save_replaces_existing_settings_atomically_without_leftover_temp_files() {
        let dir = TestDir::new("replace");
        let path = dir.0.join("settings.json");
        let store = SettingsStore::new(path);
        let initial = Settings {
            canvas_width: 1280,
            canvas_height: 720,
            ..Settings::default()
        };
        store.save(&initial).unwrap();

        let updated = Settings {
            sink_device_id: Some("atomic-sink".to_owned()),
            canvas_width: 2560,
            canvas_height: 1440,
            is_update_check_enabled: false,
            skipped_update: Some("v2026.12.3.1".to_owned()),
            ..Settings::default()
        };
        store.save(&updated).unwrap();

        assert_eq!(store.read().unwrap(), updated);
        let entries: Vec<_> = fs::read_dir(&dir.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(entries, vec![OsString::from("settings.json")]);
    }

    #[test]
    fn save_cleans_up_temporary_file_when_replace_fails() {
        let dir = TestDir::new("cleanup");
        let target = dir.0.join("settings.json");
        fs::create_dir_all(&target).unwrap();
        let store = SettingsStore::new(target.clone());

        let result = store.save(&Settings::default());
        assert!(matches!(
            result,
            Err(SettingsError::Io { path, .. }) if path == target
        ));

        let entries: Vec<_> = fs::read_dir(&dir.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(entries, vec![OsString::from("settings.json")]);
    }
}
