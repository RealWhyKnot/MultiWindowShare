use serde::{Deserialize, Serialize};
use std::os::windows::ffi::OsStringExt;
use std::{
    fs,
    path::{Path, PathBuf},
};
use thiserror::Error;
use windows::Win32::{
    System::Com::CoTaskMemFree,
    UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath},
};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Settings {
    pub sink_device_id: Option<String>,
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
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|source| SettingsError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let bytes = serde_json::to_vec_pretty(settings)?;
        fs::write(&self.path, bytes).map_err(|source| SettingsError::Io {
            path: self.path.clone(),
            source,
        })
    }
}

fn data_override(value: Option<std::ffi::OsString>) -> Option<std::ffi::OsString> {
    value.filter(|path| !path.is_empty())
}

#[cfg(test)]
mod tests {
    use super::data_override;
    use std::ffi::OsString;

    #[test]
    fn empty_data_override_uses_the_user_folder() {
        assert_eq!(data_override(None), None);
        assert_eq!(data_override(Some(OsString::new())), None);
        assert_eq!(
            data_override(Some(OsString::from("C:/sample"))),
            Some(OsString::from("C:/sample"))
        );
    }
}
