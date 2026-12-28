use crate::cli::Mode;
use crate::settings::SettingsStore;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use tracing::Level;
use tracing_subscriber::fmt::MakeWriter;

pub const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_LOG_BACKUPS: usize = 3;

static FILE_LOGGING_ACTIVE: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildChannel {
    Dev,
    Beta,
    Release,
}

pub fn build_channel() -> BuildChannel {
    match option_env!("MWS_CHANNEL") {
        Some("dev") => BuildChannel::Dev,
        Some("beta") => BuildChannel::Beta,
        Some("release") => BuildChannel::Release,
        _ if cfg!(debug_assertions) => BuildChannel::Dev,
        _ if crate::VERSION.contains("-beta") => BuildChannel::Beta,
        _ => BuildChannel::Release,
    }
}

pub fn strip_debug_log_flag(arguments: &[String]) -> (Vec<String>, bool) {
    let mut filtered = Vec::with_capacity(arguments.len());
    let mut enabled = false;
    for argument in arguments {
        if argument == "--debug-log" {
            enabled = true;
        } else {
            filtered.push(argument.clone());
        }
    }
    (filtered, enabled)
}

pub fn has_debug_log_flag(arguments: &[String]) -> bool {
    arguments.iter().any(|argument| argument == "--debug-log")
}

pub fn is_file_logging_enabled(
    channel: BuildChannel,
    flag_requested: bool,
    env_override: Option<&str>,
) -> bool {
    let normalized = env_override.map(str::trim).map(str::to_ascii_lowercase);
    match channel {
        BuildChannel::Dev => true,
        BuildChannel::Beta => !matches!(normalized.as_deref(), Some("0" | "false" | "off" | "no")),
        BuildChannel::Release => {
            flag_requested || matches!(normalized.as_deref(), Some("1" | "true" | "on" | "yes"))
        }
    }
}

pub fn default_log_path() -> Option<PathBuf> {
    log_path_for_mode(&Mode::Window)
}

pub fn log_path_for_mode(mode: &Mode) -> Option<PathBuf> {
    let store = SettingsStore::application().ok()?;
    let base = store.path().parent()?;
    let file_name = match mode {
        Mode::ShareHost => "multiwindowshare-host.log",
        Mode::SmokeTone(_) => "multiwindowshare-tone.log",
        Mode::Window | Mode::List | Mode::Devices | Mode::Smoke => "multiwindowshare.log",
    };
    Some(base.join("logs").join(file_name))
}

#[must_use]
pub fn is_file_logging_active() -> bool {
    FILE_LOGGING_ACTIVE.load(Ordering::Relaxed)
}

fn backup_path(path: &Path, index: usize) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".{index}"));
    PathBuf::from(name)
}

struct RotatingSink {
    path: PathBuf,
    max_bytes: u64,
    max_backups: usize,
    written: u64,
    file: Option<File>,
}

impl RotatingSink {
    fn new(path: PathBuf, max_bytes: u64, max_backups: usize) -> Self {
        Self {
            path,
            max_bytes,
            max_backups,
            written: 0,
            file: None,
        }
    }

    fn ensure_open(&mut self) -> io::Result<()> {
        if self.file.is_some() {
            return Ok(());
        }
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        if let Ok(meta) = fs::symlink_metadata(&self.path) {
            if !meta.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "log path is not a regular file",
                ));
            }
            self.written = meta.len();
        } else {
            self.written = 0;
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        self.file = Some(file);
        Ok(())
    }

    fn rotate(&mut self) -> io::Result<()> {
        if let Some(mut file) = self.file.take() {
            let _ = file.flush();
        }
        if self.max_backups == 0 {
            if self.path.exists() {
                fs::remove_file(&self.path)?;
            }
        } else {
            let oldest = backup_path(&self.path, self.max_backups);
            if oldest.exists() {
                let _ = fs::remove_file(&oldest);
            }
            for index in (1..self.max_backups).rev() {
                let source = backup_path(&self.path, index);
                if source.exists() {
                    let _ = fs::rename(&source, backup_path(&self.path, index + 1));
                }
            }
            if self.path.exists() {
                fs::rename(&self.path, backup_path(&self.path, 1))?;
            }
        }
        self.written = 0;
        self.ensure_open()
    }

    fn write_bytes(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.ensure_open()?;
        let incoming = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if self.max_bytes > 0
            && self.written > 0
            && self.written.saturating_add(incoming) > self.max_bytes
        {
            self.rotate()?;
        }
        if let Some(file) = self.file.as_mut() {
            file.write_all(bytes)?;
            self.written = self.written.saturating_add(incoming);
        }
        Ok(())
    }

    fn flush(&mut self) {
        if let Some(file) = self.file.as_mut() {
            let _ = file.flush();
        }
    }
}

#[derive(Clone)]
struct LogMakeWriter {
    sink: Option<Arc<Mutex<RotatingSink>>>,
    mirror_stderr: bool,
}

struct LogWriter {
    sink: Option<Arc<Mutex<RotatingSink>>>,
    mirror_stderr: bool,
}

impl Write for LogWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if let Some(sink) = self.sink.as_ref()
            && let Ok(mut guard) = sink.lock()
        {
            let _ = guard.write_bytes(bytes);
        }
        if self.mirror_stderr {
            let _ = io::stderr().write_all(bytes);
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Some(sink) = self.sink.as_ref()
            && let Ok(mut guard) = sink.lock()
        {
            guard.flush();
        }
        if self.mirror_stderr {
            let _ = io::stderr().flush();
        }
        Ok(())
    }
}

impl Drop for LogWriter {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}

impl<'writer> MakeWriter<'writer> for LogMakeWriter {
    type Writer = LogWriter;

    fn make_writer(&'writer self) -> Self::Writer {
        LogWriter {
            sink: self.sink.as_ref().map(Arc::clone),
            mirror_stderr: self.mirror_stderr,
        }
    }
}

pub struct LogGuard {
    sink: Option<Arc<Mutex<RotatingSink>>>,
}

impl LogGuard {
    pub fn flush(&self) {
        if let Some(sink) = self.sink.as_ref()
            && let Ok(mut guard) = sink.lock()
        {
            guard.flush();
        }
    }

    pub fn install_panic_hook(&self) {
        let sink = self.sink.as_ref().map(Arc::clone);
        std::panic::set_hook(Box::new(move |information| {
            tracing::error!(%information, "MultiWindowShare stopped unexpectedly");
            if let Some(shared) = sink.as_ref()
                && let Ok(mut guard) = shared.try_lock()
            {
                guard.flush();
            }
        }));
    }
}

impl Drop for LogGuard {
    fn drop(&mut self) {
        self.flush();
    }
}

pub fn init(mode: &Mode, debug_log_flag: bool) -> LogGuard {
    let channel = build_channel();
    let env_override = std::env::var("MULTIWINDOWSHARE_LOG").ok();
    let file_enabled = is_file_logging_enabled(channel, debug_log_flag, env_override.as_deref());
    FILE_LOGGING_ACTIVE.store(file_enabled, Ordering::Relaxed);
    let sink = if file_enabled {
        log_path_for_mode(mode).map(|path| {
            Arc::new(Mutex::new(RotatingSink::new(
                path,
                MAX_LOG_BYTES,
                MAX_LOG_BACKUPS,
            )))
        })
    } else {
        None
    };
    let mirror_stderr = !matches!(mode, Mode::Window);
    let max_level = if file_enabled {
        Level::DEBUG
    } else {
        Level::INFO
    };
    let writer = LogMakeWriter {
        sink: sink.as_ref().map(Arc::clone),
        mirror_stderr,
    };
    let _ = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_target(false)
        .with_max_level(max_level)
        .with_writer(writer)
        .try_init();
    LogGuard { sink }
}

#[cfg(test)]
mod tests {
    use super::{
        BuildChannel, Mode, RotatingSink, backup_path, has_debug_log_flag, is_file_logging_enabled,
        strip_debug_log_flag,
    };
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> std::path::PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        std::env::temp_dir().join(format!(
            "mws-log-test-{label}-{}-{stamp}",
            std::process::id()
        ))
    }

    #[test]
    fn enforces_build_channel_matrix() {
        assert!(is_file_logging_enabled(BuildChannel::Dev, false, None));
        assert!(is_file_logging_enabled(BuildChannel::Dev, false, Some("0")));
        assert!(is_file_logging_enabled(BuildChannel::Beta, false, None));
        assert!(!is_file_logging_enabled(
            BuildChannel::Beta,
            false,
            Some("0")
        ));
        assert!(!is_file_logging_enabled(BuildChannel::Release, false, None));
        assert!(is_file_logging_enabled(BuildChannel::Release, true, None));
        assert!(is_file_logging_enabled(
            BuildChannel::Release,
            false,
            Some("1")
        ));
        assert!(has_debug_log_flag(&["--debug-log".to_owned()]));
        assert!(!has_debug_log_flag(&["--list".to_owned()]));
        let (filtered, flag) = strip_debug_log_flag(&[
            "--smoke-tone".to_owned(),
            "sink".to_owned(),
            "--debug-log".to_owned(),
        ]);
        assert!(flag);
        assert_eq!(Mode::parse(&filtered), Mode::SmokeTone("sink".to_owned()));
    }

    #[test]
    fn rotating_sink_opens_lazily_and_caps_backups() {
        let dir = temp_dir("rotate");
        let path = dir.join("logs").join("multiwindowshare.log");
        let mut sink = RotatingSink::new(path.clone(), 100, 3);
        assert!(!path.exists());
        let line = format!("{}\n", "a".repeat(45));
        for _ in 0..10 {
            assert!(sink.write_bytes(line.as_bytes()).is_ok());
        }
        sink.flush();
        assert!(path.is_file());
        assert!(backup_path(&path, 1).is_file());
        assert!(backup_path(&path, 2).is_file());
        assert!(backup_path(&path, 3).is_file());
        assert!(!backup_path(&path, 4).exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
