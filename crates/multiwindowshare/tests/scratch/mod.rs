use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

pub(crate) struct Scratch(PathBuf);

impl Scratch {
    pub(crate) fn new(name: &str) -> Self {
        let folder = Self(
            std::env::temp_dir()
                .join("multiwindowshare-test")
                .join(format!(
                    "{name}-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                )),
        );
        fs::create_dir_all(folder.path()).expect("the test owns its temporary folder");
        folder
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        assert!(
            self.0
                .starts_with(std::env::temp_dir().join("multiwindowshare-test"))
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match fs::remove_dir_all(&self.0) {
                Ok(()) => break,
                Err(error) if error.kind() == io::ErrorKind::NotFound => break,
                Err(error)
                    if error.kind() == io::ErrorKind::PermissionDenied
                        && Instant::now() < deadline =>
                {
                    std::thread::yield_now();
                }
                Err(error) => {
                    if std::thread::panicking() {
                        tracing::error!(path = %self.0.display(), %error, "Could not remove test folder");
                        break;
                    }
                    panic!("could not remove test folder {}: {error}", self.0.display());
                }
            }
        }
    }
}
