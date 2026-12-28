mod apply;
mod download;
mod progress;

pub use apply::{Application, Launch};
use multiwindowshare_core::updates::{
    assets,
    releases::{self, GithubRelease},
    version::{ReleaseChannel, ReleaseVersion},
};
pub use progress::DownloadProgress;
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};
use thiserror::Error;
use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig, TlsProvider},
};

const RELEASES_URL: &str =
    "https://api.github.com/repos/RealWhyKnot/MultiWindowShare/releases?per_page=20";
const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_RELEASES_JSON_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct Config {
    pub version: String,
    pub releases_url: String,
    pub data: PathBuf,
    pub exe: PathBuf,
    pub install: PathBuf,
}

impl Config {
    pub fn for_process(data: &Path, version: &str) -> io::Result<Self> {
        let exe = std::env::current_exe()?;
        let install = exe
            .parent()
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?
            .to_path_buf();
        Ok(Self {
            version: version.to_owned(),
            releases_url: releases_url(
                std::env::var("MULTIWINDOWSHARE_RELEASES_URL")
                    .ok()
                    .as_deref(),
            ),
            data: data.to_path_buf(),
            exe,
            install,
        })
    }
}

#[derive(Debug, Error)]
pub enum UpdateError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Http(#[from] ureq::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Integrity(#[from] assets::IntegrityError),
    #[error(transparent)]
    Zip(#[from] zip::result::ZipError),
    #[error("{name} is {actual} bytes, expected {expected}.")]
    Size {
        name: String,
        actual: u64,
        expected: u64,
    },
    #[error("{0} does not match its published checksum.")]
    Checksum(String),
    #[error("MultiWindowShare.exe is missing from {0}.")]
    MissingExe(String),
    #[error("The operation was canceled.")]
    Cancelled,
    #[error("{source}; could not restore the previous version: {rollback}")]
    Rollback {
        #[source]
        source: io::Error,
        rollback: io::Error,
    },
}

#[derive(Clone)]
pub struct Updater {
    config: Config,
    agent: Agent,
}

impl Updater {
    pub fn new(config: Config) -> Self {
        let version = config.version.split('+').next().unwrap_or(&config.version);
        let agent = Agent::config_builder()
            .tls_config(
                TlsConfig::builder()
                    .provider(TlsProvider::Rustls)
                    .root_certs(RootCerts::PlatformVerifier)
                    .build(),
            )
            .user_agent(format!("MultiWindowShare/{version}"))
            .timeout_global(None)
            .timeout_connect(Some(TIMEOUT))
            .timeout_recv_response(Some(TIMEOUT))
            .timeout_per_read(Some(TIMEOUT))
            .build()
            .into();
        Self { config, agent }
    }

    pub fn can_check(&self) -> bool {
        ReleaseVersion::parse(Some(&self.config.version)).is_some_and(|version| {
            version.channel() != ReleaseChannel::Dev && version.numbers() != [0; 4]
        })
    }

    pub fn find(&self, skipped: Option<&str>) -> Result<Option<GithubRelease>, UpdateError> {
        if !self.can_check() {
            return Ok(None);
        }
        let current = ReleaseVersion::parse(Some(&self.config.version))
            .expect("can_check accepted the release version");
        let mut response = self
            .agent
            .get(&self.config.releases_url)
            .header("Accept", "application/vnd.github+json")
            .config()
            .timeout_global(Some(TIMEOUT))
            .build()
            .call()?;
        let mut bytes = Vec::new();
        response
            .body_mut()
            .as_reader()
            .take(MAX_RELEASES_JSON_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_RELEASES_JSON_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Release metadata exceeded the maximum allowed size.",
            )
            .into());
        }
        let releases: Option<Vec<GithubRelease>> = serde_json::from_slice(&bytes)?;
        let Some(release) = releases
            .as_deref()
            .and_then(|items| releases::select(items, current))
        else {
            return Ok(None);
        };
        if skipped == Some(release.tag_name.as_str()) {
            return Ok(None);
        }
        let asset = self.asset_name(&release.tag_name);
        let integrity = assets::integrity_name(&release.tag_name);
        Ok((release.assets.iter().any(|entry| entry.name == asset)
            && release.assets.iter().any(|entry| entry.name == integrity))
        .then(|| release.clone()))
    }

    pub fn asset_name(&self, tag: &str) -> String {
        if self.is_installed() {
            assets::setup_name(tag)
        } else {
            assets::zip_name(tag)
        }
    }

    pub fn is_installed(&self) -> bool {
        self.config.install.join(assets::UNINSTALLER_NAME).is_file()
    }

    pub fn staging(&self) -> PathBuf {
        self.config.data.join("update")
    }

    pub fn old_exe(&self) -> PathBuf {
        let mut name = self.config.exe.as_os_str().to_os_string();
        name.push(".old");
        PathBuf::from(name)
    }

    pub fn cleanup(&self) {
        for attempt in 0..20 {
            let result =
                remove_file(&self.old_exe()).and_then(|()| remove_directory(&self.staging()));
            if result.is_ok() {
                return;
            }
            if attempt == 19 {
                if let Err(error) = result {
                    tracing::debug!(%error, "Could not clean up update");
                }
            } else {
                thread::park_timeout(Duration::from_millis(500));
            }
        }
    }
}

fn remove_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn remove_directory(path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn releases_url(override_url: Option<&str>) -> String {
    override_url
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(RELEASES_URL)
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::{Config, RELEASES_URL, Updater, releases_url};
    use std::{net::TcpListener, path::PathBuf, thread};

    #[test]
    fn absent_empty_and_whitespace_release_urls_use_the_default() {
        for value in [None, Some(""), Some(" ")] {
            assert_eq!(releases_url(value), RELEASES_URL);
        }
        assert_eq!(
            releases_url(Some("http://127.0.0.1:1234/releases")),
            "http://127.0.0.1:1234/releases"
        );
    }

    #[test]
    fn updater_agent_initializes_platform_verifier_without_panicking() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let accept_thread = thread::spawn(move || {
            let _ = listener.accept();
        });
        let updater = Updater::new(Config {
            version: "2026.12.2.0".to_owned(),
            releases_url: format!("https://127.0.0.1:{port}/releases"),
            data: PathBuf::new(),
            exe: PathBuf::new(),
            install: PathBuf::new(),
        });
        let result = updater
            .agent
            .get(&format!("https://127.0.0.1:{port}/releases"))
            .call();
        accept_thread.join().unwrap();
        assert!(result.is_err());
    }
}
