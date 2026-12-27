use thiserror::Error;

pub const EXE_NAME: &str = "MultiWindowShare.exe";
pub const UNINSTALLER_NAME: &str = "Uninstall.exe";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Integrity {
    sha256: String,
    bytes: u64,
}

impl Integrity {
    #[must_use]
    pub fn sha256(&self) -> &str {
        &self.sha256
    }
    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.bytes
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum IntegrityError {
    #[error("The checksum for {asset_name} is not 64 hex characters.")]
    InvalidHash { asset_name: String },
    #[error("The size for {asset_name} is not a positive number.")]
    InvalidSize { asset_name: String },
    #[error("The checksum file has no row for {asset_name}.")]
    MissingAsset { asset_name: String },
}

#[must_use]
pub fn setup_name(tag: &str) -> String {
    format!("MultiWindowShare-Setup-{}.exe", bare(tag))
}
#[must_use]
pub fn zip_name(tag: &str) -> String {
    format!("MultiWindowShare-v{}-win-x64.zip", bare(tag))
}
#[must_use]
pub fn integrity_name(tag: &str) -> String {
    format!("MultiWindowShare-v{}.integrity.tsv", bare(tag))
}

pub fn parse_integrity(tsv: &str, asset_name: &str) -> Result<Integrity, IntegrityError> {
    for line in tsv.split('\n') {
        let mut fields = line.trim_end_matches('\r').split('\t');
        let (Some(name), Some(hash), Some(size)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if fields.next().is_some() || name != asset_name {
            continue;
        }
        let hash = hash.trim().to_lowercase();
        if hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(IntegrityError::InvalidHash {
                asset_name: asset_name.to_owned(),
            });
        }
        let bytes = size
            .parse::<i64>()
            .ok()
            .filter(|&bytes| bytes > 0 && size.bytes().all(|byte| byte.is_ascii_digit()));
        let Some(bytes) = bytes.and_then(|bytes| u64::try_from(bytes).ok()) else {
            return Err(IntegrityError::InvalidSize {
                asset_name: asset_name.to_owned(),
            });
        };
        return Ok(Integrity {
            sha256: hash,
            bytes,
        });
    }
    Err(IntegrityError::MissingAsset {
        asset_name: asset_name.to_owned(),
    })
}

fn bare(tag: &str) -> &str {
    tag.strip_prefix(['v', 'V']).unwrap_or(tag)
}
