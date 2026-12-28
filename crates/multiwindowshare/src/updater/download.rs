use super::{DownloadProgress, UpdateError, Updater, remove_directory, remove_file};
use multiwindowshare_core::updates::{assets, releases::GithubRelease};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::PathBuf,
};

const MAX_INTEGRITY_BYTES: u64 = 256 * 1024;
const MAX_DOWNLOAD_BYTES: u64 = 256 * 1024 * 1024;

impl Updater {
    pub fn download(
        &self,
        release: &GithubRelease,
        progress: &DownloadProgress,
    ) -> Result<PathBuf, UpdateError> {
        progress.check()?;
        let staging = self.staging();
        remove_directory(&staging)?;
        fs::create_dir_all(&staging)?;
        let name = self.asset_name(&release.tag_name);
        let integrity_name = assets::integrity_name(&release.tag_name);
        let integrity_url = asset_url(release, &integrity_name)?;
        let tsv = self.read_text(integrity_url, progress)?;
        let integrity = assets::parse_integrity(&tsv, &name)?;
        if integrity.bytes() > MAX_DOWNLOAD_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Update file exceeds the maximum allowed size.",
            )
            .into());
        }
        progress.check()?;
        let mut response = self
            .agent
            .get(asset_url(release, &name)?)
            .header("Accept", "application/vnd.github+json")
            .call()?;
        let mut reader = response.body_mut().as_reader();
        let path = staging.join(&name);
        let mut file = File::create(&path)?;
        let mut hash = Sha256::new();
        let mut total = 0_u64;
        let mut buffer = [0_u8; 81920];
        loop {
            progress.check()?;
            let read = reader.read(&mut buffer)?;
            progress.check()?;
            if read == 0 {
                break;
            }
            let chunk_bytes = u64::try_from(read).expect("chunk size fits in u64");
            total = total.saturating_add(chunk_bytes);
            if total > integrity.bytes() {
                drop(file);
                let _ = remove_file(&path);
                return Err(UpdateError::Size {
                    name,
                    actual: total,
                    expected: integrity.bytes(),
                });
            }
            file.write_all(&buffer[..read])?;
            hash.update(&buffer[..read]);
            let percent = total.saturating_mul(100) / integrity.bytes();
            progress.set_percent(u32::try_from(percent.min(100)).expect("percent is at most 100"));
        }
        file.flush()?;
        drop(file);
        let actual = fs::metadata(&path)?.len();
        if actual != integrity.bytes() {
            let _ = remove_file(&path);
            return Err(UpdateError::Size {
                name,
                actual,
                expected: integrity.bytes(),
            });
        }
        let checksum: String = hash
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if checksum != integrity.sha256() {
            let _ = remove_file(&path);
            return Err(UpdateError::Checksum(name));
        }
        tracing::debug!(bytes = total, "Update download verified");
        Ok(path)
    }

    fn read_text(&self, url: &str, progress: &DownloadProgress) -> Result<String, UpdateError> {
        progress.check()?;
        let mut response = self
            .agent
            .get(url)
            .header("Accept", "application/vnd.github+json")
            .call()?;
        let mut reader = response.body_mut().as_reader();
        let mut bytes = Vec::new();
        let mut buffer = [0_u8; 81920];
        loop {
            progress.check()?;
            let read = reader.read(&mut buffer)?;
            progress.check()?;
            if read == 0 {
                break;
            }
            if u64::try_from(bytes.len().saturating_add(read)).unwrap_or(u64::MAX)
                > MAX_INTEGRITY_BYTES
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Integrity file exceeded the maximum allowed size.",
                )
                .into());
            }
            bytes.extend_from_slice(&buffer[..read]);
        }
        let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }
}

fn asset_url<'rel>(release: &'rel GithubRelease, name: &str) -> Result<&'rel str, UpdateError> {
    release
        .assets
        .iter()
        .find(|asset| asset.name == name)
        .map(|asset| asset.browser_download_url.as_str())
        .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound).into())
}
