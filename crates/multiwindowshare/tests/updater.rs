mod scratch;
mod update_support;
mod updater_cases;

use multiwindowshare::updater::{DownloadProgress, UpdateError, Updater};
use multiwindowshare_core::updates::assets;
use std::{
    collections::HashMap,
    fs,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use update_support::{
    Fixture, archive, checksum, integrity, json, release, routes,
    server::{Body, Server},
    wait_until,
};

#[test]
fn finds_newer_complete_release_with_github_headers_and_no_build_suffix() {
    let server = Server::new(|base| routes(base, b"sample")).unwrap();
    let mut fixture = Fixture::new();
    fixture.config.releases_url = server.url("/releases");
    let updater = Updater::new(fixture.config);
    assert_eq!(
        updater.find(None).unwrap().unwrap().tag_name,
        "v2026.11.1.0"
    );
    let request = server.request().unwrap().to_lowercase();
    assert!(request.contains("get /releases http/1.1"));
    assert!(request.contains("user-agent: multiwindowshare/2026.10.1.0\r\n"));
    assert!(request.contains("accept: application/vnd.github+json\r\n"));
}

#[test]
fn no_newer_release_and_skipped_tag_return_none() {
    let server = Server::new(|base| routes(base, b"sample")).unwrap();
    let mut fixture = Fixture::new();
    fixture.config.releases_url = server.url("/releases");
    assert!(
        Updater::new(fixture.config.clone())
            .find(Some("v2026.11.1.0"))
            .unwrap()
            .is_none()
    );
    fixture.config.version = "2026.11.1.0".to_owned();
    assert!(Updater::new(fixture.config).find(None).unwrap().is_none());
}

#[test]
fn development_and_zero_versions_never_contact_the_server() {
    let server = Server::new(|_| HashMap::new()).unwrap();
    let mut fixture = Fixture::new();
    fixture.config.releases_url = server.url("/releases");
    for version in ["0.0.0", "0.0.0.0", "2026.10.1.0-dev", "invalid"] {
        fixture.config.version = version.to_owned();
        let updater = Updater::new(fixture.config.clone());
        assert!(!updater.can_check());
        assert!(updater.find(None).unwrap().is_none());
    }
    assert!(!server.has_request());
}

#[test]
fn incomplete_latest_release_is_ignored_even_with_an_older_complete_release() {
    for missing in ["zip", "integrity", "setup"] {
        let server = Server::new(|base| {
            let mut newer = release(base, "v2026.11.2.0");
            let removed = match missing {
                "zip" => assets::zip_name(&newer.tag_name),
                "setup" => assets::setup_name(&newer.tag_name),
                _ => assets::integrity_name(&newer.tag_name),
            };
            newer.assets.retain(|asset| asset.name != removed);
            HashMap::from([(
                "/releases".to_owned(),
                Body::Complete(json(&[release(base, "v2026.11.1.0"), newer])),
            )])
        })
        .unwrap();
        let mut fixture = Fixture::new();
        if missing == "setup" {
            fs::write(
                fixture.config.install.join(assets::UNINSTALLER_NAME),
                b"uninstaller",
            )
            .unwrap();
        }
        fixture.config.releases_url = server.url("/releases");
        assert!(
            Updater::new(fixture.config.clone())
                .find(None)
                .unwrap()
                .is_none()
        );
    }
}

#[test]
fn verified_download_replaces_staging_and_reports_complete_progress() {
    let bytes = archive(b"new executable").unwrap();
    let server = Server::new(|base| routes(base, &bytes)).unwrap();
    let fixture = Fixture::new();
    let updater = Updater::new(fixture.config.clone());
    fs::create_dir_all(updater.staging()).unwrap();
    fs::write(updater.staging().join("abandoned.part"), b"discard").unwrap();
    let progress = DownloadProgress::default();
    let downloaded = updater
        .download(&release(&server.url(""), "v2026.11.1.0"), &progress)
        .unwrap();
    assert_eq!(fs::read(downloaded).unwrap(), bytes);
    assert!(!updater.staging().join("abandoned.part").exists());
    assert_eq!(progress.percent(), 100);
    assert!(!fixture.config.data.join("update.log").exists());
}

#[test]
fn size_and_checksum_failures_keep_the_existing_error_texts() {
    for wrong_size in [true, false] {
        let bytes = b"downloaded content";
        let name = assets::zip_name("v2026.11.1.0");
        let server = Server::new(|base| {
            let mut routes = routes(base, bytes);
            let hash = if wrong_size {
                checksum(bytes)
            } else {
                "0".repeat(64)
            };
            routes.insert(
                format!("/{}", assets::integrity_name("v2026.11.1.0")),
                Body::Complete(integrity(
                    &name,
                    &hash,
                    bytes.len() + usize::from(wrong_size),
                )),
            );
            routes
        })
        .unwrap();
        let fixture = Fixture::new();
        let error = Updater::new(fixture.config.clone())
            .download(
                &release(&server.url(""), "v2026.11.1.0"),
                &DownloadProgress::default(),
            )
            .unwrap_err();
        if wrong_size {
            assert!(matches!(error, UpdateError::Size { .. }));
            assert_eq!(
                error.to_string(),
                format!("{name} is 18 bytes, expected 19.")
            );
        } else {
            assert!(matches!(error, UpdateError::Checksum(_)));
            assert_eq!(
                error.to_string(),
                format!("{name} does not match its published checksum.")
            );
        }
    }
}

#[test]
fn cancellation_between_chunks_stops_the_download_before_verification() {
    let bytes = vec![42; 200_000];
    let (reached, started) = mpsc::sync_channel(1);
    let (release_gate, released) = mpsc::channel();
    let server = Server::new(|base| {
        let mut routes = routes(base, &bytes);
        routes.insert(
            format!("/{}", assets::zip_name("v2026.11.1.0")),
            Body::Gated {
                first: bytes[..100_000].to_vec(),
                rest: bytes[100_000..].to_vec(),
                reached,
                release: released,
            },
        );
        routes
    })
    .unwrap();
    let fixture = Fixture::new();
    let updater = Updater::new(fixture.config.clone());
    let progress = DownloadProgress::default();
    let transferred = progress.clone();
    let release = release(&server.url(""), "v2026.11.1.0");
    let worker = thread::spawn(move || updater.download(&release, &transferred));
    started.recv_timeout(Duration::from_secs(10)).unwrap();
    wait_until(|| progress.percent() > 0).unwrap();
    progress.cancel();
    release_gate.send(()).unwrap();
    assert!(matches!(
        worker.join().unwrap(),
        Err(UpdateError::Cancelled)
    ));
    let path = fixture
        .config
        .data
        .join("update")
        .join(assets::zip_name("v2026.11.1.0"));
    assert!(fs::metadata(path).unwrap().len() < 200_000);
}

#[test]
fn stalled_download_fails_after_the_thirty_second_idle_limit() {
    let (reached, started) = mpsc::sync_channel(1);
    let (release_gate, released) = mpsc::channel();
    let server = Server::new(|base| {
        let mut routes = routes(base, b"two bytes");
        routes.insert(
            format!("/{}", assets::zip_name("v2026.11.1.0")),
            Body::Gated {
                first: vec![1],
                rest: vec![2; 8],
                reached,
                release: released,
            },
        );
        routes
    })
    .unwrap();
    let fixture = Fixture::new();
    let updater = Updater::new(fixture.config);
    let release = release(&server.url(""), "v2026.11.1.0");
    let (done, finished) = mpsc::sync_channel(1);
    let worker = thread::spawn(move || {
        let _ = done.send(updater.download(&release, &DownloadProgress::default()));
    });
    started.recv_timeout(Duration::from_secs(10)).unwrap();
    let start = Instant::now();
    let result = finished.recv_timeout(Duration::from_secs(35)).unwrap();
    let _ = release_gate.send(());
    worker.join().unwrap();
    assert!(start.elapsed() >= Duration::from_secs(25));
    let error = result.unwrap_err();
    assert!(error.to_string().contains("timeout"), "{error}");
}
