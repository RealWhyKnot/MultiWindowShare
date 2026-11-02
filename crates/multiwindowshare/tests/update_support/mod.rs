use crate::scratch::Scratch;
pub(crate) mod server;
use multiwindowshare::updater::Config;
use multiwindowshare_core::updates::{
    assets,
    releases::{GithubRelease, GithubReleaseAsset},
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Cursor, Write},
};

pub(crate) struct Fixture {
    pub config: Config,
    _scratch: Scratch,
}

impl Fixture {
    pub(crate) fn new() -> Self {
        let scratch = Scratch::new("update");
        let root = scratch.path();
        let install = root.join("install");
        fs::create_dir_all(&install).expect("the test owns this temporary install folder");
        let exe = install.join(assets::EXE_NAME);
        fs::write(&exe, b"old version").expect("the test owns this executable fixture");
        Self {
            config: Config {
                version: "2026.10.1.0+test-build".to_owned(),
                releases_url: "http://127.0.0.1:1/releases".to_owned(),
                data: root.join("data"),
                exe,
                install,
            },
            _scratch: scratch,
        }
    }
}

pub(crate) fn release(base: &str, tag: &str) -> GithubRelease {
    GithubRelease {
        tag_name: tag.to_owned(),
        html_url: format!("{base}/notes"),
        assets: [
            assets::zip_name(tag),
            assets::setup_name(tag),
            assets::integrity_name(tag),
        ]
        .into_iter()
        .map(|name| GithubReleaseAsset {
            browser_download_url: format!("{base}/{name}"),
            name,
        })
        .collect(),
        ..Default::default()
    }
}

pub(crate) fn checksum(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(crate) fn archive(bytes: &[u8]) -> zip::result::ZipResult<Vec<u8>> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer.start_file(
        assets::EXE_NAME,
        zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated),
    )?;
    writer.write_all(bytes).map_err(zip::result::ZipError::Io)?;
    Ok(writer.finish()?.into_inner())
}

pub(crate) fn json(releases: &[GithubRelease]) -> Vec<u8> {
    serde_json::to_vec(releases)
        .expect("the release fixture has only JSON strings, booleans and arrays")
}

pub(crate) fn integrity(name: &str, hash: &str, bytes: usize) -> Vec<u8> {
    format!("name\tsha256\tbytes\r\n{name}\t{hash}\t{bytes}\r\n").into_bytes()
}

pub(crate) fn routes(base: &str, bytes: &[u8]) -> std::collections::HashMap<String, server::Body> {
    let release = release(base, "v2026.11.1.0");
    let name = assets::zip_name(&release.tag_name);
    [
        (
            "/releases".to_owned(),
            server::Body::Complete(json(std::slice::from_ref(&release))),
        ),
        (
            format!("/{}", assets::integrity_name(&release.tag_name)),
            server::Body::Complete(integrity(&name, &checksum(bytes), bytes.len())),
        ),
        (format!("/{name}"), server::Body::Complete(bytes.to_vec())),
    ]
    .into_iter()
    .collect()
}

pub(crate) fn wait_until(predicate: impl Fn() -> bool) -> io::Result<()> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !predicate() {
        if std::time::Instant::now() >= deadline {
            return Err(io::Error::from(io::ErrorKind::TimedOut));
        }
        std::thread::yield_now();
    }
    Ok(())
}
